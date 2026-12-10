use axum::{
    extract::{DefaultBodyLimit, Form, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
    Router,
};
use cognitive_contracts::ContractError;
use cognitive_dashboard::assistant::render;
use serde::Deserialize;

use crate::{clock_or_system_ms, ApiServerState};

pub(super) fn routes() -> Router<ApiServerState> {
    Router::new().route("/dashboard/assistant", get(show).post(send))
        .layer(DefaultBodyLimit::max(16 * 1024))
}

#[derive(Deserialize)]
struct Selection { thread: Option<String> }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendTurn { thread: Option<String>, request: String, prompt: String }

fn private(mut response: Response) -> Response {
    response.headers_mut().insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response
}

fn page(state: &ApiServerState, thread: Option<&str>, notice: Option<&str>, draft: &str, status: StatusCode) -> Response {
    let ctl = state.controller.lock().expect("controller mutex");
    let policy = |view, msg, code| private((code, Html(render(view, state.assistant_enabled, msg, draft))).into_response());
    match ctl.assistant_view(thread) {
        Ok(ref view) => policy(Some(view), notice, status),
        Err(ContractError::NotFound(_)) => policy(None, Some("This conversation is not available."), StatusCode::NOT_FOUND),
        Err(_) => policy(None, Some("Assistant is temporarily unavailable. Try again."), StatusCode::SERVICE_UNAVAILABLE),
    }
}

async fn show(State(state): State<ApiServerState>, Query(select): Query<Selection>) -> Response {
    page(&state, select.thread.as_deref(), None, "", StatusCode::OK)
}

async fn send(State(state): State<ApiServerState>, headers: HeaderMap, Form(form): Form<SendTurn>) -> Response {
    // This browser-only mutation requires same-origin, not a best-effort absence of cross-site headers.
    let origin = headers.get(header::ORIGIN).and_then(|h| h.to_str().ok());
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    if !host.is_some_and(|host| origin.is_some_and(|origin| {
        crate::is_loopback_origin(origin) && origin == format!("http://{host}")
    })) {
        return private(StatusCode::FORBIDDEN.into_response());
    }
    let thread = form.thread.as_deref();
    if !state.assistant_enabled {
        return page(&state, thread, Some("Local inference is not configured. Your message was not sent."), &form.prompt, StatusCode::SERVICE_UNAVAILABLE);
    }
    let result = state.controller.lock().expect("controller mutex")
        .queue_assistant_turn(thread, &form.request, &form.prompt, clock_or_system_ms(None));
    match result {
        Ok(id) => private(Redirect::to(&format!("/dashboard/assistant?thread={id}")).into_response()),
        Err(ContractError::GlobalPauseActive {..}) =>
            page(&state, thread, Some("The system is paused. Your message was not sent."), &form.prompt, StatusCode::CONFLICT),
        Err(_) => page(&state, thread, Some("Message not sent. Wait for any pending reply and check the message length before trying again."),
            &form.prompt, StatusCode::UNPROCESSABLE_ENTITY),
    }
}
