//! Phase 4 authenticated HTTP controller-worker & operator RPC transport (§10, §15).
//!
//! Security properties:
//! - Loopback-by-default bind guard (`validate_bind_security`): non-loopback binds (e.g., private
//!   WireGuard / Tailscale interface) require explicit `allow_private_network = true`.
//! - Every endpoint requires a `Bearer <token>` header verified in constant time (`subtle::ConstantTimeEq`)
//!   with minimum token length >= 24 bytes.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub mod workspace_api;
pub use workspace_api::ExtendedWorkspaceHost;

use axum::extract::{Form, Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use cognitive_career::mock_ats::Draft as MockAtsDraft;
use cognitive_career::{
    ApplicationSnapshotSummary, CandidateProfileSummary, CareerHost, InterviewBrief, JobPosting,
    MockApplicationView, MockDecisionWire, PreparedApplication,
};
use cognitive_contracts::ops::{
    ApprovalDecision, ApprovalDecisionResult, ApprovalRecord, CaptureInboxRequest,
    CommitmentRecord, ConfirmCommitmentRequest, CreateTaskRequest, InboxItem, NeedsReviewView,
    NodeHealthView, ReviewDecisionRequest, ReviewDecisionResult, SystemHealthSnapshot, TaskListItem,
    TodayView, WorkerRegistration,
};
use cognitive_contracts::{
    sha256_hex, ContractError, ControllerEndpoint, ControllerHost, GoalSummary, IssuedApproval,
    LeasedTask, ProposedAction, SubmitGoalRequest, TaskCancelOutcome, TaskStatus,
    ThreadReplyCompletion, ThreadReplyContext, ThreadReplyMessage, VerifiedEffectEvidence,
};
use cognitive_dashboard::{
    render_dashboard_html, render_mobile_companion_html, DashboardModel,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use subtle::ConstantTimeEq;

pub const MIN_AUTH_TOKEN_BYTES: usize = 24;
const SESSION_COOKIE_NAME: &str = "cognitive_session";
const MAX_FAILED_LOGINS: u32 = 5;
const LOCKOUT_DURATION_MS: i64 = 60_000;
const DEFAULT_SESSION_TTL_MS: i64 = 3_600_000;

#[derive(Debug, Default)]
pub struct OwnerSessionStore {
    sessions: HashMap<String, i64>,
    failed_attempts: u32,
    locked_until_ms: Option<i64>,
    seq: u64,
}

impl OwnerSessionStore {
    pub fn login(
        &mut self,
        presented_secret: &[u8],
        expected_secret: &[u8],
        now_ms: i64,
        ttl_ms: Option<i64>,
    ) -> Result<(String, i64), (StatusCode, &'static str)> {
        if self
            .locked_until_ms
            .is_some_and(|until| now_ms < until)
        {
            return Err((StatusCode::TOO_MANY_REQUESTS, "login_throttled"));
        }
        if !constant_time_token_eq(expected_secret, presented_secret) {
            self.failed_attempts = self.failed_attempts.saturating_add(1);
            if self.failed_attempts >= MAX_FAILED_LOGINS {
                self.locked_until_ms = Some(now_ms.saturating_add(LOCKOUT_DURATION_MS));
            }
            return Err((StatusCode::UNAUTHORIZED, "invalid_credentials"));
        }
        self.failed_attempts = 0;
        self.locked_until_ms = None;
        self.seq = self.seq.wrapping_add(1);
        let mut seed = Vec::with_capacity(64 + expected_secret.len());
        seed.extend_from_slice(expected_secret);
        seed.extend_from_slice(&now_ms.to_le_bytes());
        seed.extend_from_slice(&self.seq.to_le_bytes());
        let token = sha256_hex(&seed);
        let ttl = ttl_ms
            .unwrap_or(DEFAULT_SESSION_TTL_MS)
            .clamp(1_000, 86_400_000);
        let expires_at = now_ms.saturating_add(ttl);
        self.sessions.insert(token.clone(), expires_at);
        Ok((token, expires_at))
    }

    pub fn validate(&mut self, token: &str, now_ms: i64) -> bool {
        if let Some(&exp) = self.sessions.get(token) {
            if now_ms < exp {
                return true;
            }
            self.sessions.remove(token);
        }
        false
    }

    pub fn logout(&mut self, token: &str) -> bool {
        self.sessions.remove(token).is_some()
    }

    pub fn revoke_all(&mut self) -> usize {
        let count = self.sessions.len();
        self.sessions.clear();
        count
    }
}

pub fn validate_bind_security(
    bind_addr: SocketAddr,
    bearer_token: &str,
    allow_private_network: bool,
) -> Result<(), ContractError> {
    if bearer_token.trim().len() < MIN_AUTH_TOKEN_BYTES {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "API bearer token must be at least {MIN_AUTH_TOKEN_BYTES} bytes (got {})",
                bearer_token.trim().len()
            ),
        });
    }
    if !bind_addr.ip().is_loopback() && !allow_private_network {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "refusing non-loopback bind '{}' without explicit --allow-private-network",
                bind_addr
            ),
        });
    }
    Ok(())
}

pub trait FullControllerHost: ControllerHost + CareerHost + ExtendedWorkspaceHost {}
impl<T: ControllerHost + CareerHost + ExtendedWorkspaceHost> FullControllerHost for T {}

/// Explicitly configured isolated chat inference for browser thread replies
/// (DOT-QA-005). `None` means inference is disabled: Send saves the owner
/// message and reports honestly that no model reply is available. The endpoint
/// must be loopback-only (validated by `LocalHttpLlamaBackend::new_loopback`).
#[derive(Debug, Clone)]
pub struct ChatInferenceConfig {
    pub endpoint: String,
    pub model_id: String,
}

#[derive(Clone)]
pub struct ApiServerState {
    pub controller: Arc<Mutex<Box<dyn FullControllerHost>>>,
    expected_token: Arc<std::sync::RwLock<Vec<u8>>>,
    sessions: Arc<Mutex<OwnerSessionStore>>,
    chat_inference: Option<ChatInferenceConfig>,
}

impl ApiServerState {
    pub fn new<H: FullControllerHost>(controller: H, bearer_token: String) -> Self {
        Self {
            controller: Arc::new(Mutex::new(Box::new(controller))),
            expected_token: Arc::new(std::sync::RwLock::new(bearer_token.into_bytes())),
            sessions: Arc::new(Mutex::new(OwnerSessionStore::default())),
            chat_inference: None,
        }
    }

    /// Binds an explicit loopback-only chat inference endpoint for browser thread
    /// replies. Returns an error (and leaves inference disabled) for any
    /// non-loopback endpoint. Validates the URL only; the blocking client is
    /// built per Send request inside `spawn_blocking`, never here (building a
    /// `reqwest::blocking` client inside the async runtime panics on drop).
    pub fn with_chat_inference(
        mut self,
        endpoint: String,
        model_id: String,
    ) -> Result<Self, ContractError> {
        cognitive_inference::validate_loopback_http_url(&endpoint)?;
        self.chat_inference = Some(ChatInferenceConfig { endpoint, model_id });
        Ok(self)
    }

    pub fn chat_inference_config(&self) -> Option<ChatInferenceConfig> {
        self.chat_inference.clone()
    }

    /// Atomically rotates the active bearer credential (`SEC-03`) and revokes all active
    /// browser sessions so revoked/stale credentials fail closed immediately.
    pub fn rotate_bearer_token(&self, new_token: &str) -> Result<usize, ContractError> {
        if new_token.trim().len() < MIN_AUTH_TOKEN_BYTES {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "rotated bearer token must be at least {MIN_AUTH_TOKEN_BYTES} bytes (got {})",
                    new_token.trim().len()
                ),
            });
        }
        // H-04: lock the session store first (lock order sessions -> token),
        // then rotate, then revoke under the held guard, so a poisoned lock
        // fails closed before either the token or the sessions change.
        let mut sessions = lock_sessions(&self.sessions)?;
        let mut guard = write_expected_token(&self.expected_token)?;
        *guard = new_token.as_bytes().to_vec();
        drop(guard);
        Ok(sessions.revoke_all())
    }
}

// --- H-04 (RQ-06): poisoned-lock handling ---------------------------------
//
// Every API handler shares one controller mutex (`ApiServerState::controller`).
// Before this fix all 133 controller acquisitions used
// lock().expect("controller mutex"), so a single panic while the lock was
// held poisoned the mutex and every subsequent handler panicked too -- a full
// API outage until restart.
//
// Strategy: fail closed (strategy (a) from the repair queue) at every site.
// `lock_controller` maps poisoning to `ContractError::Storage`, which
// `map_error_response` renders as a well-formed 500 envelope. The handler
// returns the envelope; the guarded state is never touched and the process
// stays up so the owner can diagnose and restart it.
//
// Recovery via `PoisonError::into_inner()` is deliberately NOT used for the
// controller mutex: the guarded value is a `Box<dyn FullControllerHost>`
// whose in-memory invariants (in-flight leases, half-applied decisions,
// cached registries, DB transaction state) cannot be re-validated from the
// API layer, so resuming on poisoned state could serve inconsistent data.
// No call site recovers poisoned controller state; a restart is required.
// The same fail-closed rule applies to the session store and bearer-token
// locks: a poisoned session store must not silently drop or keep sessions,
// and a poisoned token lock must not guess at the credential.
//
// Lock order (to avoid AB-BA deadlock): whenever both are held at once, the
// session lock is acquired before the token lock (`rotate_bearer_token`,
// `browser_sign_in`, `handle_session_login`).
//
// The daemon scheduler (`crates/controller/src/main.rs`) already failed
// closed on poisoning with `.map_err(|_| anyhow!("controller lock
// poisoned"))`; these helpers are the same pattern for the API handlers.

