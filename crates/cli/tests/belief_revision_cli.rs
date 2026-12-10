use std::{fs, process::Command};

use cognitive_memory::{DurableStore, MemoryEntryInput};
use serde_json::{json, Value};

#[test]
fn corrected_fact_withdraws_transitive_conclusions_from_universal_search() {
    let root = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    let db = root.path().join("controller.db");
    let fact_path = root.path().join("fact.json");
    let run = |args: &[&str]| -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_cogctl"))
            .arg("--database")
            .arg(&db)
            .arg("--sandbox-root")
            .arg(root.path().join("artifacts"))
            .args(args)
            .env_clear()
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let write_fact = |value| {
        fs::write(&fact_path, json!({
            "subject": "Synthetic project",
            "relation": "owner",
            "statement": value,
            "source_ref": "synthetic:owner",
            "scope": "project.test",
        }).to_string()).unwrap();
    };
    write_fact("Alex");
    let original = run(&["memory", "record", fact_path.to_str().unwrap()]);
    let original_id = original["record_id"].as_str().unwrap();
    let mut store = DurableStore::open(&db).unwrap();
    for id in ["summary", "derived", "unrelated"] {
        store.insert_memory(&MemoryEntryInput {
            record_id: id.into(),
            memory_class: "semantic".into(),
            scope: "project.test".into(),
            sensitivity: "personal".into(),
            source_kind: "model_inferred".into(),
            source_ref: "synthetic:derivation".into(),
            statement: format!("workstream {id}"),
            confidence_bp: 5000,
            valid_from_ms: 1,
            expires_at_ms: None,
        }, 1).unwrap();
    }
    store.link_derivation(original_id, "memory_record", "summary", 2).unwrap();
    store.link_derivation("summary", "memory_record", "derived", 3).unwrap();
    drop(store);

    let search = || run(&["search", "--scopes", "project.test", "--query", "workstream"]);
    assert_eq!(search().as_array().unwrap().len(), 3);
    write_fact("Sam");
    let correction = run(&["memory", "record", fact_path.to_str().unwrap(), "--replaces", original_id]);
    let current = run(&["memory", "lookup", "project.test", "Synthetic project", "owner"]);
    assert_eq!(current["answer"], "Sam");
    assert_eq!(current["claims"]["Sam"][0]["record_id"], correction["record_id"]);
    let remaining = search();
    assert_eq!(remaining.as_array().unwrap().len(), 1);
    assert_eq!(remaining[0]["entity_id"], "unrelated");
}
