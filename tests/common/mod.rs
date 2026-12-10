#![allow(dead_code)]
//! Shared helpers for integration tests: register a worker so the gated lease-claim
//! admission contract (H-01) admits it.
//!
//! Every production lease claim routes through
//! `DurableStore::claim_next_task_for_registered_worker`, which requires a live
//! registration (compatible protocol, fresh heartbeat, `model_ready`, capability
//! match). Tests that claim through `ControllerService` — directly or via
//! `WorkerRuntime::process_next_task` — must register their workers first.
//! Both helpers use a 24h heartbeat TTL so logical time jumps inside a test stay
//! covered by a single registration.

use cognitive_contracts::ops::{WorkerRegistration, ACTIVE_PROTOCOL_VERSION};
use cognitive_contracts::ControllerHost;
use cognitive_controller::ControllerService;

/// Register a healthy LLM-capable test worker: holds `classify_note`,
/// `inference.local_http`, and `inference.system2` (the default task requirement),
/// with `model_ready == true`.
pub fn register_test_worker(ctl: &mut ControllerService, worker_id: &str, now_ms: i64) {
    ctl.register_worker_heartbeat(
        &WorkerRegistration {
            worker_id: worker_id.to_string(),
            protocol_version: ACTIVE_PROTOCOL_VERSION,
            capabilities: vec![
                "classify_note".to_string(),
                "inference.local_http".to_string(),
                "inference.system2".to_string(),
            ],
            model_ready: true,
            suspended_reason: None,
            free_storage_bytes: 1024 * 1024 * 1024,
            sampled_at_ms: now_ms,
            heartbeat_ttl_ms: 86_400_000,
        },
        now_ms,
    )
    .unwrap_or_else(|e| panic!("register test worker '{worker_id}': {e}"));
}

/// Register a No-LLM test worker: holds `classify_note` + `inference.no_llm`, reports
/// `model_ready == false` by design, and stays claim-eligible via the M-12 rule.
pub fn register_test_no_llm_worker(ctl: &mut ControllerService, worker_id: &str, now_ms: i64) {
    ctl.register_worker_heartbeat(
        &WorkerRegistration {
            worker_id: worker_id.to_string(),
            protocol_version: ACTIVE_PROTOCOL_VERSION,
            capabilities: vec!["classify_note".to_string(), "inference.no_llm".to_string()],
            model_ready: false,
            suspended_reason: Some("no_llm_mode_active".to_string()),
            free_storage_bytes: 1024 * 1024 * 1024,
            sampled_at_ms: now_ms,
            heartbeat_ttl_ms: 86_400_000,
        },
        now_ms,
    )
    .unwrap_or_else(|e| panic!("register test no-llm worker '{worker_id}': {e}"));
}
