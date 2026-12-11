//! [Fixture: Loopback HTTP Wire Test] Synthetic responses and a real worker process.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Command, Output};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cognitive_cognition::GoalBudget;
use cognitive_contracts::{sha256_hex, GoalSummary, TaskStatus};
use cognitive_controller::ControllerService;
use cognitive_inference::LocalHttpLlamaBackend;
use cognitive_policy::PolicyConfig;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

const MODEL: &str = "strata-wire-model";
const CHAT: &str = "/v1/chat/completions";

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

struct Fixture {
    root: tempfile::TempDir,
    goal: GoalSummary,
}

impl Fixture {
    fn new(max_tokens: u32) -> Self {
        let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let mut controller = open_controller(root.path());
        let note = root.path().join("note.txt");
        std::fs::write(&note, "Organize the Rust release project").unwrap();
        let goal = controller.submit_note_goal("fixture", "owner", "notes.local", &note, now_ms()).unwrap();
        controller.store_mut().set_goal_budget(
            &goal.goal_id,
            &GoalBudget { max_steps: 2, max_tokens, max_wall_ms: 20_000 },
            now_ms(),
        ).unwrap();
        Self { root, goal }
    }

    fn worker(&self, wire: &Wire) -> Command {
        let mut worker = Command::new(env!("CARGO_BIN_EXE_cognitive-worker"));
        worker.env_clear()
            .args(["--worker-id", "strata-fixture", "--model-id", MODEL])
            .arg("--inference-endpoint").arg(wire.endpoint())
            .arg("--database").arg(self.root.path().join("controller.db"))
            .arg("--sandbox-root").arg(self.root.path().join("artifacts"));
        worker
    }

    fn strata_worker(&self, wire: &Wire) -> Command {
        let mut worker = self.worker(wire);
        worker.args(["--inference-profile", "strata", "--strata-goal-id", &self.goal.goal_id]);
        worker
    }

    fn summary(&self) -> GoalSummary {
        open_controller(self.root.path()).query_goal(&self.goal.goal_id).unwrap()
    }

    fn assert_budget(&self, attempts: u32, wall_ms: u64) {
        let controller = open_controller(self.root.path());
        let usage = controller.store().goal_budget_usage(&self.goal.goal_id).unwrap().unwrap();
        assert_eq!(usage.steps_used, attempts);
        assert_eq!(usage.prompt_tokens_used, 8064 * attempts);
        assert_eq!(usage.completion_tokens_used, 128 * attempts);
        assert_eq!(usage.wall_ms_used, wall_ms);
        assert!(usage.exhausted_reason.is_none());
    }

    fn assert_no_effect(&self) {
        let db = Connection::open_with_flags(
            self.root.path().join("controller.db"), OpenFlags::SQLITE_OPEN_READ_ONLY,
        ).unwrap();
        let counts = db.query_row(
            "SELECT (SELECT count(*) FROM approvals), (SELECT count(*) FROM effects),
                    (SELECT count(*) FROM workspace_artifacts)",
            [], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?)),
        ).unwrap();
        assert_eq!(counts, (0, 0, 0));
        assert!(self.summary().result_artifact_ref.is_none());
        assert!(std::fs::read_dir(self.root.path().join("artifacts"))
            .map(|mut dir| dir.next().is_none()).unwrap_or_else(|error| {
                assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
                true
            }));
    }
}

fn open_controller(root: &std::path::Path) -> ControllerService {
    ControllerService::open(
        &root.join("controller.db"),
        PolicyConfig::strict_local_slice(root.join("artifacts"), false),
    ).unwrap()
}

struct Reply {
    status: u16,
    location: &'static str,
    body: String,
}

impl From<Value> for Reply {
    fn from(body: Value) -> Self {
        Self { status: 200, location: "", body: body.to_string() }
    }
}

type Requests = Arc<Mutex<Vec<(String, Value)>>>;

