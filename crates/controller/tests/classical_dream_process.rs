use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use cognitive_contracts::sha256_hex;
use cognitive_memory::evolution::ExperienceEpisodeInput;
use cognitive_memory::DurableStore;

fn run_once(root: &Path, eval: &Path) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_cognitive-controller"))
        .args(["--classical-dream-once", "--classical-dream-eval"])
        .arg(eval)
        .arg("--database")
        .arg(root.join("controller.db"))
        .arg("--sandbox-root")
        .arg(root.join("artifacts"))
        .env_clear()
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn seed(store: &mut DurableStore, scope: &str, now: i64) {
    for (index, (label, note)) in [
        ("project", "rust sqlite code project release"),
        ("project", "rust sqlite code project build"),
        ("project", "rust sqlite code project patch"),
        ("reminder", "buy milk grocery reminder morning"),
        ("reminder", "buy milk grocery reminder evening"),
        ("reminder", "buy milk grocery reminder tomorrow"),
        ("other", "quiet sparrows sunset garden rain"),
        ("other", "quiet sparrows sunset garden clouds"),
        ("other", "quiet sparrows sunset garden frost"),
    ]
    .into_iter()
    .enumerate()
    {
        let summary = format!("[{label}] {note}");
        store
            .record_experience_episode(
                &ExperienceEpisodeInput {
                    source_event_key: format!("{scope}-episode-{index}"),
                    goal_id: None,
                    task_id: None,
                    scope: scope.into(),
                    outcome_class: "verified_success".into(),
                    evidence_sha256: sha256_hex(summary.as_bytes()),
                    summary,
                },
                now + index as i64,
            )
            .unwrap();
    }
}

#[test]
fn controller_consumes_only_its_configured_scope_and_persists_the_proposal() {
    let root = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    let db = root.path().join("controller.db");
    let eval = root.path().join("eval.json");
    fs::write(
        &eval,
        r#"{"scope":"notes.local","examples":[["rust sqlite code project check","project"],["buy milk grocery reminder today","reminder"],["quiet sparrows sunset garden snow","other"]]}"#,
    )
    .unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let mut store = DurableStore::open(&db).unwrap();
    let scope = "notes.local";
    let other_scope = "notes.other";
    seed(&mut store, scope, now - 100);
    seed(&mut store, other_scope, now - 100);
    store.set_evolution_pause(false, None, now).unwrap();
    let pending = store.tick_scheduled_dreams_multi(12, now).unwrap();
    let queued = |scope| {
        pending
            .iter()
            .find(|run| run.kind == "classical_ml_learning" && run.scope == scope)
            .unwrap()
            .run_id
            .clone()
    };
    let expected_run = queued(scope);
    let other_run = queued(other_scope);
    let find = |store: &DurableStore, scope, id: &str| {
        store
            .list_dream_runs(Some(scope))
            .unwrap()
            .into_iter()
            .find(|run| run.run_id == id)
            .unwrap()
    };

    store.set_global_pause(true, Some("synthetic owner pause"), now).unwrap();
    assert!(run_once(root.path(), &eval)["run"].is_null());
    assert_eq!(find(&store, scope, &expected_run).status, "queued");
    store.set_global_pause(false, None, now + 1).unwrap();
    drop(store);

    let receipt = run_once(root.path(), &eval);
    assert_eq!(receipt["run"]["run_id"], expected_run);
    assert_eq!(receipt["run"]["status"], "completed");
    assert_eq!(receipt["run"]["tokens_used"], 0);
    assert!(run_once(root.path(), &eval)["run"].is_null());

    let reopened = DurableStore::open(&db).unwrap();
    let completed = find(&reopened, scope, &expected_run);
    assert_eq!(completed.status, "completed");
    assert_eq!(completed.tokens_used, 0);
    assert!(completed.summary.contains("eval_suite="));
    assert_eq!(find(&reopened, other_scope, &other_run).status, "queued");
    let candidates = reopened.list_evolution_candidates(Some(scope)).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].status, "proposed");
    assert_eq!(receipt["run"]["candidate_id"], candidates[0].candidate_id);
}

#[test]
fn controller_schedules_a_new_run_and_rejects_training_overlap() {
    let root = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    let db = root.path().join("controller.db");
    let eval = root.path().join("eval.json");
    fs::write(
        &eval,
        r#"{"scope":"notes.local","examples":[
            ["Rust SQLite code project release!","project"],
            ["rust sqlite code project build","project"],
            ["rust sqlite code project patch","project"],
            ["buy milk grocery reminder morning","reminder"],
            ["buy milk grocery reminder evening","reminder"],
            ["buy milk grocery reminder tomorrow","reminder"],
            ["quiet sparrows sunset garden rain","other"],
            ["quiet sparrows sunset garden clouds","other"],
            ["quiet sparrows sunset garden frost","other"]
        ]}"#,
    ).unwrap();
    let mut store = DurableStore::open(&db).unwrap();
    seed(&mut store, "notes.local", 100);
    store.set_evolution_pause(false, None, 200).unwrap();
    drop(store);

    let receipt = run_once(root.path(), &eval);
    assert_eq!(receipt["run"]["status"], "failed");
    assert!(receipt["run"]["candidate_id"].is_null());
    let store = DurableStore::open(&db).unwrap();
    let runs = store.list_dream_runs(Some("notes.local")).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(receipt["run"]["run_id"], runs[0].run_id);
    assert_eq!(runs[0].summary, "classical_ml_rejected:insufficient_verified_episodes");
    assert!(store.list_evolution_candidates(None).unwrap().is_empty());
}
