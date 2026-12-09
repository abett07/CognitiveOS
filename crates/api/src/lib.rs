//! Phase 4 authenticated HTTP controller-worker & operator RPC transport (§10, §15).
//!
//! Security properties:
//! - Loopback-by-default bind guard (`validate_bind_security`): non-loopback binds (e.g., private
//!   WireGuard / Tailscale interface) require explicit `allow_private_network = true`.
//! - Every endpoint requires a `Bearer <token>` header verified in constant time (`subtle::ConstantTimeEq`)
//!   with minimum token length >= 24 bytes.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use cognitive_contracts::ops::{
    CaptureInboxRequest, CommitmentRecord, ConfirmCommitmentRequest, InboxItem, NeedsReviewView,
    NodeHealthView, ReviewDecisionRequest, ReviewDecisionResult, SystemHealthSnapshot, TodayView,
    WorkerRegistration,
};
use cognitive_contracts::{
    ContractError, ControllerEndpoint, ControllerHost, GoalSummary, IssuedApproval, LeasedTask,
    ProposedAction, SubmitGoalRequest, VerifiedEffectEvidence,
};
use cognitive_dashboard::{render_dashboard_html, DashboardModel};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use subtle::ConstantTimeEq;

pub const MIN_AUTH_TOKEN_BYTES: usize = 24;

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

#[derive(Clone)]
pub struct ApiServerState {
    pub controller: Arc<Mutex<Box<dyn ControllerHost>>>,
    expected_token: Arc<Vec<u8>>,
}

impl ApiServerState {
    pub fn new<H: ControllerHost>(controller: H, bearer_token: String) -> Self {
        Self {
            controller: Arc::new(Mutex::new(Box::new(controller))),
            expected_token: Arc::new(bearer_token.into_bytes()),
        }
    }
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

async fn bearer_auth_middleware(
    State(state): State<ApiServerState>,
    req: Request,
    next: Next,
) -> Response {
    let authorized = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|tok| constant_time_token_eq(&state.expected_token, tok.as_bytes()))
        .unwrap_or(false);

    if !authorized {
        return map_error_response(ContractError::Unauthorized(
            "missing or invalid bearer credential".to_string(),
        ))
        .into_response();
    }