struct Wire {
    addr: SocketAddr,
    requests: Requests,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Wire {
    fn new(mut reply: impl FnMut(&str) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests: Requests = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let received = requests.clone();
        let stopping = stop.clone();
        let thread = thread::spawn(move || {
            for connection in listener.incoming() {
                if stopping.load(Ordering::Acquire) {
                    break;
                }
                let stream = connection.unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap().to_owned();
                let mut length = 0;
                loop {
                    line.clear();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let request = if body.is_empty() { Value::Null } else { serde_json::from_slice(&body).unwrap() };
                received.lock().unwrap().push((path.clone(), request));
                let Reply { status, body, location } = reply(&path);
                // Close-delimited bodies exercise the read limit without Content-Length.
                let _ = write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status} Fixture\r\nConnection: close\r\nContent-Type: application/json\r\n{location}\r\n{body}",
                );
            }
        });
        Self { addr, requests, stop, thread: Some(thread) }
    }

    fn endpoint(&self) -> String {
        format!("http://{}{CHAT}", self.addr)
    }

    fn paths(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().map(|(path, _)| path.clone()).collect()
    }

    fn posts(&self) -> Vec<Value> {
        self.requests.lock().unwrap().iter()
            .filter(|(path, _)| path == CHAT).map(|(_, body)| body.clone()).collect()
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        let result = self.thread.take().unwrap().join();
        if !thread::panicking() {
            result.unwrap();
        }
    }
}

fn metadata(path: &str) -> Value {
    match path {
        "/health" => json!({
            "status": "ok", "loaded": true, "service": "strata", "model": MODEL, "max_context": 8192
        }),
        "/v1/models" => json!({"data": [{
            "id": MODEL, "owned_by": "strata", "status": {"value": "loaded"}, "context_length": 8192
        }]}),
        "/slots" => json!([{"id": 0, "is_processing": false, "n_ctx": 8192}]),
        other => panic!("unexpected request: {other}"),
    }
}

fn completion(content: &str) -> Value {
    json!({
        "model": MODEL,
        "choices": [{"index": 0, "finish_reason": "stop", "message": {
            "role": "assistant", "content": content
        }}],
        "usage": {"prompt_tokens": 96, "completion_tokens": 7, "total_tokens": 103,
                  "completion_tokens_details": {"reasoning_tokens": 0}}
    })
}

