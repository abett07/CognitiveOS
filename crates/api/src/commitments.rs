//! Browser-only native Inbox and commitment actions; the JSON API remains compatible.
use axum::{
    extract::{DefaultBodyLimit, Form, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::post,
    Router,
};
use cognitive_contracts::{
    ops::{CaptureInboxRequest, ConfirmCommitmentRequest},
    ContractError,
};
use cognitive_memory::inbox_today::parse_ymd;
use serde::Deserialize;

use crate::{clock_or_system_ms, render_dashboard_from_controller, ApiServerState};

const OUTCOME: &str = "Completed from Today";

pub(super) fn routes() -> Router<ApiServerState> {
    Router::new()
        .route("/dashboard/inbox/submit",post(capture))
        .route("/dashboard/inbox/confirm",post(confirm))
        .route("/dashboard/commitments/complete",post(complete))
        .layer(DefaultBodyLimit::max(32 * 1024))
}

pub(super) fn browser_timezone(tz: &str) -> &str {
    match tz {
        "UTC" | "America/Chicago" | "America/New_York" | "America/Denver" | "America/Los_Angeles" => tz,
        _ => "America/Chicago",
    }
}

fn same_origin(headers: &HeaderMap) -> bool {
    let origin=headers.get(header::ORIGIN).and_then(|v|v.to_str().ok());
    let host=headers.get(header::HOST).and_then(|v|v.to_str().ok());
    host.is_some_and(|host| origin.is_some_and(|origin|
        crate::is_loopback_origin(origin) && origin==format!("http://{host}")))
}

fn private(mut response: Response) -> Response {
    response.headers_mut().insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response
}

fn redirect(tz: &str, notice: &'static str, anchor: &'static str) -> Response {
    private(Redirect::to(&format!("/dashboard?tz={tz}&notice={notice}#{anchor}")).into_response())
}

fn invalid(state: &ApiServerState, tz: &str, code: StatusCode, message: &'static str) -> Response {
    let ctl=state.controller.lock().expect("controller mutex");
    let result=render_dashboard_from_controller(ctl.as_ref(),tz,clock_or_system_ms(None),Some(message),None);
    private(match result {
        Ok(html)=>(code,html).into_response(),
        Err(_)=>StatusCode::SERVICE_UNAVAILABLE.into_response(),
    })
}

fn error(state: &ApiServerState, tz: &str, error: ContractError) -> Response {
    match error {
        ContractError::ConflictingRequestId {..} | ContractError::InvalidState(_) | ContractError::NotFound(_) =>
            invalid(state,tz,StatusCode::CONFLICT,"This form is no longer current. Review the Inbox or Today and try again."),
        _ => invalid(state,tz,StatusCode::SERVICE_UNAVAILABLE,"Your change could not be saved. Try again."),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaptureForm {capture_id: String, raw_text: String, tz: String}

async fn capture(State(state): State<ApiServerState>, headers: HeaderMap, Form(form): Form<CaptureForm>) -> Response {
    if !same_origin(&headers) {return private(StatusCode::FORBIDDEN.into_response());}
    let tz=browser_timezone(&form.tz);
    if tz!=form.tz || form.raw_text.trim().is_empty() || form.raw_text.chars().count()>2000
        || form.capture_id.is_empty() || form.capture_id.len()>80
        || !form.capture_id.bytes().all(|b| b.is_ascii_digit() || b==b'-') {
        return invalid(&state,tz,StatusCode::UNPROCESSABLE_ENTITY,"Enter an Inbox note of 1–2,000 characters.");
    }
    let req=CaptureInboxRequest {
        request_id:format!("dash-capture-{}",form.capture_id),raw_text:form.raw_text, source:"dashboard".into(),
        scope:"inbox.personal".into(),url_ref:None,owner_timezone:tz.into(),
    };
    let result=state.controller.lock().expect("controller mutex").capture_inbox_item(&req,clock_or_system_ms(None));
    match result {
        Ok(_)=>redirect(tz,"Captured%20Inbox%20item","heading-inbox"),
        Err(err)=>error(&state,tz,err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfirmForm {inbox_id: String, title: String, due_local_date: String, tz: String}

async fn confirm(State(state): State<ApiServerState>, headers: HeaderMap, Form(form): Form<ConfirmForm>) -> Response {
    if !same_origin(&headers) {return private(StatusCode::FORBIDDEN.into_response());}
    let tz=browser_timezone(&form.tz);
    let title=form.title.trim();
    if tz!=form.tz || parse_ymd(&form.due_local_date).is_none() || title.is_empty() || title.chars().count()>120 {
        return invalid(&state,tz,StatusCode::UNPROCESSABLE_ENTITY,"Enter a commitment title and a valid local date.");
    }
    let result={
        let mut ctl=state.controller.lock().expect("controller mutex");
        ctl.list_inbox_items().and_then(|items| {
            if !items.iter().any(|item| item.inbox_id==form.inbox_id && item.scope=="inbox.personal") {
                return Err(ContractError::NotFound("personal Inbox item".into()));
            }
            ctl.confirm_inbox_commitment(&ConfirmCommitmentRequest {
                confirm_request_id: format!("dash-confirm-{}",cognitive_contracts::sha256_hex(form.inbox_id.as_bytes())),
                inbox_id:form.inbox_id,title:title.into(),due_local_date:Some(form.due_local_date),
                due_at_ms:None,is_all_day:true,timezone:tz.into(),
            },clock_or_system_ms(None))
        })
    };
    match result {
        Ok(_)=>redirect(tz,"Commitment%20confirmed","heading-today"),
        Err(err)=>error(&state,tz,err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompleteForm {commitment_id: String, expected_version: i64, tz: String}

async fn complete(State(state): State<ApiServerState>, headers: HeaderMap, Form(form): Form<CompleteForm>) -> Response {
    if !same_origin(&headers) {return private(StatusCode::FORBIDDEN.into_response());}
    let tz=browser_timezone(&form.tz);
    if tz!=form.tz || form.expected_version<1 {
        return invalid(&state,tz,StatusCode::UNPROCESSABLE_ENTITY,"Open Today for the current commitment.");
    }
    let result=state.controller.lock().expect("controller mutex").complete_commitment_at_version(
        &form.commitment_id,OUTCOME,form.expected_version,clock_or_system_ms(None),
    );
    match result {
        Ok(_)=>redirect(tz,"Commitment%20completed","heading-today"),
        Err(err)=>error(&state,tz,err),
    }
}