/// Error for a poisoned lock: logs once (stderr; this crate has no tracing
/// dependency) and fails closed as a 500 `Storage` error. The daemon must be
/// restarted to clear a poisoned mutex; nothing here attempts recovery.
fn poisoned_lock_error(what: &'static str) -> ContractError {
    eprintln!("cognitive-api: {what} lock poisoned (a previous holder panicked); failing closed with 500; restart the controller daemon to recover");
    ContractError::Storage(format!(
        "{what} lock poisoned; controller state may be inconsistent, restart required"
    ))
}

fn map_mutex_lock<'a, T>(
    result: Result<MutexGuard<'a, T>, PoisonError<MutexGuard<'a, T>>>,
    what: &'static str,
) -> Result<MutexGuard<'a, T>, ContractError> {
    result.map_err(|_| poisoned_lock_error(what))
}

fn map_rwlock_read<'a, T>(
    result: Result<RwLockReadGuard<'a, T>, PoisonError<RwLockReadGuard<'a, T>>>,
    what: &'static str,
) -> Result<RwLockReadGuard<'a, T>, ContractError> {
    result.map_err(|_| poisoned_lock_error(what))
}

fn map_rwlock_write<'a, T>(
    result: Result<RwLockWriteGuard<'a, T>, PoisonError<RwLockWriteGuard<'a, T>>>,
    what: &'static str,
) -> Result<RwLockWriteGuard<'a, T>, ContractError> {
    result.map_err(|_| poisoned_lock_error(what))
}

/// Acquire the shared controller mutex, failing closed (500) if it is
/// poisoned instead of panicking (H-04). See the H-04 note above for why
/// poisoned state is never recovered via `into_inner()`. Takes `&Mutex<_>`
/// so it works for both `&state.controller` and the bare `Arc` cloned into
/// `spawn_blocking` closures (`&Arc<Mutex<_>>` coerces to `&Mutex<_>`).
pub fn lock_controller(
    mutex: &Mutex<Box<dyn FullControllerHost>>,
) -> Result<MutexGuard<'_, Box<dyn FullControllerHost>>, ContractError> {
    map_mutex_lock(mutex.lock(), "controller mutex")
}

/// Acquire the owner session-store mutex, failing closed if poisoned.
fn lock_sessions(
    mutex: &Mutex<OwnerSessionStore>,
) -> Result<MutexGuard<'_, OwnerSessionStore>, ContractError> {
    map_mutex_lock(mutex.lock(), "session mutex")
}

/// Acquire the bearer-token read lock, failing closed if poisoned.
fn read_expected_token(
    token: &std::sync::RwLock<Vec<u8>>,
) -> Result<RwLockReadGuard<'_, Vec<u8>>, ContractError> {
    map_rwlock_read(token.read(), "token rwlock")
}

/// Acquire the bearer-token write lock, failing closed if poisoned.
fn write_expected_token(
    token: &std::sync::RwLock<Vec<u8>>,
) -> Result<RwLockWriteGuard<'_, Vec<u8>>, ContractError> {
    map_rwlock_write(token.write(), "token rwlock")
}

#[derive(Debug, Serialize, Deserialize)]
struct ApiErrorEnvelope {
    error: ContractError,
}

fn map_error_response(err: ContractError) -> (StatusCode, Json<ApiErrorEnvelope>) {
    let code = match &err {
        ContractError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
        ContractError::NotFound(_) => StatusCode::NOT_FOUND,
        ContractError::ConflictingRequestId { .. }
        | ContractError::StaleLeaseGeneration { .. }
        | ContractError::LeaseExpired { .. } => StatusCode::CONFLICT,
        ContractError::PolicyDenied { .. }
        | ContractError::GlobalPauseActive { .. }
        | ContractError::ApprovalInvalid { .. }
        | ContractError::SandboxViolation(_) => StatusCode::FORBIDDEN,
        ContractError::MalformedInference { .. }
        | ContractError::AmbiguousEffect { .. }
        | ContractError::InvalidState(_)
        | ContractError::Serialization(_) => StatusCode::UNPROCESSABLE_ENTITY,
        ContractError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (code, Json(ApiErrorEnvelope { error: err }))
}

fn constant_time_token_eq(expected: &[u8], provided: &[u8]) -> bool {
    expected.len() == provided.len() && bool::from(expected.ct_eq(provided))
}

fn extract_session_cookie(req: &Request) -> Option<String> {
    let raw = req.headers().get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix(&format!("{SESSION_COOKIE_NAME}=")) {
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

async fn bearer_auth_middleware(
    State(state): State<ApiServerState>,
    req: Request,
    next: Next,
) -> Response {
    // H-04: a poisoned token lock fails closed with a 500 envelope; no
    // credential is guessed and no request is authenticated on this path.
    // The guard stays scoped to this block (as before): holding it across
    // `next.run(req).await` would break axum's Send bound for the
    // middleware future.
    let bearer_ok = {
        let expected = match read_expected_token(&state.expected_token) {
            Ok(guard) => guard,
            Err(err) => return map_error_response(err).into_response(),
        };
        req.headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .map(|tok| constant_time_token_eq(&expected, tok.as_bytes()))
            .unwrap_or(false)
    };

    // H-04: a poisoned session store fails closed with a 500 envelope
    // instead of panicking; the request is not authenticated.
    let session_ok = if bearer_ok {
        false
    } else if let Some(sess_tok) = extract_session_cookie(&req) {
        let now_ms = clock_or_system_ms(None);
        match lock_sessions(&state.sessions) {
            Ok(mut sessions) => sessions.validate(&sess_tok, now_ms),
            Err(err) => return map_error_response(err).into_response(),
        }
    } else {
        false
    };

    if !bearer_ok && !session_ok {
        let browser_navigation = req.method() == Method::GET
            && req.headers().get(header::ACCEPT).and_then(|v| v.to_str().ok())
                .is_some_and(|accept| accept.split(',').any(|item| item.trim().starts_with("text/html")))
            && (req.uri().path() == "/dashboard" || req.uri().path().starts_with("/dashboard/"));
        if browser_navigation && loopback_request_authority(&req).is_some() {
            return axum::response::Redirect::to("/sign-in").into_response();
        }
        return map_error_response(ContractError::Unauthorized(
            "missing or invalid bearer credential".to_string(),
        ))
        .into_response();
    }

    next.run(req).await
}

fn is_loopback_origin(val: &str) -> bool {
    let lower = val.trim().to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1:")
        || lower == "http://127.0.0.1"
        || lower.starts_with("http://localhost:")
        || lower == "http://localhost"
        || lower.starts_with("http://[::1]:")
        || lower == "http://[::1]"
}

/// Enforces SEC-04 browser security controls on `/dashboard*`:
/// blocks cross-site/hostile-origin state-changing POSTs (HTTP 403) and sets strict CSP +
/// frame/MIME/referrer hardening headers on every dashboard response.
async fn dashboard_security_middleware(req: Request, next: Next) -> Response {
    let is_mutation = !matches!(*req.method(), Method::GET | Method::HEAD);
    if is_mutation {
        if let Some(sfs) = req
            .headers()
            .get("sec-fetch-site")
            .and_then(|v| v.to_str().ok())
        {
            if sfs.eq_ignore_ascii_case("cross-site") {
                return (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "error": "cross_site_request_rejected" })),
                )
                    .into_response();
            }
        }
        if let Some(origin) = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
        {
            if !is_loopback_origin(origin) {
                return (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "error": "hostile_origin_rejected" })),
                )
                    .into_response();
            }
        } else if let Some(referer) = req
            .headers()
            .get(header::REFERER)
            .and_then(|v| v.to_str().ok())
        {
            let host_part = referer.split('/').take(3).collect::<Vec<_>>().join("/");
            if !is_loopback_origin(&host_part) {
                return (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "error": "hostile_referer_rejected" })),
                )
                    .into_response();
            }
        }
    }

    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        ),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    resp
}

fn loopback_request_authority(req: &Request) -> Option<axum::http::uri::Authority> {
    let authority: axum::http::uri::Authority = req.headers()
        .get(header::HOST)?.to_str().ok()?.parse().ok()?;
    matches!(authority.host(), "127.0.0.1" | "localhost" | "[::1]")
        .then_some(authority)
}

