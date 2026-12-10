//! DOT-QA-010: persistent conversation branching (`UI-02`).
//! Branching copies history through the selected message, records its origin, never
//! modifies the parent, never replays consequential actions, and survives restart.

use cognitive_dashboard::render_workspace_html;
use cognitive_memory::workspace_ui::{ConversationMessageView, ConversationThreadView};
use cognitive_memory::DurableStore;

#[test]
fn branch_copies_history_through_message_records_origin_and_leaves_parent_untouched() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("branch-010.db");
    let mut store = DurableStore::open(&db_path).unwrap();
    store
        .create_thread("thr-parent", "personal", "Parent thread", "bonsai-2.5-27b", 1_000)
        .unwrap();
    let m1 = store
        .append_thread_message("thr-parent", "owner", "first message", None, 1_001)
        .unwrap();
    let m2 = store
        .append_thread_message("thr-parent", "assistant", "second message", None, 1_002)
        .unwrap();
    let m3 = store
        .append_thread_message("thr-parent", "owner", "third message", None, 1_003)
        .unwrap();

    let (branch, origin) = store
        .branch_thread("thr-parent", &m2.message_id, "thr-branch", None, 1_010)
        .unwrap();
    assert_eq!(branch.thread_id, "thr-branch");
    assert_eq!(branch.scope, "personal");
    assert_eq!(branch.title, "Branch of Parent thread");
    assert_eq!(origin.branch_thread_id, "thr-branch");
    assert_eq!(origin.parent_thread_id, "thr-parent");
    assert_eq!(origin.branched_from_message_id, m2.message_id);

    // Branch contains history through the selected message only, with new stable ids.
    let branch_msgs = store.get_thread_messages("thr-branch").unwrap();
    assert_eq!(branch_msgs.len(), 2);
    assert_eq!(branch_msgs[0].content, "first message");
    assert_eq!(branch_msgs[1].content, "second message");
    assert_ne!(branch_msgs[0].message_id, m1.message_id);
    assert_ne!(branch_msgs[1].message_id, m2.message_id);

    // Parent history is complete and byte-identical to before the branch.
    let parent_msgs = store.get_thread_messages("thr-parent").unwrap();
    assert_eq!(parent_msgs.len(), 3);
    assert_eq!(parent_msgs[0].message_id, m1.message_id);
    assert_eq!(parent_msgs[1].message_id, m2.message_id);
    assert_eq!(parent_msgs[2].message_id, m3.message_id);

    // Edits to the branch leave the original unchanged.
    store
        .append_thread_message("thr-branch", "owner", "branch-only message", None, 1_011)
        .unwrap();
    assert_eq!(store.get_thread_messages("thr-parent").unwrap().len(), 3);
    assert_eq!(store.get_thread_messages("thr-branch").unwrap().len(), 3);

    // Origin lookup: branch has one, parent has none.
    assert_eq!(
        store
            .get_thread_branch("thr-branch")
            .unwrap()
            .expect("branch origin recorded")
            .parent_thread_id,
        "thr-parent"
    );
    assert!(store.get_thread_branch("thr-parent").unwrap().is_none());

    // Branching from an unknown message, or from another thread's message, fails.
    assert!(store
        .branch_thread("thr-parent", "no-such-message", "thr-bad", None, 1_020)
        .is_err());
    assert!(store
        .branch_thread("thr-branch", &m3.message_id, "thr-bad-2", None, 1_020)
        .is_err());

    // Restart: link and both histories survive reopening the store.
    drop(store);
    let store = DurableStore::open(&db_path).unwrap();
    let origin = store
        .get_thread_branch("thr-branch")
        .unwrap()
        .expect("branch origin survives restart");
    assert_eq!(origin.parent_thread_id, "thr-parent");
    assert_eq!(origin.branched_from_message_id, m2.message_id);
    assert_eq!(store.get_thread_messages("thr-branch").unwrap().len(), 3);
    assert_eq!(store.get_thread_messages("thr-parent").unwrap().len(), 3);
}

#[test]
fn workspace_dashboard_exposes_a_branch_action_per_message() {
    let thread = ConversationThreadView {
        thread_id: "thr-parent".into(),
        scope: "personal".into(),
        title: "Parent thread".into(),
        model_id: "bonsai-2.5-27b".into(),
        archived: false,
        updated_at_ms: 1_000,
    };
    let messages = vec![ConversationMessageView {
        message_id: "msg-1".into(),
        thread_id: "thr-parent".into(),
        role: "owner".into(),
        content: "hello".into(),
        model_id: None,
        created_at_ms: 1_001,
    }];
    let html = render_workspace_html(&[thread], Some("thr-parent"), &messages, &[], None, None);
    assert!(html.contains("/dashboard/threads/branch"), "missing branch form action");
    assert!(html.contains("Branch"), "missing Branch action label");
    assert!(html.contains("name=\"message_id\""), "branch form must carry the message id");
    assert!(!html.to_ascii_lowercase().contains("<script"), "strict CSP: no scripts");
}

#[test]
fn same_millisecond_messages_and_branches_keep_append_order_after_reopen() {
    let tmp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = tmp.path().join("same-time.db");
    let mut store = DurableStore::open(&path).unwrap();
    store.create_thread("same-time", "personal", "Same time", "local", 100).unwrap();
    let mut expected = Vec::new();
    let mut ids = Vec::new();
    for i in 0..16 {
        let role = if i % 2 == 0 { "owner" } else { "assistant" };
        let body = format!("Message {i}");
        ids.push(store.append_thread_message("same-time", role, &body, None, 101).unwrap().message_id);
        expected.push(body);
    }
    store.branch_thread("same-time", &ids[5], "branch", None, 102).unwrap();
    drop(store);
    let reopened = DurableStore::open(&path).unwrap();
    let contents = |thread| reopened.get_thread_messages(thread).unwrap().into_iter()
        .map(|message| message.content).collect::<Vec<_>>();
    assert_eq!(contents("same-time"), expected);
    assert_eq!(contents("branch"), expected[..6]);
}