    next.run(req).await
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
    pub worker_id: String,
    pub lease_duration_ms: i64,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HeartbeatWire {
    pub task_id: String,
    pub attempt_id: String,
    pub lease_generation: i64,
    pub checkpoint: String,
    pub extend_ms: i64,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AuthorizeWire {
    pub proposal: ProposedAction,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RevalidateWire {
    pub task_id: String,
    pub lease_generation: i64,
    pub approval_id: String,
    pub expected_action_digest: String,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CompleteWire {
    pub task_id: String,
    pub lease_generation: i64,
    pub evidence: VerifiedEffectEvidence,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FailWire {
    pub task_id: String,
    pub lease_generation: i64,
    pub reason: String,
    pub now_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AmbiguousWire {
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

fn clock_or_system_ms(opt: Option<i64>) -> i64 {
    opt.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    })
}

pub fn build_authenticated_router(state: ApiServerState) -> Router {
    Router::new()
        .route("/dashboard", get(handle_dashboard))
        .route("/v1/health", get(handle_health))
        .route("/v1/system/health", get(handle_system_health))
        .route("/v1/workers/register", post(handle_register_worker))
        .route("/v1/goals", post(handle_submit_goal))
        .route("/v1/goals/{goal_id}", get(handle_query_goal))
        .route("/v1/control/pause", post(handle_set_pause))
        .route("/v1/inbox", get(handle_list_inbox).post(handle_capture_inbox))
        .route("/v1/inbox/confirm", post(handle_confirm_commitment))
        .route("/v1/commitments/{commitment_id}/complete", post(handle_complete_commitment))
        .route("/v1/today", get(handle_today_view))
        .route("/v1/review", get(handle_needs_review))
        .route("/v1/review/decide", post(handle_review_decide))
        .route("/v1/leases/claim", post(handle_claim_lease))
        .route("/v1/leases/heartbeat", post(handle_heartbeat))
        .route("/v1/approvals/authorize", post(handle_authorize))
        .route("/v1/approvals/revalidate", post(handle_revalidate))
        .route("/v1/tasks/complete", post(handle_complete))
        .route("/v1/tasks/fail", post(handle_fail))
        .route("/v1/tasks/ambiguous", post(handle_ambiguous))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            bearer_auth_middleware,
        ))
        .with_state(state)
}

async fn handle_dashboard(
    State(state): State<ApiServerState>,
    Query(q): Query<ClockQuery>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(q.now_ms);
    let tz = q.tz.as_deref().unwrap_or("America/Chicago");
    let ctl = state.controller.lock().expect("controller mutex");
    let health = ctl.health_snapshot(now_ms).map_err(map_error_response)?;
    let today = ctl
        .build_today_view(tz, now_ms)
        .map_err(map_error_response)?;
    let inbox = ctl.list_inbox_items().map_err(map_error_response)?;
    let review = ctl
        .build_needs_review_view(now_ms)
        .map_err(map_error_response)?;

    let html = render_dashboard_html(&DashboardModel {
        health: &health,
        today: &today,
        inbox: &inbox,
        review: &review,
        status_announcement: q.notice.as_deref(),
    });
    Ok(Html(html))
}

async fn handle_system_health(
    State(state): State<ApiServerState>,
    Query(q): Query<ClockQuery>,
) -> Result<Json<SystemHealthSnapshot>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = state.controller.lock().expect("controller mutex");
    ctl.health_snapshot(clock_or_system_ms(q.now_ms))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_register_worker(
    State(state): State<ApiServerState>,
    Json(body): Json<RegisterWorkerWire>,
) -> Result<Json<NodeHealthView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.register_worker_heartbeat(&body.registration, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_capture_inbox(
    State(state): State<ApiServerState>,
    Json(body): Json<CaptureInboxWire>,
) -> Result<Json<InboxItem>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.capture_inbox_item(&body.request, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_list_inbox(
    State(state): State<ApiServerState>,
) -> Result<Json<Vec<InboxItem>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = state.controller.lock().expect("controller mutex");
    ctl.list_inbox_items().map(Json).map_err(map_error_response)
}

async fn handle_confirm_commitment(
    State(state): State<ApiServerState>,
    Json(body): Json<ConfirmCommitmentWire>,
) -> Result<Json<CommitmentRecord>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.confirm_inbox_commitment(&body.request, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_complete_commitment(
    State(state): State<ApiServerState>,
    AxumPath(commitment_id): AxumPath<String>,
    Json(body): Json<CompleteCommitmentWire>,
) -> Result<Json<CommitmentRecord>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.complete_commitment(&commitment_id, &body.outcome_note, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_today_view(
    State(state): State<ApiServerState>,
    Query(q): Query<ClockQuery>,
) -> Result<Json<TodayView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let tz = q.tz.as_deref().unwrap_or("America/Chicago");
    let ctl = state.controller.lock().expect("controller mutex");
    ctl.build_today_view(tz, clock_or_system_ms(q.now_ms))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_needs_review(
    State(state): State<ApiServerState>,
    Query(q): Query<ClockQuery>,
) -> Result<Json<NeedsReviewView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = state.controller.lock().expect("controller mutex");
    ctl.build_needs_review_view(clock_or_system_ms(q.now_ms))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_review_decide(
    State(state): State<ApiServerState>,
    Json(body): Json<ReviewDecisionWire>,
) -> Result<Json<ReviewDecisionResult>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.apply_review_decision(&body.decision, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "status": "ok", "service": "cognitive-controller" }))
}

async fn handle_submit_goal(
    State(state): State<ApiServerState>,
    Json(body): Json<SubmitGoalWire>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.submit_goal_request(&body.request, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_query_goal(
    State(state): State<ApiServerState>,
    AxumPath(goal_id): AxumPath<String>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = state.controller.lock().expect("controller mutex");
    ctl.query_goal(&goal_id)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_set_pause(
    State(state): State<ApiServerState>,
    Json(body): Json<SetPauseWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.set_global_pause(body.paused, body.reason.as_deref(), body.now_ms)
        .map(|()| Json(serde_json::json!({ "paused": body.paused })))
        .map_err(map_error_response)
}

async fn handle_claim_lease(
    State(state): State<ApiServerState>,
    Json(body): Json<ClaimLeaseWire>,
) -> Result<Json<Option<LeasedTask>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.claim_next_task(&body.worker_id, body.lease_duration_ms, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_heartbeat(
    State(state): State<ApiServerState>,
    Json(body): Json<HeartbeatWire>,
) -> Result<Json<i64>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.heartbeat(
        &body.task_id,
        &body.attempt_id,
        body.lease_generation,
        &body.checkpoint,
        body.extend_ms,
        body.now_ms,
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_authorize(
    State(state): State<ApiServerState>,
    Json(body): Json<AuthorizeWire>,
) -> Result<Json<IssuedApproval>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.authorize_action(&body.proposal, body.now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_revalidate(
    State(state): State<ApiServerState>,
    Json(body): Json<RevalidateWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.revalidate_before_dispatch(
        &body.task_id,
        body.lease_generation,
        &body.approval_id,
        &body.expected_action_digest,
        body.now_ms,
    )
    .map(|()| Json(serde_json::json!({ "revalidated": true })))
    .map_err(map_error_response)
}

async fn handle_complete(
    State(state): State<ApiServerState>,
    Json(body): Json<CompleteWire>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.complete_verified(
        &body.task_id,
        body.lease_generation,
        &body.evidence,
        body.now_ms,
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_fail(
    State(state): State<ApiServerState>,
    Json(body): Json<FailWire>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.report_malformed_inference(
        &body.task_id,
        body.lease_generation,
        &body.reason,
        body.now_ms,
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_ambiguous(
    State(state): State<ApiServerState>,
    Json(body): Json<AmbiguousWire>,
) -> Result<Json<GoalSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = state.controller.lock().expect("controller mutex");
    ctl.report_ambiguous_effect(
        &body.task_id,
        body.lease_generation,
        &body.effect_key,
        &body.reason,
        body.now_ms,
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
}