fn assert_success(output: Output) {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn default_worker_uses_unchanged_llama_wire_contract() {
    let fixture = Fixture::new(8192);
    let wire = Wire::new(|path| match path {
        "/health" => json!({"status": "ok"}).into(),
        CHAT => json!({
            "choices": [{"message": {"content": r#"{"category":"project"}"#}}]
        }).into(),
        other => panic!("unexpected default request: {other}"),
    });
    assert_success(fixture.worker(&wire).output().unwrap());
    let paths = wire.paths();
    assert_eq!(paths, ["/health", "/health", CHAT]);
    let posts = wire.posts();
    assert!(posts[0].get("reasoning_effort").is_none());
    assert_eq!(posts[0]["chat_template_kwargs"]["enable_thinking"], false);
    assert_eq!(fixture.summary().backend_id.as_deref(), Some("llama_http:strata-wire-model"));
}

#[test]
fn no_llm_flag_and_environment_preempt_the_strata_profile() {
    let wire = Wire::new(|path| panic!("no-LLM contacted {path}"));
    for via_env in [false, true] {
        let fixture = Fixture::new(8192);
        let mut worker = fixture.strata_worker(&wire);
        if via_env {
            worker.env("COGOS_NO_LLM", "1");
        } else {
            worker.arg("--no-llm");
        }
        let output = worker.output().unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("no_llm_mode_active"));
        fixture.assert_budget(0, 0);
        fixture.assert_no_effect();
    }
    assert!(wire.paths().is_empty());
}

#[test]
fn strata_rejects_noncanonical_or_ambiguous_urls() {
    for endpoint in [
        "http://127.0.0.1/v1/chat/completions",
        "http://localhost:8080/v1/chat/completions",
        "http://127.0.0.1:0/v1/chat/completions",
        "http://127.0.0.1:8080@192.0.2.1:80/v1/chat/completions",
        "http://@127.0.0.1:8080/v1/chat/completions",
        "http://127.000.000.001:8080/v1/chat/completions",
        "http://127.0.0.1:8080/./v1/chat/completions",
        "http://127.0.0.1:8080/v1/chat/completions?",
        "http://127.0.0.1:8080/v1/chat/completions#",
        "http://127.0.0.1:8080/v1/chat/completions/",
        "https://127.0.0.1:8080/v1/chat/completions",
    ] {
        assert!(LocalHttpLlamaBackend::new_strata_loopback(
            endpoint.into(), MODEL.into(), Duration::from_secs(1),
        ).is_err(), "{endpoint}");
    }
    for endpoint in [
        "http://127.0.0.1:80/v1/chat/completions",
        "http://[::1]:8080/v1/chat/completions",
    ] {
        assert!(LocalHttpLlamaBackend::new_strata_loopback(
            endpoint.into(), MODEL.into(), Duration::from_secs(1),
        ).is_ok(), "{endpoint}");
    }
}

#[test]
fn strata_requires_exact_loaded_model_context_and_idle_slot() {
    for (path, pointer, value) in [
        ("/health", "/loaded", json!(false)),
        ("/v1/models", "/data/0/id", json!("wrong-loaded-model")),
        ("/v1/models", "/data/0/context_length", json!(4096)),
        ("/slots", "/0/is_processing", json!(true)),
        ("/slots", "", json!([{"id": 0}, {"id": 1}])),
    ] {
        let wire = Wire::new(move |target| {
            let mut result = metadata(target);
            if target == path {
                *result.pointer_mut(pointer).unwrap() = value.clone();
            }
            result.into()
        });
        let fixture = Fixture::new(8192);
        assert!(!fixture.strata_worker(&wire).output().unwrap().status.success(), "{pointer}");
        assert!(wire.posts().is_empty());
        assert_eq!(fixture.summary().attempt_count, 0);
        fixture.assert_budget(0, 0);
        fixture.assert_no_effect();
    }
}

#[test]
fn strata_does_not_claim_another_queue_winner() {
    let fixture = Fixture::new(8192);
    let mut controller = open_controller(fixture.root.path());
    let winner = controller.submit_note_goal(
        "earlier", "owner", "notes.local", &fixture.root.path().join("note.txt"), now_ms() - 120_000,
    ).unwrap();
    drop(controller);
    let wire = Wire::new(|path| metadata(path).into());
    assert_success(fixture.strata_worker(&wire).output().unwrap());
    assert_eq!(open_controller(fixture.root.path()).query_goal(&winner.goal_id).unwrap().attempt_count, 0);
    assert_eq!(fixture.summary().attempt_count, 0);
    assert!(wire.posts().is_empty());
    fixture.assert_no_effect();
}

#[test]
fn strata_repairs_one_closed_schema_failure_with_precharged_usage() {
    let fixture = Fixture::new(16_384);
    let root = fixture.root.path().to_path_buf();
    let goal_id = fixture.goal.goal_id.clone();
    let mut posts = 0;
    let wire = Wire::new(move |path| {
        if path != CHAT {
            return metadata(path).into();
        }
        posts += 1;
        let db = Connection::open_with_flags(root.join("controller.db"), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let tokens: u32 = db.query_row(
            "SELECT prompt_tokens_used + completion_tokens_used FROM goal_budgets WHERE goal_id = ?1",
            [&goal_id], |row| row.get(0),
        ).unwrap();
        assert_eq!(tokens, 8192 * posts);
        completion(if posts == 1 { r#"{"category":"project","extra":true}"# } else { r#"{"category":"project"}"# }).into()
    });
    // An unreachable proxy and an empty NO_PROXY must not intercept loopback traffic.
    assert_success(fixture.strata_worker(&wire)
        .env("HTTP_PROXY", "http://127.0.0.1:1").env("NO_PROXY", "")
        .output().unwrap());
    let posts = wire.posts();
    assert_eq!(posts.len(), 2);
    for payload in &posts {
        assert_eq!(payload["reasoning_effort"], "none");
        assert_eq!(payload["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(payload["max_tokens"], 128);
        assert_eq!(payload["stream"], false);
        assert_eq!(payload["n"], 1);
        assert_eq!(payload["response_format"]["json_schema"]["schema"]["additionalProperties"], false);
        for field in ["tools", "tool_choice", "strata_mcp"] {
            assert!(payload.get(field).is_none());
        }
    }
    assert!(posts[1]["messages"][0]["content"].as_str().unwrap().contains("Previous output failed"));
    let summary = fixture.summary();
    assert_eq!(summary.task_status, TaskStatus::Completed);
    assert_eq!(summary.backend_id.as_deref(), Some("strata_http:strata-wire-model"));
    let artifact = std::fs::read(summary.result_artifact_ref.unwrap()).unwrap();
    assert_eq!(summary.result_digest_sha256.unwrap(), sha256_hex(&artifact));
    assert_eq!(serde_json::from_slice::<Value>(&artifact).unwrap()["category"], "project");
    fixture.assert_budget(2, 20_000);
}

#[test]
fn strata_budget_denial_prevents_an_unfunded_post_or_repair() {
    for (budget, expected_posts) in [(8191, 0), (8192, 1), (16_384, 2)] {
        let fixture = Fixture::new(budget);
        let wire = Wire::new(|path| {
            if path == CHAT {
                completion(r#"{"category":"invented"}"#).into()
            } else {
                metadata(path).into()
            }
        });
        assert!(!fixture.strata_worker(&wire).output().unwrap().status.success());
        assert_eq!(wire.posts().len(), expected_posts as usize);
        fixture.assert_budget(expected_posts, u64::from(expected_posts) * 10_000);
        fixture.assert_no_effect();
    }
}

#[test]
fn strata_bad_envelopes_are_terminal_and_keep_the_charge() {
    let valid = || completion(r#"{"category":"project"}"#);
    let changed = |pointer: &str, value: Value| {
        let mut body = valid();
        *body.pointer_mut(pointer).unwrap() = value;
        body.into()
    };
    let mut tool_calls = valid();
    tool_calls["choices"][0]["message"]["tool_calls"] = json!([{"function":{"name":"shell"}}]);
    let mut rejected_tools = valid();
    rejected_tools["strata_rejected_tool_calls"] = json!([{"name":"shell","reason":"undeclared"}]);
    for bad in [
        changed("/choices/0/finish_reason", json!("length")),
        changed("/choices/0/message/content", json!("")),
        changed("/model", json!("different")),
        changed("/usage", Value::Null),
        changed("/usage/prompt_tokens", json!(8065)),
        changed("/usage/completion_tokens", json!(129)),
        changed("/usage/total_tokens", json!(102)),
        changed("/usage/completion_tokens_details/reasoning_tokens", json!(6)),
        tool_calls.into(),
        rejected_tools.into(),
        Reply { status: 200, location: "", body: " ".repeat(65_537) },
        Reply { status: 200, location: "", body: "{".into() },
        Reply { status: 307, location: "Location: /unexpected\r\n", body: String::new() },
        Reply { status: 502, location: "", body: json!({"error":{"code":"structured_output_failed"}}).to_string() },
    ] {
        let fixture = Fixture::new(16_384);
        let mut response = Some(bad);
        let wire = Wire::new(move |path| {
            if path == CHAT { response.take().unwrap() } else { metadata(path).into() }
        });
        assert!(!fixture.strata_worker(&wire).output().unwrap().status.success());
        assert_eq!(wire.posts().len(), 1);
        assert_eq!(fixture.summary().task_status, TaskStatus::Failed);
        fixture.assert_budget(1, 10_000);
        fixture.assert_no_effect();
    }
}

#[test]
fn strata_timeout_and_midflight_cancellation_cannot_publish() {
    for cancel in [false, true] {
        let fixture = Fixture::new(8192);
        let root = fixture.root.path().to_path_buf();
        let task_id = fixture.goal.task_id.clone();
        let wire = Wire::new(move |path| {
            if path != CHAT {
                return metadata(path).into();
            }
            if cancel {
                open_controller(&root).cancel_task(&task_id, "fixture cancellation", now_ms()).unwrap();
            } else {
                thread::sleep(Duration::from_millis(1250));
            }
            completion(r#"{"category":"project"}"#).into()
        });
        let mut worker = fixture.strata_worker(&wire);
        if !cancel {
            worker.args(["--inference-timeout-seconds", "1"]);
        }
        assert!(!worker.output().unwrap().status.success());
        assert_eq!(wire.posts().len(), 1);
        assert_eq!(fixture.summary().task_status, if cancel { TaskStatus::Cancelled } else { TaskStatus::Failed });
        fixture.assert_budget(1, if cancel { 10_000 } else { 1000 });
        fixture.assert_no_effect();
    }
}