async fn browser_session_boundary(req: Request, next: Next) -> Response {
    let Some(authority) = loopback_request_authority(&req) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    // Browser authentication is local HTTP only. Require the exact origin for both mutations.
    if req.method() == Method::POST {
        let expected = format!("http://{authority}");
        if req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok())
            != Some(expected.as_str())
        {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    let mut response = dashboard_security_middleware(req, next).await;
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn sign_in_page(status: StatusCode, message: &'static str) -> Response {
    (status, Html(format!(r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Sign in to CognitiveOS</title>
<style>body{{font:1rem system-ui;max-width:32rem;margin:3rem auto;padding:0 1rem}}
label,input,button{{display:block;margin:.75rem 0}}input{{width:100%;box-sizing:border-box}}</style>
</head><body><main><h1>Sign in to CognitiveOS</h1><p role="status">{message}</p>
<form action="/sign-in" method="post">
<label for="secret">Controller secret</label>
<input type="password" id="secret" name="secret" required autocomplete="current-password">
<button type="submit">Sign in</button>
</form></main></body></html>"#))).into_response()
}

async fn browser_sign_in_page() -> Response {
    sign_in_page(StatusCode::OK, "Use your local controller secret.")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserSignIn {
    secret: String,
}

async fn browser_sign_in(
    State(state): State<ApiServerState>,
    Form(form): Form<BrowserSignIn>,
) -> Response {
    // H-04: poisoned token/session locks fail closed with a 500 envelope
    // (lock order sessions -> token, as in `rotate_bearer_token`).
    let mut sessions = match lock_sessions(&state.sessions) {
        Ok(guard) => guard,
        Err(err) => return map_error_response(err).into_response(),
    };
    let expected = match read_expected_token(&state.expected_token) {
        Ok(guard) => guard,
        Err(err) => return map_error_response(err).into_response(),
    };
    let result = sessions.login(
        form.secret.as_bytes(),
        &expected,
        clock_or_system_ms(None),
        None,
    );
    match result {
        Ok((token, _)) => browser_session_redirect("/dashboard", &token, false),
        Err((StatusCode::TOO_MANY_REQUESTS, _)) => sign_in_page(
            StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Wait one minute and try again.",
        ),
        Err((status, _)) => sign_in_page(status, "The controller secret was rejected."),
    }
}

fn browser_session_redirect(path: &str, token: &str, clear: bool) -> Response {
    let mut response = axum::response::Redirect::to(path).into_response();
    let max_age = if clear { 0 } else { DEFAULT_SESSION_TTL_MS / 1000 };
    let cookie = format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Secure; Path=/; Max-Age={max_age}"
    );
    response.headers_mut().insert(
        header::SET_COOKIE, HeaderValue::from_str(&cookie).expect("hex session cookie"),
    );
    response
}

async fn browser_sign_out(State(state): State<ApiServerState>, req: Request) -> Response {
    if let Some(token) = extract_session_cookie(&req) {
        // H-04: on a poisoned session store, fail closed with a 500 and do
        // NOT clear the cookie -- the session may still exist server-side,
        // so the response must not claim the logout succeeded.
        match lock_sessions(&state.sessions) {
            Ok(mut sessions) => {
                sessions.logout(&token);
            }
            Err(err) => return map_error_response(err).into_response(),
        }
    }
    browser_session_redirect("/sign-in", "", true)
}

#[derive(Debug, Deserialize)]
struct SessionLoginWire {
    secret: String,
    ttl_ms: Option<i64>,
}

async fn handle_session_login(
    State(state): State<ApiServerState>,
    Json(body): Json<SessionLoginWire>,
) -> Response {
    // SEC-P2-01: lockout and session expiry use controller time only. The
    // client-supplied clock is ignored (and no longer accepted) here.
    let now_ms = clock_or_system_ms(None);
    // H-04: poisoned token/session locks fail closed with a 500 envelope
    // (lock order sessions -> token, as in ).
    let mut sessions = match lock_sessions(&state.sessions) {
        Ok(guard) => guard,
        Err(err) => return map_error_response(err).into_response(),
    };
    let expected = match read_expected_token(&state.expected_token) {
        Ok(guard) => guard,
        Err(err) => return map_error_response(err).into_response(),
    };
    let result = sessions.login(body.secret.as_bytes(), &expected, now_ms, body.ttl_ms);
    match result {
        Ok((token, expires_at_ms)) => {
            let cookie = format!(
                "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Path=/"
            );
            let mut resp = (
                StatusCode::OK,
                Json(serde_json::json!({
                    "authenticated": true,
                    "expires_at_ms": expires_at_ms
                })),
            )
                .into_response();
            if let Ok(val) = HeaderValue::from_str(&cookie) {
                resp.headers_mut().insert(header::SET_COOKIE, val);
            }
            resp
        }
        Err((code, reason)) => (code, Json(serde_json::json!({ "error": reason }))).into_response(),
    }
}

async fn handle_session_status(
    State(state): State<ApiServerState>,
    req: Request,
) -> Response {
    // SEC-P2-01: session validity is judged by controller time; a client
    // clock in the query string is ignored.
    let now_ms = clock_or_system_ms(None);
    // H-04: a poisoned session store fails closed with a 500 envelope
    // rather than silently reporting "not authenticated".
    let valid = match extract_session_cookie(&req) {
        Some(tok) => match lock_sessions(&state.sessions) {
            Ok(mut sessions) => sessions.validate(&tok, now_ms),
            Err(err) => return map_error_response(err).into_response(),
        },
        None => false,
    };
    if valid {
        (
            StatusCode::OK,
            Json(serde_json::json!({ "authenticated": true })),
        )
            .into_response()
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "authenticated": false })),
        )
            .into_response()
    }
}

async fn handle_session_logout(State(state): State<ApiServerState>, req: Request) -> Response {
    if let Some(tok) = extract_session_cookie(&req) {
        // H-04: on a poisoned session store, fail closed with a 500 and do
        // NOT clear the cookie -- the session may still exist server-side.
        match lock_sessions(&state.sessions) {
            Ok(mut sessions) => {
                sessions.logout(&tok);
            }
            Err(err) => return map_error_response(err).into_response(),
        }
    }
    let mut resp = (
        StatusCode::OK,
        Json(serde_json::json!({ "authenticated": false, "logged_out": true })),
    )
        .into_response();
    let cleared = format!(
        "{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"
    );
    if let Ok(val) = HeaderValue::from_str(&cleared) {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    resp
}

// --- Wire payloads ---

#[derive(Debug, Serialize, Deserialize)]
pub struct SubmitGoalWire {
    pub request: SubmitGoalRequest,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SetPauseWire {
    pub paused: bool,
    pub reason: Option<String>,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ClaimLeaseWire {
    // NB: `now_ms` is accepted for wire compatibility but ignored
    // server-side: lease/approval deadlines use controller time (H-03).
    pub worker_id: String,
    pub lease_duration_ms: i64,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HeartbeatWire {
    // NB: `now_ms` is accepted for wire compatibility but ignored
    // server-side: lease/approval deadlines use controller time (H-03).
    pub task_id: String,
    pub attempt_id: String,
    pub lease_generation: i64,
    pub checkpoint: String,
    pub extend_ms: i64,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AuthorizeWire {
    // NB: `now_ms` is accepted for wire compatibility but ignored
    // server-side: lease/approval deadlines use controller time (H-03).
    pub proposal: ProposedAction,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RevalidateWire {
    // NB: `now_ms` is accepted for wire compatibility but ignored
    // server-side: lease/approval deadlines use controller time (H-03).
    pub task_id: String,
    pub lease_generation: i64,
    pub approval_id: String,
    pub expected_action_digest: String,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CompleteWire {
    // NB: `now_ms` is accepted for wire compatibility but ignored
    // server-side: lease/approval deadlines use controller time (H-03).
    pub task_id: String,
    pub lease_generation: i64,
    pub evidence: VerifiedEffectEvidence,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FailWire {
    // NB: `now_ms` is accepted for wire compatibility but ignored
    // server-side: lease/approval deadlines use controller time (H-03).
    pub task_id: String,
    pub lease_generation: i64,
    pub reason: String,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AmbiguousWire {
    // NB: `now_ms` is accepted for wire compatibility but ignored
    // server-side: lease/approval deadlines use controller time (H-03).
    pub task_id: String,
    pub lease_generation: i64,
    pub effect_key: String,
    pub reason: String,
    pub now_ms: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ClockQuery {
    pub now_ms: Option<i64>,
    pub tz: Option<String>,
    pub notice: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RegisterWorkerWire {
    // NB: `now_ms` is accepted for wire compatibility but ignored
    // server-side: lease/approval deadlines use controller time (H-03).
    pub registration: WorkerRegistration,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CaptureInboxWire {
    pub request: CaptureInboxRequest,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ConfirmCommitmentWire {
    pub request: ConfirmCommitmentRequest,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CompleteCommitmentWire {
    pub outcome_note: String,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReviewDecisionWire {
    pub decision: ReviewDecisionRequest,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PrepareCareerWire {
    pub profile_id: String,
    pub job: JobPosting,
    pub start_mock: bool,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PrepareCareerResponse {
    pub prepared: PreparedApplication,
    pub mock_draft: Option<MockAtsDraft>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StartMockWire {
    pub profile_id: String,
    pub snapshot_id: String,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DecideMockWire {
    pub expected_version: i64,
    pub decision: MockDecisionWire,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct InterviewFollowupWire {
    pub title: Option<String>,
    pub due_local_date: String,
    pub timezone: String,
    pub now_ms: i64,
}

#[derive(Debug, Deserialize)]
struct DashboardReviewForm {
    review_id: String,
    category: String,
    expected_version: i64,
    choice: String,
    current_action_digest: Option<String>,
    now_ms: Option<i64>,
    tz: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DashboardMockForm {
    draft_id: String,
    expected_version: i64,
    action: String,
    preview_sha256: Option<String>,
    lose_receipt: Option<bool>,
    now_ms: Option<i64>,
    tz: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DashboardFollowupForm {
    snapshot_id: String,
    due_local_date: String,
    title: Option<String>,
    now_ms: Option<i64>,
    tz: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DashboardInboxForm {
    raw_text: String,
    now_ms: Option<i64>,
    tz: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DashboardConfirmForm {
    inbox_id: String,
    title: String,
    due_local_date: Option<String>,
    tz: Option<String>,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashboardCompleteForm {
    commitment_id: String,
    outcome_note: Option<String>,
    tz: Option<String>,
    now_ms: Option<i64>,
}

fn clock_or_system_ms(opt: Option<i64>) -> i64 {
    opt.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    })
}

pub fn build_authenticated_router(state: ApiServerState) -> Router {
    let dashboard_routes = Router::new()
        .route("/dashboard", get(handle_dashboard))
        .route("/dashboard/mobile", get(handle_dashboard_mobile))
        .route("/dashboard/review/decide", post(handle_dashboard_review_decide))
        .route("/dashboard/career/mock/decide", post(handle_dashboard_mock_decide))
        .route("/dashboard/career/followup", post(handle_dashboard_followup))
        .route("/dashboard/inbox/capture", post(handle_dashboard_inbox_capture))
        .route("/dashboard/inbox/confirm", post(handle_dashboard_inbox_confirm))
        .route("/dashboard/commitments/complete", post(handle_dashboard_commitment_complete))
        .merge(workspace_api::extended_dashboard_routes())
        .route_layer(middleware::from_fn(dashboard_security_middleware));

    let protected_routes = Router::new()
        .merge(dashboard_routes)
        .merge(workspace_api::extended_v1_routes())
        .route("/v1/health", get(handle_health))
        .route("/v1/auth/rotate", post(handle_auth_rotate))
        .route("/v1/system/health", get(handle_system_health))
        .route("/v1/workers/register", post(handle_register_worker))
        .route("/v1/goals", post(handle_submit_goal))
        .route("/v1/goals/{goal_id}", get(handle_query_goal))
        .route("/v1/control/pause", post(handle_set_pause))
        .route("/v1/inbox", get(handle_list_inbox).post(handle_capture_inbox))
        .route("/v1/inbox/confirm", post(handle_confirm_commitment))
        .route("/v1/tasks", post(handle_create_task).get(handle_list_tasks))
        .route("/v1/commitments", get(handle_list_commitments))
        .route("/v1/commitments/{commitment_id}/complete", post(handle_complete_commitment))
        .route("/v1/commitments/{commitment_id}/snooze", post(handle_snooze_commitment))
        .route(
            "/v1/commitments/{commitment_id}/reschedule",
            post(handle_reschedule_commitment),
        )
        .route("/v1/commitments/{commitment_id}/cancel", post(handle_cancel_commitment))
        .route("/v1/approvals", get(handle_list_approvals))
        .route("/v1/approvals/{id}/approve", post(handle_approve_approval))
        .route("/v1/approvals/{id}/reject", post(handle_reject_approval))
        .route("/v1/approvals/{id}/defer", post(handle_defer_approval))
        .route("/v1/today", get(handle_today_view))
        .route("/v1/review", get(handle_needs_review))
        .route("/v1/review/decide", post(handle_review_decide))
        .route("/v1/career/profiles", get(handle_career_list_profiles))
        .route("/v1/career/snapshots", get(handle_career_list_snapshots))
        .route("/v1/career/mock", get(handle_career_list_mocks))
        .route("/v1/career/prepare", post(handle_career_prepare))
        .route("/v1/career/mock/start", post(handle_career_mock_start))
        .route("/v1/career/mock/{id}", get(handle_career_mock_inspect))
        .route("/v1/career/mock/{id}/decide", post(handle_career_mock_decide))
        .route("/v1/career/briefs/{snapshot_id}", post(handle_career_prepare_brief))
        .route("/v1/career/briefs/{snapshot_id}/followup", post(handle_career_followup))
        .route("/v1/leases/claim", post(handle_claim_lease))
        .route("/v1/leases/heartbeat", post(handle_heartbeat))
        .route("/v1/approvals/authorize", post(handle_authorize))
        .route("/v1/approvals/revalidate", post(handle_revalidate))
        .route("/v1/tasks/complete", post(handle_complete))
        .route("/v1/tasks/{id}/cancel", post(handle_cancel_task))
        .route("/v1/tasks/{id}/cancelled", get(handle_task_cancelled))
        .route(
            "/v1/tasks/{id}/thread-reply-context",
            get(handle_get_thread_reply_context),
        )
        .route(
            "/v1/tasks/{id}/complete-thread-reply",
            post(handle_complete_thread_reply),
        )
        .route(
            "/v1/tasks/{id}/append-thread-reply",
            post(handle_append_thread_reply),
        )
        .route("/v1/tasks/fail", post(handle_fail))
        .route("/v1/tasks/acquisition", post(handle_acquisition))
        .route("/v1/tasks/ambiguous", post(handle_ambiguous))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            bearer_auth_middleware,
        ));

    let browser_session_routes = Router::new()
        .route("/sign-in", get(browser_sign_in_page).post(browser_sign_in))
        .route("/sign-out", post(browser_sign_out))
        .layer(axum::extract::DefaultBodyLimit::max(4096))
        .route_layer(middleware::from_fn(browser_session_boundary));

    Router::new()
        .route(
            "/v1/auth/session",
            post(handle_session_login).get(handle_session_status),
        )
        .route("/v1/auth/logout", post(handle_session_logout))
        .merge(browser_session_routes)
        .merge(protected_routes)
        .with_state(state)
}

fn render_dashboard_from_controller(
    ctl: &dyn FullControllerHost,
    tz: &str,
    now_ms: i64,
    notice: Option<&str>,
    focus_row_id: Option<&str>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let health = ctl.health_snapshot(now_ms).map_err(map_error_response)?;
    let today = ctl
        .build_today_view(tz, now_ms)
        .map_err(map_error_response)?;
    let inbox = ctl.list_inbox_items().map_err(map_error_response)?;
    let review = ctl
        .build_needs_review_view(now_ms)
        .map_err(map_error_response)?;
    let career_snapshots = ctl
        .list_application_snapshots()
        .map_err(map_error_response)?;
    let mock_applications = ctl
        .list_mock_applications()
        .map_err(map_error_response)?;

    Ok(Html(render_dashboard_html(&DashboardModel {
        health: &health,
        today: &today,
        inbox: &inbox,
        review: &review,
        career_snapshots: &career_snapshots,
        mock_applications: &mock_applications,
        status_announcement: notice,
        focus_row_id,
    })))
}

async fn handle_dashboard(
    State(state): State<ApiServerState>,
    Query(q): Query<ClockQuery>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(q.now_ms);
    let tz = q.tz.as_deref().unwrap_or("America/Chicago");
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    render_dashboard_from_controller(ctl.as_ref(), tz, now_ms, q.notice.as_deref(), None)
}

async fn handle_dashboard_mobile(
    State(state): State<ApiServerState>,
    Query(q): Query<ClockQuery>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(q.now_ms);
    let tz = q.tz.as_deref().unwrap_or("America/Chicago");
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let health = ctl.health_snapshot(now_ms).map_err(map_error_response)?;
    let today = ctl
        .build_today_view(tz, now_ms)
        .map_err(map_error_response)?;
    let inbox = ctl.list_inbox_items().map_err(map_error_response)?;
    let review = ctl
        .build_needs_review_view(now_ms)
        .map_err(map_error_response)?;
    let career_snapshots = ctl
        .list_application_snapshots()
        .map_err(map_error_response)?;
    let mock_applications = ctl
        .list_mock_applications()
        .map_err(map_error_response)?;

    Ok(Html(render_mobile_companion_html(&DashboardModel {
        health: &health,
        today: &today,
        inbox: &inbox,
        review: &review,
        career_snapshots: &career_snapshots,
        mock_applications: &mock_applications,
        status_announcement: q.notice.as_deref(),
        focus_row_id: None,
    })))
}

async fn handle_dashboard_review_decide(
    State(state): State<ApiServerState>,
    Form(form): Form<DashboardReviewForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let tz = form.tz.as_deref().unwrap_or("America/Chicago");
    let decision = match (form.category.as_str(), form.choice.as_str()) {
        ("pending_approval", "approve" | "reject") => ReviewDecisionRequest::DecideApproval {
            approval_id: form.review_id.clone(),
            expected_version: form.expected_version,
            approve: form.choice == "approve",
            current_action_digest: form.current_action_digest.clone().unwrap_or_default(),
            decided_by: "dashboard_owner".to_string(),
        },
        ("uncertain_outcome", "dismiss_notice" | "leave_unresolved") => {
            ReviewDecisionRequest::HandleUncertainOutcome {
                task_id: form.review_id.clone(),
                expected_version: form.expected_version,
                action: form.choice.clone(),
                decided_by: "dashboard_owner".to_string(),
            }
        }
        ("blocked_worker_capability", "wait" | "cancel" | "select_fallback") => {
            ReviewDecisionRequest::RerouteOrCancelTask {
                task_id: form.review_id.clone(),
                expected_version: form.expected_version,
                action: form.choice.clone(),
                fallback_capability: None,
                decided_by: "dashboard_owner".to_string(),
            }
        }
        _ => {
            return Err(map_error_response(ContractError::InvalidState(format!(
                "unsupported dashboard review form action '{}' for '{}'",
                form.choice, form.category
            ))));
        }
    };
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let res = ctl
        .apply_review_decision(&decision, now_ms)
        .map_err(map_error_response)?;
    let msg = format!(
        "Review {} ({}): committed={}",
        form.review_id, res.current_state_note, res.committed
    );
    let focus_id = format!("review-row-{}", form.review_id);
    render_dashboard_from_controller(ctl.as_ref(), tz, now_ms, Some(&msg), Some(&focus_id))
}

async fn handle_dashboard_mock_decide(
    State(state): State<ApiServerState>,
    Form(form): Form<DashboardMockForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let tz = form.tz.as_deref().unwrap_or("America/Chicago");
    let wire = match form.action.as_str() {
        "approve" => MockDecisionWire::Approve {
            preview_sha256: form.preview_sha256.unwrap_or_default(),
        },
        "submit" => MockDecisionWire::Submit {
            lose_receipt: form.lose_receipt.unwrap_or(false),
        },
        "reconcile" => MockDecisionWire::Reconcile,
        other => {
            return Err(map_error_response(ContractError::InvalidState(format!(
                "unknown mock dashboard action '{other}'"
            ))));
        }
    };
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let view = ctl
        .decide_mock_application(&form.draft_id, form.expected_version, wire, now_ms)
        .map_err(map_error_response)?;
    let msg = format!(
        "Mock ATS {} updated to {:?} (v{})",
        view.draft.id, view.draft.state, view.draft.version
    );
    let focus_id = format!("mock-row-{}", view.draft.id);
    render_dashboard_from_controller(ctl.as_ref(), tz, now_ms, Some(&msg), Some(&focus_id))
}

async fn handle_dashboard_followup(
    State(state): State<ApiServerState>,
    Form(form): Form<DashboardFollowupForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let tz = form.tz.as_deref().unwrap_or("America/Chicago");
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let cmt = ctl
        .record_interview_followup(
            &form.snapshot_id,
            form.title.as_deref(),
            &form.due_local_date,
            tz,
            now_ms,
        )
        .map_err(map_error_response)?;
    let msg = format!(
        "Recorded interview follow-up {} on {} (inbox {})",
        cmt.commitment_id,
        cmt.due_local_date.as_deref().unwrap_or("-"),
        cmt.origin_inbox_id
    );
    let focus_id = format!("snap-row-{}", form.snapshot_id);
    render_dashboard_from_controller(ctl.as_ref(), tz, now_ms, Some(&msg), Some(&focus_id))
}

async fn handle_dashboard_inbox_capture(
    State(state): State<ApiServerState>,
    Form(form): Form<DashboardInboxForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let tz = form.tz.as_deref().unwrap_or("America/Chicago");
    let req_id = format!(
        "dash-inb-{}-{}",
        now_ms,
        cognitive_contracts::sha256_hex(form.raw_text.as_bytes())[..12].to_string()
    );
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let item = ctl
        .capture_inbox_item(
            &CaptureInboxRequest {
                request_id: req_id,
                raw_text: form.raw_text,
                source: "dashboard".to_string(),
                scope: "inbox.personal".to_string(),
                url_ref: None,
                owner_timezone: tz.to_string(),
            },
            now_ms,
        )
        .map_err(map_error_response)?;
    let msg = format!("Captured Inbox item {}", item.inbox_id);
    let focus_id = format!("inbox-row-{}", item.inbox_id);
    render_dashboard_from_controller(ctl.as_ref(), tz, now_ms, Some(&msg), Some(&focus_id))
}

/// DOT-QA-003: browser confirmation of an open Inbox capture. The confirm
/// request id is derived deterministically from the inbox id, so repeated
/// clicks are idempotent server-side (one linked record, one commitment).
/// Failures render the dashboard in place with an inline message instead of
/// discarding navigation to raw JSON.
async fn handle_dashboard_inbox_confirm(
    State(state): State<ApiServerState>,
    Form(form): Form<DashboardConfirmForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let tz = form.tz.as_deref().unwrap_or("America/Chicago");
    let req = ConfirmCommitmentRequest {
        confirm_request_id: format!("dash-confirm-{}", form.inbox_id),
        inbox_id: form.inbox_id.clone(),
        title: form.title.clone(),
        due_local_date: form
            .due_local_date
            .clone()
            .filter(|d| !d.trim().is_empty()),
        due_at_ms: None,
        is_all_day: true,
        timezone: tz.to_string(),
    };
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let (msg, focus_id) = match ctl.confirm_inbox_commitment(&req, now_ms) {
        Ok(rec) => (
            format!(
                "Confirmed commitment {} ({}), due {}",
                rec.commitment_id,
                rec.title,
                rec.due_local_date.as_deref().unwrap_or("-")
            ),
            format!("inbox-row-{}", form.inbox_id),
        ),
        Err(err) => (
            format!("Could not confirm inbox item {}: {err}", form.inbox_id),
            format!("inbox-row-{}", form.inbox_id),
        ),
    };
    render_dashboard_from_controller(ctl.as_ref(), tz, now_ms, Some(&msg), Some(&focus_id))
}

/// DOT-QA-003: browser completion of a due commitment from Today. Completing
/// removes the row from Today while the outcome record stays inspectable.
async fn handle_dashboard_commitment_complete(
    State(state): State<ApiServerState>,
    Form(form): Form<DashboardCompleteForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let tz = form.tz.as_deref().unwrap_or("America/Chicago");
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let (msg, focus_id) = match ctl.complete_commitment(
        &form.commitment_id,
        form.outcome_note.as_deref().unwrap_or(""),
        now_ms,
    ) {
        Ok(rec) => (
            format!(
                "Completed commitment {} ({})",
                rec.commitment_id, rec.title
            ),
            "heading-today".to_string(),
        ),
        Err(err) => (
            format!(
                "Could not complete commitment {}: {err}",
                form.commitment_id
            ),
            "heading-today".to_string(),
        ),
    };
    render_dashboard_from_controller(ctl.as_ref(), tz, now_ms, Some(&msg), Some(&focus_id))
}

async fn handle_system_health(
    State(state): State<ApiServerState>,
) -> Result<Json<SystemHealthSnapshot>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    // Worker reachability in the snapshot is judged by controller time,
    // not by the caller clock.
    ctl.health_snapshot(clock_or_system_ms(None))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_register_worker(
    State(state): State<ApiServerState>,
    Json(body): Json<RegisterWorkerWire>,
) -> Result<Json<NodeHealthView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    // H-03 / SEC-P2-11: heartbeat expiry is a controller-side deadline; the
    // worker-supplied clock is ignored.
    ctl.register_worker_heartbeat(&body.registration, clock_or_system_ms(None))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_capture_inbox(
    State(state): State<ApiServerState>,
    Json(body): Json<CaptureInboxWire>,
) -> Result<Json<InboxItem>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.capture_inbox_item(&body.request, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_list_inbox(
    State(state): State<ApiServerState>,
) -> Result<Json<Vec<InboxItem>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_inbox_items().map(Json).map_err(map_error_response)
}

async fn handle_confirm_commitment(
    State(state): State<ApiServerState>,
    Json(body): Json<ConfirmCommitmentWire>,
) -> Result<Json<CommitmentRecord>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.confirm_inbox_commitment(&body.request, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_complete_commitment(
    State(state): State<ApiServerState>,
    AxumPath(commitment_id): AxumPath<String>,
    Json(body): Json<CompleteCommitmentWire>,
) -> Result<Json<CommitmentRecord>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.complete_commitment(&commitment_id, &body.outcome_note, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

/// `POST /v1/tasks` (Phase 2 slice A): owner-submitted task through
/// the existing executive. The client supplies no clock (SEC-P2-01):
/// creation time is controller time. Only `classify_note` is executable
/// today; other `goal_kind`s are rejected by the controller with 422.
#[derive(Debug, Deserialize)]
struct CreateTaskWire {
    request_id: String,
    title: String,
    #[serde(default)]
    goal_kind: Option<String>,
    input_text: String,
    #[serde(default)]
    input_ref: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    priority: Option<i32>,
}

async fn handle_create_task(
    State(state): State<ApiServerState>,
    Json(body): Json<CreateTaskWire>,
) -> Result<Json<TaskListItem>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.create_task(
        &CreateTaskRequest {
            request_id: body.request_id,
            title: body.title,
            goal_kind: body.goal_kind.unwrap_or_else(|| "classify_note".to_string()),
            input_text: body.input_text,
            input_ref: body.input_ref,
            scope: body.scope.unwrap_or_else(|| "notes.local".to_string()),
            priority: body.priority.unwrap_or(50),
        },
        clock_or_system_ms(None),
    )
    .map(Json)
    .map_err(map_error_response)
}

/// `GET /v1/tasks` (Phase 2 slice A): durable task list with `status`
/// filter and `limit`/`offset` pagination (defaults 50/0, limit clamped
/// to 1..=200 by the store). An unknown status value is 422.
#[derive(Debug, Deserialize)]
struct TaskListQuery {
    status: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn handle_list_tasks(
    State(state): State<ApiServerState>,
    Query(q): Query<TaskListQuery>,
) -> Result<Json<Vec<TaskListItem>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let status = match q.status.as_deref() {
        None | Some("") => None,
        Some(raw) => Some(TaskStatus::parse(raw).map_err(map_error_response)?),
    };
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_tasks(status, q.limit.unwrap_or(50), q.offset.unwrap_or(0))
        .map(Json)
        .map_err(map_error_response)
}

/// `GET /v1/commitments` (Phase 2 slice A): durable commitment list
/// with `status` filter (`upcoming` / `completed` / `cancelled`) and
/// `limit`/`offset` pagination.
#[derive(Debug, Deserialize)]
struct CommitmentListQuery {
    status: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn handle_list_commitments(
    State(state): State<ApiServerState>,
    Query(q): Query<CommitmentListQuery>,
) -> Result<Json<Vec<CommitmentRecord>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_commitments(
        q.status.as_deref(),
        q.limit.unwrap_or(50),
        q.offset.unwrap_or(0),
    )
    .map(Json)
    .map_err(map_error_response)
}

/// `POST /v1/commitments/{id}/snooze` (Phase 2 slice A): snooze an
/// upcoming commitment by `snooze_ms` (a duration, 1 ms .. 30 days). The
/// new deadline is computed from server time only (SEC-P2-01); no client
/// clock is accepted. Non-upcoming commitments are 422, unknown ids 404.
#[derive(Debug, Deserialize)]
struct SnoozeCommitmentWire {
    snooze_ms: i64,
}

async fn handle_snooze_commitment(
    State(state): State<ApiServerState>,
    AxumPath(commitment_id): AxumPath<String>,
    Json(body): Json<SnoozeCommitmentWire>,
) -> Result<Json<CommitmentRecord>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.snooze_commitment(&commitment_id, body.snooze_ms, clock_or_system_ms(None))
        .map(Json)
        .map_err(map_error_response)
}

/// `POST /v1/commitments/{id}/reschedule` (Phase 2 slice A): move an
/// upcoming commitment to a new local date and/or explicit instant.
/// An explicit instant must be in the future per server time
/// (SEC-P2-01). Non-upcoming commitments are 422, unknown ids 404.
#[derive(Debug, Deserialize)]
struct RescheduleCommitmentWire {
    due_local_date: Option<String>,
    due_at_ms: Option<i64>,
}

async fn handle_reschedule_commitment(
    State(state): State<ApiServerState>,
    AxumPath(commitment_id): AxumPath<String>,
    Json(body): Json<RescheduleCommitmentWire>,
) -> Result<Json<CommitmentRecord>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.reschedule_commitment(
        &commitment_id,
        body.due_local_date.as_deref(),
        body.due_at_ms,
        clock_or_system_ms(None),
    )
    .map(Json)
    .map_err(map_error_response)
}

/// `POST /v1/commitments/{id}/cancel` (Phase 2 slice A): cancel an
/// upcoming commitment. This is the only transition that reaches the
/// `cancelled` status. Re-cancelling is a safe no-op returning the
/// record; a completed commitment cannot be cancelled (422).
async fn handle_cancel_commitment(
    State(state): State<ApiServerState>,
    AxumPath(commitment_id): AxumPath<String>,
) -> Result<Json<CommitmentRecord>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.cancel_commitment(&commitment_id, clock_or_system_ms(None))
        .map(Json)
        .map_err(map_error_response)
}

/// `GET /v1/approvals` (Phase 2 slice A): durable approval list with
/// `state` filter (`pending`, `pending_review`, `decided`, `approved`,
/// `rejected`, `revoked`) and `limit`/`offset` pagination. Expiry is
/// judged by server time (`is_expired`).
#[derive(Debug, Deserialize)]
struct ApprovalListQuery {
    state: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn handle_list_approvals(
    State(state): State<ApiServerState>,
    Query(q): Query<ApprovalListQuery>,
) -> Result<Json<Vec<ApprovalRecord>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_approvals(
        q.state.as_deref(),
        q.limit.unwrap_or(50),
        q.offset.unwrap_or(0),
        clock_or_system_ms(None),
    )
    .map(Json)
    .map_err(map_error_response)
}

/// `POST /v1/approvals/{id}/approve|reject|defer` (Phase 2 slice A):
/// dedicated owner decisions on a pending approval. Only
/// valid-for-current-state actions are accepted: already-decided is
/// 422, expired is 403, approve requires the current action digest
/// (403 on mismatch). Defer leaves the request pending and recorded,
/// never approves. No client clock is accepted (SEC-P2-01).
#[derive(Debug, Deserialize)]
struct ApprovalDecideWire {
    expected_version: Option<i64>,
    current_action_digest: Option<String>,
    decided_by: Option<String>,
}

async fn decide_approval(
    state: ApiServerState,
    approval_id: String,
    body: ApprovalDecideWire,
    decision: ApprovalDecision,
) -> Result<Json<ApprovalDecisionResult>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.decide_approval(
        &approval_id,
        decision,
        body.expected_version,
        body.current_action_digest.as_deref(),
        body.decided_by.as_deref().unwrap_or("owner"),
        clock_or_system_ms(None),
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_approve_approval(
    State(state): State<ApiServerState>,
    AxumPath(approval_id): AxumPath<String>,
    Json(body): Json<ApprovalDecideWire>,
) -> Result<Json<ApprovalDecisionResult>, (StatusCode, Json<ApiErrorEnvelope>)> {
    decide_approval(state, approval_id, body, ApprovalDecision::Approve).await
}

async fn handle_reject_approval(
    State(state): State<ApiServerState>,
    AxumPath(approval_id): AxumPath<String>,
    Json(body): Json<ApprovalDecideWire>,
) -> Result<Json<ApprovalDecisionResult>, (StatusCode, Json<ApiErrorEnvelope>)> {
    decide_approval(state, approval_id, body, ApprovalDecision::Reject).await
}

async fn handle_defer_approval(
    State(state): State<ApiServerState>,
    AxumPath(approval_id): AxumPath<String>,
    Json(body): Json<ApprovalDecideWire>,
) -> Result<Json<ApprovalDecisionResult>, (StatusCode, Json<ApiErrorEnvelope>)> {
    decide_approval(state, approval_id, body, ApprovalDecision::Defer).await
}

async fn handle_today_view(
    State(state): State<ApiServerState>,
    Query(q): Query<ClockQuery>,
) -> Result<Json<TodayView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let tz = q.tz.as_deref().unwrap_or("America/Chicago");
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.build_today_view(tz, clock_or_system_ms(q.now_ms))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_needs_review(
    State(state): State<ApiServerState>,
    Query(q): Query<ClockQuery>,
) -> Result<Json<NeedsReviewView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.build_needs_review_view(clock_or_system_ms(q.now_ms))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_review_decide(
    State(state): State<ApiServerState>,
    Json(body): Json<ReviewDecisionWire>,
) -> Result<Json<ReviewDecisionResult>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.apply_review_decision(&body.decision, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "status": "ok", "service": "cognitive-controller" }))
}

#[derive(Debug, Deserialize)]
struct RotateTokenWire {
    new_token: String,
}

async fn handle_auth_rotate(
    State(state): State<ApiServerState>,
    Json(body): Json<RotateTokenWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let revoked_sessions = state
        .rotate_bearer_token(&body.new_token)
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!({
        "rotated": true,
        "revoked_sessions": revoked_sessions
    })))
}

async fn handle_career_list_profiles(
    State(state): State<ApiServerState>,
) -> Result<Json<Vec<CandidateProfileSummary>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_candidate_profiles()
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_career_list_snapshots(
    State(state): State<ApiServerState>,
) -> Result<Json<Vec<ApplicationSnapshotSummary>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_application_snapshots()
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_career_list_mocks(
    State(state): State<ApiServerState>,
) -> Result<Json<Vec<MockApplicationView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_mock_applications()
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_career_prepare(
    State(state): State<ApiServerState>,
    Json(body): Json<PrepareCareerWire>,
) -> Result<Json<PrepareCareerResponse>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let prepared = ctl
        .prepare_career_application(&body.profile_id, &body.job, body.now_ms)
        .map_err(map_error_response)?;
    let mock_draft = if body.start_mock {
        Some(
            ctl.start_mock_application(&body.profile_id, &prepared.snapshot.snapshot_id, body.now_ms)
                .map_err(map_error_response)?,
        )
    } else {
        None
    };
    Ok(Json(PrepareCareerResponse {
        prepared,
        mock_draft,
    }))
}

async fn handle_career_mock_start(
    State(state): State<ApiServerState>,
    Json(body): Json<StartMockWire>,
) -> Result<Json<MockAtsDraft>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.start_mock_application(&body.profile_id, &body.snapshot_id, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_career_mock_inspect(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<MockApplicationView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.inspect_mock_application(&id)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_career_mock_decide(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<DecideMockWire>,
) -> Result<Json<MockApplicationView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.decide_mock_application(&id, body.expected_version, body.decision, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_career_prepare_brief(
    State(state): State<ApiServerState>,
    AxumPath(snapshot_id): AxumPath<String>,
    Query(q): Query<ClockQuery>,
) -> Result<Json<InterviewBrief>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.prepare_interview_brief(&snapshot_id, clock_or_system_ms(q.now_ms))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_career_followup(
    State(state): State<ApiServerState>,
    AxumPath(snapshot_id): AxumPath<String>,
    Json(body): Json<InterviewFollowupWire>,
) -> Result<Json<CommitmentRecord>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.record_interview_followup(
        &snapshot_id,
        body.title.as_deref(),
        &body.due_local_date,
        &body.timezone,
        body.now_ms,
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_submit_goal(
    State(state): State<ApiServerState>,
    Json(body): Json<SubmitGoalWire>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.submit_goal_request(&body.request, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_query_goal(
    State(state): State<ApiServerState>,
    AxumPath(goal_id): AxumPath<String>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.query_goal(&goal_id)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_set_pause(
    State(state): State<ApiServerState>,
    Json(body): Json<SetPauseWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.set_global_pause(body.paused, body.reason.as_deref(), body.now_ms)
        .map(|()| Json(serde_json::json!({ "paused": body.paused })))
        .map_err(map_error_response)
}

async fn handle_claim_lease(
    State(state): State<ApiServerState>,
    Json(body): Json<ClaimLeaseWire>,
) -> Result<Json<Option<LeasedTask>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    // H-03 / SEC-P2-11: the lease deadline is computed from controller time;
    // the worker-supplied clock is ignored.
    ctl.claim_next_task(&body.worker_id, body.lease_duration_ms, clock_or_system_ms(None))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_heartbeat(
    State(state): State<ApiServerState>,
    Json(body): Json<HeartbeatWire>,
) -> Result<Json<i64>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.heartbeat(
        &body.task_id,
        &body.attempt_id,
        body.lease_generation,
        &body.checkpoint,
        body.extend_ms,
        // H-03 / SEC-P2-11: lease extension is computed from controller time;
        // the worker-supplied clock is ignored.
        clock_or_system_ms(None),
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_authorize(
    State(state): State<ApiServerState>,
    Json(body): Json<AuthorizeWire>,
) -> Result<Json<IssuedApproval>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    // H-03 / SEC-P2-11: approval issuance/expiry use controller time; the
    // worker-supplied clock is ignored.
    ctl.authorize_action(&body.proposal, clock_or_system_ms(None))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_revalidate(
    State(state): State<ApiServerState>,
    Json(body): Json<RevalidateWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.revalidate_before_dispatch(
        &body.task_id,
        body.lease_generation,
        &body.approval_id,
        &body.expected_action_digest,
        // H-03 / SEC-P2-11: lease and approval expiry are judged by controller
        // time; the worker-supplied clock is ignored.
        clock_or_system_ms(None),
    )
    .map(|()| Json(serde_json::json!({ "revalidated": true })))
    .map_err(map_error_response)
}

async fn handle_complete(
    State(state): State<ApiServerState>,
    Json(body): Json<CompleteWire>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.complete_verified(
        &body.task_id,
        body.lease_generation,
        &body.evidence,
        // H-03 / SEC-P2-11: the lease-expiry check uses controller time; the
        // worker-supplied clock is ignored.
        clock_or_system_ms(None),
    )
    .map(Json)
    .map_err(map_error_response)
}

#[derive(Debug, Serialize, Deserialize)]
struct CancelTaskWire {
    reason: Option<String>,
    now_ms: Option<i64>,
}

/// `POST /v1/tasks/{id}/cancel` (Phase 1 slice A, RQ-29): owner-initiated task
/// cancellation. Eligible non-terminal tasks move to `cancelled` with a
/// persisted history row; cancelling an already-terminal task is a safe
/// no-op (`already_terminal: true`, still 200); unknown tasks are 404.
async fn handle_cancel_task(
    State(state): State<ApiServerState>,
    AxumPath(task_id): AxumPath<String>,
    Json(body): Json<CancelTaskWire>,
) -> Result<Json<TaskCancelOutcome>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.cancel_task(
        &task_id,
        body.reason.as_deref().unwrap_or("cancelled_by_owner"),
        clock_or_system_ms(body.now_ms),
    )
    .map(Json)
    .map_err(map_error_response)
}

/// `GET /v1/tasks/{id}/cancelled` (Phase 1 slice D): cooperative
/// cancellation probe for remote workers -- whether the task has been
/// owner-cancelled. Read-only; unknown tasks are 404. No clock is accepted
/// or needed (SEC-P2-01: controller time only, and this read needs none).
#[derive(Debug, Serialize, Deserialize)]
struct TaskCancelledWire {
    task_id: String,
    cancelled: bool,
}

async fn handle_task_cancelled(
    State(state): State<ApiServerState>,
    AxumPath(task_id): AxumPath<String>,
) -> Result<Json<TaskCancelledWire>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let cancelled = ctl.is_task_cancelled(&task_id).map_err(map_error_response)?;
    Ok(Json(TaskCancelledWire { task_id, cancelled }))
}

/// `POST /v1/tasks/{id}/complete-thread-reply` body (Phase 1 slice C):
/// the worker-supplied clock is NOT accepted -- lease expiry uses
/// controller time (SEC-P2-01), mirroring `handle_complete`.
#[derive(Debug, Serialize, Deserialize)]
struct CompleteThreadReplyWire {
    lease_generation: i64,
    completion: ThreadReplyCompletion,
}

/// `POST /v1/tasks/{id}/append-thread-reply` body (Phase 1 slice C).
#[derive(Debug, Serialize, Deserialize)]
struct AppendThreadReplyWire {
    content: String,
    backend_id: String,
}

/// `GET /v1/tasks/{id}/thread-reply-context` (Phase 1 slice C): serves the
/// thread history + retrieval context a remote worker needs to answer a
/// `thread_message` task. Time is controller time; the worker sends none.
/// The claim that admitted this worker went through the same gated claim
/// path (H-01) as the in-process worker; this route only serves context.
async fn handle_get_thread_reply_context(
    State(state): State<ApiServerState>,
    AxumPath(task_id): AxumPath<String>,
) -> Result<Json<ThreadReplyContext>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.get_thread_reply_context(&task_id, clock_or_system_ms(None))
        .map(Json)
        .map_err(map_error_response)
}

/// `POST /v1/tasks/{id}/complete-thread-reply` (Phase 1 slice C): remote
/// completion for `thread_message` tasks through the same store path -- and
/// the same R3-01 idempotent completion semantics -- as the in-process
/// worker. The worker-supplied clock is ignored (SEC-P2-01).
async fn handle_complete_thread_reply(
    State(state): State<ApiServerState>,
    AxumPath(task_id): AxumPath<String>,
    Json(body): Json<CompleteThreadReplyWire>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.complete_thread_reply(
        &task_id,
        body.lease_generation,
        &body.completion,
        clock_or_system_ms(None),
    )
    .map(Json)
    .map_err(map_error_response)
}

/// `POST /v1/tasks/{id}/append-thread-reply` (Phase 1 slice C): remote
/// outcome-note append for `thread_message` tasks (e.g. after an
/// executable contract ran and completed through its own path). Appends
/// without changing task state; the worker-supplied clock is ignored.
async fn handle_append_thread_reply(
    State(state): State<ApiServerState>,
    AxumPath(task_id): AxumPath<String>,
    Json(body): Json<AppendThreadReplyWire>,
) -> Result<Json<ThreadReplyMessage>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.append_thread_reply_message(
        &task_id,
        &body.content,
        &body.backend_id,
        clock_or_system_ms(None),
    )
    .map(Json)
    .map_err(map_error_response)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AcquisitionWire {
    task_id: String,
    attempt_id: String,
    generation: i64,
}

async fn handle_acquisition(
    State(state): State<ApiServerState>, Json(body): Json<AcquisitionWire>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    lock_controller(&state.controller).map_err(map_error_response)?
        .defer_table_skill(&body.task_id, &body.attempt_id, body.generation, clock_or_system_ms(None))
        .map(Json).map_err(map_error_response)
}

async fn handle_fail(
    State(state): State<ApiServerState>,
    Json(body): Json<FailWire>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    // H-03 / SEC-P2-11: the lease-expiry check uses controller time; the
    // worker-supplied clock is ignored.
    ctl.report_malformed_inference(
        &body.task_id,
        body.lease_generation,
        &body.reason,
        clock_or_system_ms(None),
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_ambiguous(
    State(state): State<ApiServerState>,
    Json(body): Json<AmbiguousWire>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    // H-03 / SEC-P2-11: the lease-expiry check uses controller time; the
    // worker-supplied clock is ignored.
    ctl.report_ambiguous_effect(
        &body.task_id,
        body.lease_generation,
        &body.effect_key,
        &body.reason,
        clock_or_system_ms(None),
    )
    .map(Json)
    .map_err(map_error_response)
}

// --- Authenticated Remote Client ---

pub struct RemoteControllerClient {
    base_url: String,
    bearer_token: String,
    client: reqwest::blocking::Client,
}

impl RemoteControllerClient {
    pub fn new(
        base_url: impl Into<String>,
        bearer_token: impl Into<String>,
        timeout: Duration,
    ) -> Result<Self, ContractError> {
        let token = bearer_token.into();
        if token.trim().len() < MIN_AUTH_TOKEN_BYTES {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "client bearer token must be at least {MIN_AUTH_TOKEN_BYTES} bytes"
                ),
            });
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|e| ContractError::Storage(format!("init rpc client: {e}")))?;

        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            bearer_token: token,
            client,
        })
    }

    fn post_json<B: Serialize, R: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<R, ContractError> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .client
            .post(&url)
            .bearer_auth(&self.bearer_token)
            .json(body)
            .send()
            .map_err(|e| ContractError::Storage(format!("controller_unreachable ({url}): {e}")))?;
        Self::decode_response(resp)
    }

    fn get_json<R: DeserializeOwned>(&self, path: &str) -> Result<R, ContractError> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .client
            .get(&url)
            .bearer_auth(&self.bearer_token)
            .send()
            .map_err(|e| ContractError::Storage(format!("controller_unreachable ({url}): {e}")))?;
        Self::decode_response(resp)
    }

    fn decode_response<R: DeserializeOwned>(
        resp: reqwest::blocking::Response,
    ) -> Result<R, ContractError> {
        let status = resp.status();
        let bytes = resp
            .bytes()
            .map_err(|e| ContractError::Storage(format!("read rpc body: {e}")))?;
        if status.is_success() {
            serde_json::from_slice(&bytes)
                .map_err(|e| ContractError::Serialization(format!("decode rpc response: {e}")))
        } else if let Ok(env) = serde_json::from_slice::<ApiErrorEnvelope>(&bytes) {
            Err(env.error)
        } else {
            Err(ContractError::Storage(format!(
                "HTTP {}: {}",
                status,
                String::from_utf8_lossy(&bytes)
            )))
        }
    }

    pub fn submit_goal(
        &self,
        request: SubmitGoalRequest,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        self.post_json("/v1/goals", &SubmitGoalWire { request, now_ms })
    }

    pub fn query_goal(&self, goal_id: &str) -> Result<GoalSummary, ContractError> {
        self.get_json(&format!("/v1/goals/{goal_id}"))
    }

    pub fn set_global_pause(
        &self,
        paused: bool,
        reason: Option<String>,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        let _: serde_json::Value =
            self.post_json("/v1/control/pause", &SetPauseWire { paused, reason, now_ms })?;
        Ok(())
    }

    pub fn system_health(&self, now_ms: i64) -> Result<SystemHealthSnapshot, ContractError> {
        self.get_json(&format!("/v1/system/health?now_ms={now_ms}"))
    }

    pub fn register_worker(
        &self,
        registration: WorkerRegistration,
        now_ms: i64,
    ) -> Result<NodeHealthView, ContractError> {
        self.post_json(
            "/v1/workers/register",
            &RegisterWorkerWire {
                registration,
                now_ms,
            },
        )
    }

    pub fn capture_inbox(
        &self,
        request: CaptureInboxRequest,
        now_ms: i64,
    ) -> Result<InboxItem, ContractError> {
        self.post_json("/v1/inbox", &CaptureInboxWire { request, now_ms })
    }

    pub fn confirm_commitment(
        &self,
        request: ConfirmCommitmentRequest,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        self.post_json(
            "/v1/inbox/confirm",
            &ConfirmCommitmentWire { request, now_ms },
        )
    }

    pub fn complete_commitment(
        &self,
        commitment_id: &str,
        outcome_note: &str,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        self.post_json(
            &format!("/v1/commitments/{commitment_id}/complete"),
            &CompleteCommitmentWire {
                outcome_note: outcome_note.to_string(),
                now_ms,
            },
        )
    }

    pub fn today_view(&self, tz: &str, now_ms: i64) -> Result<TodayView, ContractError> {
        self.get_json(&format!("/v1/today?now_ms={now_ms}&tz={tz}"))
    }

    pub fn needs_review(&self, now_ms: i64) -> Result<NeedsReviewView, ContractError> {
        self.get_json(&format!("/v1/review?now_ms={now_ms}"))
    }

    pub fn decide_review(
        &self,
        decision: ReviewDecisionRequest,
        now_ms: i64,
    ) -> Result<ReviewDecisionResult, ContractError> {
        self.post_json("/v1/review/decide", &ReviewDecisionWire { decision, now_ms })
    }

    pub fn fetch_dashboard_html(&self, tz: &str, now_ms: i64) -> Result<String, ContractError> {
        let url = format!("{}/dashboard?now_ms={now_ms}&tz={tz}", self.base_url);
        let resp = self
            .client
            .get(&url)
            .bearer_auth(&self.bearer_token)
            .send()
            .map_err(|e| ContractError::Storage(format!("dashboard fetch failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(ContractError::Storage(format!(
                "dashboard HTTP {}",
                resp.status()
            )));
        }
        resp.text()
            .map_err(|e| ContractError::Storage(format!("dashboard body: {e}")))
    }

    pub fn post_dashboard_form(
        &self,
        path: &str,
        form_fields: &[(&str, &str)],
    ) -> Result<String, ContractError> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .client
            .post(&url)
            .bearer_auth(&self.bearer_token)
            .form(form_fields)
            .send()
            .map_err(|e| ContractError::Storage(format!("dashboard form post failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(ContractError::Storage(format!(
                "dashboard POST HTTP {}: {}",
                resp.status(),
                resp.text().unwrap_or_default()
            )));
        }
        resp.text()
            .map_err(|e| ContractError::Storage(format!("dashboard form body: {e}")))
    }

    pub fn list_career_profiles(&self) -> Result<Vec<CandidateProfileSummary>, ContractError> {
        self.get_json("/v1/career/profiles")
    }

    pub fn prepare_career_application(
        &self,
        profile_id: &str,
        job: JobPosting,
        start_mock: bool,
        now_ms: i64,
    ) -> Result<PrepareCareerResponse, ContractError> {
        self.post_json(
            "/v1/career/prepare",
            &PrepareCareerWire {
                profile_id: profile_id.to_string(),
                job,
                start_mock,
                now_ms,
            },
        )
    }

    pub fn start_mock_application(
        &self,
        profile_id: &str,
        snapshot_id: &str,
        now_ms: i64,
    ) -> Result<MockAtsDraft, ContractError> {
        self.post_json(
            "/v1/career/mock/start",
            &StartMockWire {
                profile_id: profile_id.to_string(),
                snapshot_id: snapshot_id.to_string(),
                now_ms,
            },
        )
    }

    pub fn inspect_mock_application(&self, id: &str) -> Result<MockApplicationView, ContractError> {
        self.get_json(&format!("/v1/career/mock/{id}"))
    }

    pub fn decide_mock_application(
        &self,
        id: &str,
        expected_version: i64,
        decision: MockDecisionWire,
        now_ms: i64,
    ) -> Result<MockApplicationView, ContractError> {
        self.post_json(
            &format!("/v1/career/mock/{id}/decide"),
            &DecideMockWire {
                expected_version,
                decision,
                now_ms,
            },
        )
    }

    pub fn prepare_interview_brief(
        &self,
        snapshot_id: &str,
        now_ms: i64,
    ) -> Result<InterviewBrief, ContractError> {
        self.post_json(
            &format!("/v1/career/briefs/{snapshot_id}?now_ms={now_ms}"),
            &serde_json::json!({}),
        )
    }

    pub fn record_interview_followup(
        &self,
        snapshot_id: &str,
        title: Option<String>,
        due_local_date: &str,
        timezone: &str,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        self.post_json(
            &format!("/v1/career/briefs/{snapshot_id}/followup"),
            &InterviewFollowupWire {
                title,
                due_local_date: due_local_date.to_string(),
                timezone: timezone.to_string(),
                now_ms,
            },
        )
    }
}

impl ControllerEndpoint for RemoteControllerClient {
    fn claim_next_task(
        &mut self,
        worker_id: &str,
        lease_duration_ms: i64,
        now_ms: i64,
    ) -> Result<Option<LeasedTask>, ContractError> {
        self.post_json(
            "/v1/leases/claim",
            &ClaimLeaseWire {
                worker_id: worker_id.to_string(),
                lease_duration_ms,
                now_ms,
            },
        )
    }

    fn heartbeat(
        &mut self,
        task_id: &str,
        attempt_id: &str,
        lease_generation: i64,
        checkpoint: &str,
        extend_ms: i64,
        now_ms: i64,
    ) -> Result<i64, ContractError> {
        self.post_json(
            "/v1/leases/heartbeat",
            &HeartbeatWire {
                task_id: task_id.to_string(),
                attempt_id: attempt_id.to_string(),
                lease_generation,
                checkpoint: checkpoint.to_string(),
                extend_ms,
                now_ms,
            },
        )
    }

    fn authorize_action(
        &mut self,
        proposal: &ProposedAction,
        now_ms: i64,
    ) -> Result<IssuedApproval, ContractError> {
        self.post_json(
            "/v1/approvals/authorize",
            &AuthorizeWire {
                proposal: proposal.clone(),
                now_ms,
            },
        )
    }

    fn revalidate_before_dispatch(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        approval_id: &str,
        expected_action_digest: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        let _: serde_json::Value = self.post_json(
            "/v1/approvals/revalidate",
            &RevalidateWire {
                task_id: task_id.to_string(),
                lease_generation,
                approval_id: approval_id.to_string(),
                expected_action_digest: expected_action_digest.to_string(),
                now_ms,
            },
        )?;
        Ok(())
    }

    fn complete_verified(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        evidence: &VerifiedEffectEvidence,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        self.post_json(
            "/v1/tasks/complete",
            &CompleteWire {
                task_id: task_id.to_string(),
                lease_generation,
                evidence: evidence.clone(),
                now_ms,
            },
        )
    }

    fn defer_table_skill(
        &mut self, task_id: &str, attempt_id: &str, generation: i64, _now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        self.post_json("/v1/tasks/acquisition", &AcquisitionWire {
            task_id: task_id.into(), attempt_id: attempt_id.into(), generation,
        })
    }

    fn report_malformed_inference(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        reason: &str,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        self.post_json(
            "/v1/tasks/fail",
            &FailWire {
                task_id: task_id.to_string(),
                lease_generation,
                reason: reason.to_string(),
                now_ms,
            },
        )
    }

    fn report_ambiguous_effect(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        effect_key: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        self.post_json(
            "/v1/tasks/ambiguous",
            &AmbiguousWire {
                task_id: task_id.to_string(),
                lease_generation,
                effect_key: effect_key.to_string(),
                reason: reason.to_string(),
                now_ms,
            },
        )
    }

    fn get_thread_reply_context(
        &mut self,
        task_id: &str,
        _now_ms: i64,
    ) -> Result<ThreadReplyContext, ContractError> {
        self.get_json(&format!("/v1/tasks/{task_id}/thread-reply-context"))
    }

    fn complete_thread_reply(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        completion: &ThreadReplyCompletion,
        _now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        self.post_json(
            &format!("/v1/tasks/{task_id}/complete-thread-reply"),
            &CompleteThreadReplyWire {
                lease_generation,
                completion: completion.clone(),
            },
        )
    }

    fn append_thread_reply_message(
        &mut self,
        task_id: &str,
        content: &str,
        backend_id: &str,
        _now_ms: i64,
    ) -> Result<ThreadReplyMessage, ContractError> {
        self.post_json(
            &format!("/v1/tasks/{task_id}/append-thread-reply"),
            &AppendThreadReplyWire {
                content: content.to_string(),
                backend_id: backend_id.to_string(),
            },
        )
    }

    fn is_task_cancelled(&mut self, task_id: &str) -> Result<bool, ContractError> {
        let wire: TaskCancelledWire =
            self.get_json(&format!("/v1/tasks/{task_id}/cancelled"))?;
        Ok(wire.cancelled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Poison `mutex` by panicking in a thread while holding its guard.
    fn poison_mutex<T: Send + 'static>(mutex: &Arc<Mutex<T>>) {
        let mutex = Arc::clone(mutex);
        let holder = std::thread::spawn(move || {
            let _guard = mutex.lock().unwrap();
            panic!("H-04 test: intentional poison");
        });
        assert!(holder.join().is_err(), "poisoning thread should panic");
    }

    /// Poison `lock` by panicking in a thread while holding its write guard.
    fn poison_rwlock<T: Send + Sync + 'static>(lock: &Arc<std::sync::RwLock<T>>) {
        let lock = Arc::clone(lock);
        let holder = std::thread::spawn(move || {
            let _guard = lock.write().unwrap();
            panic!("H-04 test: intentional poison");
        });
        assert!(holder.join().is_err(), "poisoning thread should panic");
    }

    #[test]
    fn poisoned_lock_mapping_fails_closed_without_panicking() {
        // `lock_controller` delegates to `map_mutex_lock`: poison a plain
        // mutex the same way and assert the mapping returns a 500-class
        // Storage error (never a panic, never recovered state) on every
        // attempt, including a repeat call after the first failure.
        let mutex = Arc::new(Mutex::new(0u32));
        assert!(map_mutex_lock(mutex.lock(), "controller mutex").is_ok());
        poison_mutex(&mutex);
        for _ in 0..2 {
            let err = map_mutex_lock(mutex.lock(), "controller mutex").unwrap_err();
            assert!(matches!(err, ContractError::Storage(_)), "{err}");
            assert!(err.to_string().contains("poisoned"), "{err}");
        }
    }

    #[test]
    fn poisoned_session_store_fails_closed() {
        let sessions = Arc::new(Mutex::new(OwnerSessionStore::default()));
        assert!(lock_sessions(&sessions).is_ok());
        poison_mutex(&sessions);
        let err = lock_sessions(&sessions).unwrap_err();
        assert!(matches!(err, ContractError::Storage(_)), "{err}");
        assert!(err.to_string().contains("session mutex"), "{err}");
        // A second attempt still fails closed instead of panicking.
        assert!(lock_sessions(&sessions).is_err());
    }

    #[test]
    fn poisoned_token_rwlock_fails_closed() {
        let token = Arc::new(std::sync::RwLock::new(
            b"test-bearer-token-0123456789".to_vec(),
        ));
        assert!(read_expected_token(&token).is_ok());
        assert!(write_expected_token(&token).is_ok());
        poison_rwlock(&token);
        for err in [
            read_expected_token(&token).unwrap_err(),
            write_expected_token(&token).unwrap_err(),
        ] {
            assert!(matches!(err, ContractError::Storage(_)), "{err}");
            assert!(err.to_string().contains("token rwlock"), "{err}");
        }
    }
}
