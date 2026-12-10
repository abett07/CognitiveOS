//! Lightweight, accessible local HTML dashboard (`GET /dashboard`, `POST /dashboard/*`)
//! (§16, §10.1, §16.1–16.4).
//! Zero Node.js or external CDN dependencies; works offline and with inference disabled.
//! Escapes all user/model/external text strictly to prevent XSS.

pub mod assistant;
pub mod views;
pub use views::{
    render_connectors_html, render_evolution_html, render_intelligence_html, render_models_html,
    render_observatory_html, render_projects_html, render_search_html, render_workflows_html,
    render_workspace_html, EvalRecordSummary, ModelLabEntry, SoakSampleSummary,
};

use cognitive_career::mock_ats::State as MockState;
use cognitive_career::{ApplicationSnapshotSummary, MockApplicationView};
use cognitive_contracts::ops::{
    InboxItem, NeedsReviewView, ReviewCategory, SystemHealthSnapshot, TodayEntry, TodayView,
};

pub fn html_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

pub struct DashboardModel<'a> {
    pub health: &'a SystemHealthSnapshot,
    pub today: &'a TodayView,
    pub inbox: &'a [InboxItem],
    pub review: &'a NeedsReviewView,
    pub career_snapshots: &'a [ApplicationSnapshotSummary],
    pub mock_applications: &'a [MockApplicationView],
    pub status_announcement: Option<&'a str>,
    pub focus_row_id: Option<&'a str>,
    pub timezone: &'a str,
}

fn render_today_action(item: &TodayEntry, timezone: &str) -> String {
    match (item.next_action.as_str(), item.commitment_version) {
        ("complete_commitment", Some(version)) => format!(
            r#"<form method="post" action="/dashboard/commitments/complete">
            <input type="hidden" name="commitment_id" value="{id}">
            <input type="hidden" name="expected_version" value="{version}">
            <input type="hidden" name="tz" value="{timezone}">
            <button type="submit" aria-label="Complete: {title}">Complete</button></form>"#,
            id=html_escape(&item.item_id), timezone=html_escape(timezone), title=html_escape(&item.title)),
        ("open_needs_review", _) => "<a href=\"#heading-review\">Open Needs Review</a>".into(),
        ("acknowledge_or_snooze", _) => "Reminder controls are not available here.".into(),
        _ => "No action available.".into(),
    }
}

fn render_inbox_commitment(item: &InboxItem, timezone: &str) -> String {
    if item.linked_commitment_status.as_deref() == Some("completed") {
        return "Commitment completed".into();
    }
    if item.linked_commitment_id.is_some() {
        return "Commitment confirmed".into();
    }
    if item.status != "open" || item.scope != "inbox.personal" {
        return "—".into();
    }
    format!(r#"<details><summary>Plan a commitment</summary>
    <form method="post" action="/dashboard/inbox/confirm" aria-label="Confirm commitment from Inbox">
    <input type="hidden" name="inbox_id" value="{id}">
    <input type="hidden" name="tz" value="{timezone}">
    <label>Commitment title <input name="title" maxlength="120" value="{title}" required></label>
    <label>Local due date <input type="date" name="due_local_date" required></label>
    <p class="muted">All-day commitment · {timezone}. Choose a date to confirm.</p>
    <button type="submit">Confirm commitment</button></form></details>"#,
        id=html_escape(&item.inbox_id), title=html_escape(&item.proposed_title), timezone=html_escape(timezone))
}

pub fn render_dashboard_html(model: &DashboardModel<'_>) -> String {
    let mut html = String::with_capacity(12_288);
    html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n");
    html.push_str("<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str("<title>CognitiveOS v3 — Local Operator Dashboard</title>\n");
    html.push_str("<style>\n");
    html.push_str(views::BASE_DASHBOARD_CSS);
    html.push_str("</style>\n</head>\n<body>\n");
    html.push_str("<a class=\"skip-link\" href=\"#main-content\">Skip to main content</a>\n");

    // Live accessible status region (§16.3: announce changed status in text)
    html.push_str("<header role=\"banner\">\n");
    html.push_str("<h1>CognitiveOS v3 — Sovereign Local Controller</h1>\n");
    html.push_str(&views::render_nav("/dashboard"));
    let pause_banner = if model.health.global_pause_active {
        format!(
            "<span class=\"badge-warn\">GLOBAL PAUSE ACTIVE ({})</span>",
            html_escape(
                model
                    .health
                    .global_pause_reason
                    .as_deref()
                    .unwrap_or("paused")
            )
        )
    } else {
        "<span class=\"badge-ok\">ACTIVE (System 0 Policy Enforced)</span>".to_string()
    };
    html.push_str(&format!(
        "<p role=\"status\" aria-live=\"polite\" id=\"operator-status-banner\">Status: {} {}",
        pause_banner,
        model
            .status_announcement
            .map(|msg| format!("— {}", html_escape(msg)))
            .unwrap_or_default()
    ));
    html.push_str("</p>\n</header>\n<main id=\"main-content\">\n");

    // 1. Today View & Daily Briefing (§16.2)
    html.push_str("<section aria-labelledby=\"heading-today\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-today\">Today ({})</h2>\n<p id=\"daily-briefing\">{}</p>\n",
        html_escape(&model.today.owner_local_date),
        html_escape(&model.today.daily_briefing_text)
    ));
    html.push_str("<div class=\"table-scroll\" role=\"region\" aria-label=\"Scheduled items due today, scrollable table\" tabindex=\"0\"><table aria-label=\"Scheduled items due today\"><thead><tr><th>Due</th><th>Type</th><th>Title</th><th>Why Shown</th><th>Next Action</th></tr></thead><tbody>\n");
    if model.today.scheduled_items.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No scheduled items due.</td></tr>\n");
    } else {
        for item in &model.today.scheduled_items {
            html.push_str(&format!(
                "<tr id=\"today-row-{id}\"><td>{due}</td><td>{kind}</td><td>{title}</td><td>{why}</td><td>{act}</td></tr>\n",
                id = html_escape(&item.item_id),
                due = html_escape(item.due_display.as_deref().unwrap_or("-")),
                kind = html_escape(&item.item_kind),
                title = html_escape(&item.title),
                why = html_escape(&item.reason_shown),
                act = render_today_action(item, model.timezone),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n");

    if !model.today.undated_items.is_empty() {
        html.push_str("<h3>Items Without Deadline</h3>\n<div class=\"table-scroll\" role=\"region\" aria-label=\"Items without deadline, scrollable table\" tabindex=\"0\"><table aria-label=\"Items without deadline\"><thead><tr><th>ID</th><th>Type</th><th>Title</th><th>Reason</th><th>Next Action</th></tr></thead><tbody>\n");
        for item in &model.today.undated_items {
            html.push_str(&format!(
                "<tr id=\"undated-row-{id}\"><td>{id}</td><td>{kind}</td><td>{title}</td><td>{why}</td><td>{act}</td></tr>\n",
                id = html_escape(&item.item_id),
                kind = html_escape(&item.item_kind),
                title = html_escape(&item.title),
                why = html_escape(&item.reason_shown),
                act = render_today_action(item, model.timezone),
            ));
        }
        html.push_str("</tbody></table></div>\n");
    }
    html.push_str("</section>\n");

    // 2. Needs Review Queue (§16.3) with interactive forms
    html.push_str("<section aria-labelledby=\"heading-review\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-review\">Needs Review ({})</h2>\n",
        model.review.items.len()
    ));
    html.push_str("<div class=\"table-scroll\" role=\"region\" aria-label=\"Items needing owner review, scrollable table\" tabindex=\"0\"><table aria-label=\"Items needing owner review\"><thead><tr><th>Item</th><th>Category</th><th>Goal / Source</th><th>Details</th><th>Destination</th><th>Actions</th></tr></thead><tbody>\n");
    if model.review.items.is_empty() {
        html.push_str("<tr><td colspan=\"6\">No items awaiting owner review.</td></tr>\n");
    } else {
        for item in &model.review.items {
            let cat = match item.category {
                ReviewCategory::MockAts => "mock_ats",
                ReviewCategory::PendingApproval => "pending_approval",
                ReviewCategory::UncertainOutcome => "uncertain_outcome",
                ReviewCategory::DisputedMemoryFact => "disputed_memory_fact",
                ReviewCategory::BlockedWorkerCapability => "blocked_worker_capability",
            };
            let mock_preview_sha = model
                .mock_applications
                .iter()
                .find(|m| m.draft.id == item.review_id)
                .map(|m| m.draft.preview_sha256.as_str())
                .unwrap_or("");

            let mut buttons = String::new();
            for choice in &item.valid_choices {
                if choice == "approve_mock_preview" || choice == "reconcile_mock_receipt" {
                    let act_val = if choice == "approve_mock_preview" {
                        "approve"
                    } else {
                        "reconcile"
                    };
                    buttons.push_str(&format!(
                        "<form class=\"inline\" method=\"post\" action=\"/dashboard/career/mock/decide\">\
                         <input type=\"hidden\" name=\"draft_id\" value=\"{id}\">\
                         <input type=\"hidden\" name=\"expected_version\" value=\"{ver}\">\
                         <input type=\"hidden\" name=\"action\" value=\"{act}\">\
                         <input type=\"hidden\" name=\"preview_sha256\" value=\"{sha}\">\
                         <button type=\"submit\" aria-label=\"{ch} for review item {id}\">{ch}</button>\
                         </form>",
                        id = html_escape(&item.review_id),
                        ver = item.version,
                        act = act_val,
                        sha = html_escape(mock_preview_sha),
                        ch = html_escape(choice),
                    ));
                } else {
                    let digest_input = item
                        .action_digest_sha256
                        .as_deref()
                        .map(|d| {
                            format!(
                                "<input type=\"hidden\" name=\"current_action_digest\" value=\"{}\">",
                                html_escape(d)
                            )
                        })
                        .unwrap_or_default();
                    buttons.push_str(&format!(
                        "<form class=\"inline\" method=\"post\" action=\"/dashboard/review/decide\">\
                         <input type=\"hidden\" name=\"review_id\" value=\"{id}\">\
                         <input type=\"hidden\" name=\"category\" value=\"{cat}\">\
                         <input type=\"hidden\" name=\"expected_version\" value=\"{ver}\">\
                         <input type=\"hidden\" name=\"choice\" value=\"{ch}\">\
                         {digest_input}\
                         <button type=\"submit\" data-review-id=\"{id}\" data-version=\"{ver}\" data-choice=\"{ch}\" aria-label=\"{ch} for review item {id}\">{ch}</button>\
                         </form>",
                        id = html_escape(&item.review_id),
                        cat = html_escape(cat),
                        ver = item.version,
                        ch = html_escape(choice),
                    ));
                }
            }
            html.push_str(&format!(
                "<tr id=\"review-row-{id}\" tabindex=\"-1\"><td>{id} (v{ver})</td><td>{cat}</td><td>{src}</td><td>{sum}</td><td>{dst}</td><td>{btns}</td></tr>\n",
                id = html_escape(&item.review_id),
                ver = item.version,
                cat = html_escape(cat),
                src = html_escape(&format!(
                    "{} / {}",
                    item.triggering_goal_id.as_deref().unwrap_or("-"),
                    item.source_ref
                )),
                sum = html_escape(&item.summary),
                dst = html_escape(item.destination.as_deref().unwrap_or("-")),
                btns = buttons,
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    // 3. Career Applications, Mock ATS Drafts & Interview Follow-up (§12, §16.4)
    html.push_str("<section aria-labelledby=\"heading-career\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-career\">Career Snapshots ({}) &amp; Mock Drafts ({})</h2>\n",
        model.career_snapshots.len(),
        model.mock_applications.len()
    ));
    html.push_str("<div class=\"table-scroll\" role=\"region\" aria-label=\"Prepared career snapshots, scrollable table\" tabindex=\"0\"><table aria-label=\"Prepared career snapshots\"><thead><tr><th>Snapshot</th><th>Role / Company</th><th>Platform</th><th>Résumé SHA-256</th><th>Schedule Follow-up (§16.4)</th></tr></thead><tbody>\n");
    if model.career_snapshots.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No saved career application snapshots.</td></tr>\n");
    } else {
        for snap in model.career_snapshots {
            html.push_str(&format!(
                "<tr id=\"snap-row-{sid}\"><td>{sid}</td><td>{title} — {comp}</td><td>{plat} ({jid})</td><td><code>{rsha}</code></td>\
                 <td><form class=\"inline\" method=\"post\" action=\"/dashboard/career/followup\">\
                 <input type=\"hidden\" name=\"snapshot_id\" value=\"{sid}\">\
                 <input type=\"text\" name=\"due_local_date\" placeholder=\"YYYY-MM-DD\" aria-label=\"Follow-up date for {sid}\" required>\
                 <button type=\"submit\" aria-label=\"Schedule interview follow-up for {sid}\">Record Date</button>\
                 </form></td></tr>\n",
                sid = html_escape(&snap.snapshot_id),
                title = html_escape(&snap.title),
                comp = html_escape(&snap.company),
                plat = html_escape(&snap.ats_platform),
                jid = html_escape(&snap.ats_job_id),
                rsha = html_escape(&snap.resume_sha256[..16.min(snap.resume_sha256.len())]),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n");

    if !model.mock_applications.is_empty() {
        html.push_str("<h3>Mock ATS Application Drafts</h3>\n<div class=\"table-scroll\" role=\"region\" aria-label=\"Mock ATS drafts, scrollable table\" tabindex=\"0\"><table aria-label=\"Mock ATS drafts\"><thead><tr><th>Draft</th><th>State</th><th>Preview SHA-256</th><th>Receipt</th><th>Actions</th></tr></thead><tbody>\n");
        for m in model.mock_applications {
            let d = &m.draft;
            let state_str = match d.state {
                MockState::NeedsAnswers => "needs_answers",
                MockState::ReadyForApproval => "ready_for_approval",
                MockState::Approved => "approved",
                MockState::UnknownOutcome => "unknown_outcome",
                MockState::SubmittedConfirmed => "submitted_confirmed",
            };
            let receipt_note = m
                .receipt
                .as_ref()
                .map(|r| r.reference.as_str())
                .unwrap_or("-");
            let mut act = String::new();
            match d.state {
                MockState::ReadyForApproval => {
                    act.push_str(&format!(
                        "<form class=\"inline\" method=\"post\" action=\"/dashboard/career/mock/decide\">\
                         <input type=\"hidden\" name=\"draft_id\" value=\"{id}\">\
                         <input type=\"hidden\" name=\"expected_version\" value=\"{ver}\">\
                         <input type=\"hidden\" name=\"action\" value=\"approve\">\
                         <input type=\"hidden\" name=\"preview_sha256\" value=\"{sha}\">\
                         <button type=\"submit\" aria-label=\"Approve mock draft {id}\">Approve Preview</button></form>",
                        id = html_escape(&d.id),
                        ver = d.version,
                        sha = html_escape(&d.preview_sha256),
                    ));
                }
                MockState::Approved => {
                    act.push_str(&format!(
                        "<form class=\"inline\" method=\"post\" action=\"/dashboard/career/mock/decide\">\
                         <input type=\"hidden\" name=\"draft_id\" value=\"{id}\">\
                         <input type=\"hidden\" name=\"expected_version\" value=\"{ver}\">\
                         <input type=\"hidden\" name=\"action\" value=\"submit\">\
                         <button type=\"submit\" aria-label=\"Submit approved mock draft {id}\">Submit Mock</button></form>",
                        id = html_escape(&d.id),
                        ver = d.version,
                    ));
                }
                MockState::UnknownOutcome => {
                    act.push_str(&format!(
                        "<form class=\"inline\" method=\"post\" action=\"/dashboard/career/mock/decide\">\
                         <input type=\"hidden\" name=\"draft_id\" value=\"{id}\">\
                         <input type=\"hidden\" name=\"expected_version\" value=\"{ver}\">\
                         <input type=\"hidden\" name=\"action\" value=\"reconcile\">\
                         <button type=\"submit\" aria-label=\"Reconcile mock receipt {id}\">Reconcile Receipt</button></form>",
                        id = html_escape(&d.id),
                        ver = d.version,
                    ));
                }
                _ => {}
            }
            html.push_str(&format!(
                "<tr id=\"mock-row-{id}\"><td>{id} (v{ver})</td><td>{st}</td><td><code>{sha}</code></td><td>{rcpt}</td><td>{act}</td></tr>\n",
                id = html_escape(&d.id),
                ver = d.version,
                st = state_str,
                sha = html_escape(&d.preview_sha256[..16.min(d.preview_sha256.len())]),
                rcpt = html_escape(receipt_note),
                act = act,
            ));
        }
        html.push_str("</tbody></table></div>\n");
    }
    html.push_str("</section>\n");

    // 4. Offline Inbox (§16.1)
    html.push_str("<section aria-labelledby=\"heading-inbox\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-inbox\">Inbox ({})</h2>\n",
        model.inbox.len()
    ));
    use std::sync::atomic::{AtomicU64, Ordering};
    static CAPTURE_FORM_SEQUENCE: AtomicU64 = AtomicU64::new(1);
    let form_id=format!("{}-{}-{}", std::process::id(), model.today.generated_at_ms.max(0),
        CAPTURE_FORM_SEQUENCE.fetch_add(1, Ordering::Relaxed));
    html.push_str(&format!(r#"<form method="post" action="/dashboard/inbox/submit" aria-label="Capture inbox item">
    <input type="hidden" name="capture_id" value="{form_id}">
    <input type="hidden" name="tz" value="{timezone}">
    <input type="text" name="raw_text" placeholder="Capture note or follow-up..." aria-label="Inbox capture text" maxlength="2000" required>
    <button type="submit">Capture</button></form>"#, timezone=html_escape(model.timezone)));
    html.push_str("<div class=\"table-scroll\" role=\"region\" aria-label=\"Captured inbox items, scrollable table\" tabindex=\"0\"><table aria-label=\"Captured inbox items\"><thead><tr><th>ID</th><th>Status</th><th>Captured Text</th><th>Proposed Date</th><th>Commitment</th></tr></thead><tbody>\n");
    if model.inbox.is_empty() {
        html.push_str("<tr><td colspan=\"5\">Inbox is empty.</td></tr>\n");
    } else {
        for item in model.inbox {
            let date_note = match (&item.proposed_local_date, item.date_ambiguous) {
                (Some(d), true) => format!("{d} (confirm date)"),
                (Some(d), false) => d.clone(),
                (None, _) => "-".to_string(),
            };
            html.push_str(&format!(
                "<tr id=\"inbox-row-{id}\"><td>{id}</td><td>{st}</td><td>{txt}</td><td>{dt}</td><td>{cid}</td></tr>\n",
                id = html_escape(&item.inbox_id),
                st = html_escape(&item.status),
                txt = html_escape(&item.raw_text),
                dt = html_escape(&date_note),
                cid = render_inbox_commitment(item, model.timezone),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    // 5. Node & Storage Health Snapshot (§10.1)
    html.push_str("<section aria-labelledby=\"heading-health\">\n");
    html.push_str("<h2 id=\"heading-health\">System & Node Health</h2>\n");
    if let Some(mig_ver) = model.health.failed_migration_version {
        html.push_str(&format!(
            "<p class=\"badge-warn\">Failed migration v{}: {}</p>\n",
            mig_ver,
            html_escape(
                model
                    .health
                    .failed_migration_reason
                    .as_deref()
                    .unwrap_or("unknown")
            )
        ));
    }
    if let Some(storage_warn) = &model.health.storage_reserve_reason {
        html.push_str(&format!(
            "<p class=\"badge-warn\">Storage reserve notice: {}</p>\n",
            html_escape(storage_warn)
        ));
    }
    html.push_str(&format!(
        "<p>Schema v{} | Protocol v{} | Last Backup: {} | Last Restore Drill: {}</p>\n",
        model.health.schema_version,
        model.health.controller_protocol_version,
        model
            .health
            .backup
            .last_backup_at_ms
            .map(|v| v.to_string())
            .unwrap_or_else(|| "none".into()),
        model
            .health
            .backup
            .last_restore_drill_at_ms
            .map(|v| v.to_string())
            .unwrap_or_else(|| "none".into()),
    ));
    html.push_str("<div class=\"table-scroll\" role=\"region\" aria-label=\"Node health table, scrollable table\" tabindex=\"0\"><table aria-label=\"Node health table\"><thead><tr><th>Node</th><th>Role</th><th>Reachable</th><th>Protocol</th><th>Free Storage (B)</th><th>Sampled At (ms)</th><th>Suspension / Compatibility</th></tr></thead><tbody>\n");
    for n in &model.health.nodes {
        let note = n
            .compatibility_reason
            .as_deref()
            .or(n.suspended_reason.as_deref())
            .unwrap_or("healthy");
        html.push_str(&format!(
            "<tr><td>{id}</td><td>{role}</td><td>{reach}</td><td>v{proto} ({compat})</td><td>{free}</td><td>{samp}{stale}</td><td>{note}</td></tr>\n",
            id = html_escape(&n.node_id),
            role = html_escape(&n.role),
            reach = if n.reachable { "yes" } else { "offline" },
            proto = n.active_protocol_version,
            compat = if n.protocol_compatible { "compatible" } else { "incompatible" },
            free = n.free_storage_bytes,
            samp = n.sampled_at_ms,
            stale = if n.sample_stale { " (stale)" } else { "" },
            note = html_escape(note),
        ));
    }
    html.push_str("</tbody></table></div>\n</section>\n</main>\n");

    if let Some(focus_id) = model.focus_row_id {
        html.push_str(&format!(
            "<script>document.getElementById('{}')?.focus();</script>\n",
            html_escape(focus_id)
        ));
    }
    html.push_str("</body>\n</html>\n");
    html
}

/// Validates and renders a visual workflow graph (`AUT-04`) using accessibility markup (`UI-11`).
/// Rejects cyclic or invalid workflow definitions before rendering.
pub fn render_workflow_graph_html(
    def: &cognitive_cognition::WorkflowDefinition,
) -> Result<String, cognitive_contracts::ContractError> {
    let order = cognitive_cognition::validate_workflow_definition(def)?;
    let by_id: std::collections::BTreeMap<&str, &cognitive_cognition::WorkflowStep> =
        def.steps.iter().map(|s| (s.step_id.as_str(), s)).collect();

    let mut html = format!(
        "<section aria-label=\"Workflow Graph\" data-workflow-id=\"{}\" data-version=\"{}\">\n\
         <h2>Workflow: {} (v{})</h2>\n<ol>\n",
        html_escape(&def.workflow_id),
        def.version,
        html_escape(&def.workflow_id),
        def.version
    );
    for step_id in order {
        let step = by_id[step_id.as_str()];
        let deps = if step.depends_on.is_empty() {
            "none".to_string()
        } else {
            step.depends_on.join(", ")
        };
        let ext_flag = if step.irreversible_external {
            " [IRREVERSIBLE EXTERNAL EFFECT]"
        } else {
            ""
        };
        html.push_str(&format!(
            "  <li id=\"wf-step-{id}\"><strong>{id}</strong> ({act}) — depends_on: {deps}{flag}</li>\n",
            id = html_escape(&step.step_id),
            act = html_escape(&step.action_kind),
            deps = html_escape(&deps),
            flag = html_escape(ext_flag),
        ));
    }
    html.push_str("</ol>\n</section>\n");
    Ok(html)
}

/// Responsive mobile companion HTML view (`UI-08`, `UI-11`) with quick Inbox capture and
/// explicit online approval revalidation notice.
pub fn render_mobile_companion_html(model: &DashboardModel<'_>) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>CognitiveOS Mobile Companion</title>\n<style>\n{css}</style>\n</head>\n<body>\n\
         <a class=\"skip-link\" href=\"#main-content\">Skip to main content</a>\n\
         <header role=\"banner\">\n<h1>CognitiveOS Mobile Companion</h1>\n{nav}</header>\n\
         <main id=\"main-content\" aria-label=\"Mobile Companion\">\n\
         <section aria-labelledby=\"mobile-status\">\n<h2 id=\"mobile-status\">Quick Capture &amp; Status</h2>\n\
         <p role=\"status\" class=\"pill-info\">Approvals and sensitive side effects require live online controller revalidation.</p>\n\
         <div class=\"kpi-grid\">\
         <div class=\"kpi-card\"><div class=\"kpi-label\">Today</div><div class=\"kpi-val\">{today}</div></div>\
         <div class=\"kpi-card\"><div class=\"kpi-label\">Needs Review</div><div class=\"kpi-val\">{rev}</div></div>\
         <div class=\"kpi-card\"><div class=\"kpi-label\">Inbox</div><div class=\"kpi-val\">{inb}</div></div>\
         </div>\n\
         <form class=\"stack\" method=\"post\" action=\"/dashboard/inbox/capture\">\n\
         <label for=\"mobile-inbox\">Quick Capture</label>\n\
         <input id=\"mobile-inbox\" name=\"raw_text\" type=\"text\" required />\n\
         <button type=\"submit\">Capture to Inbox</button>\n\
         </form>\n</section>\n</main>\n</body>\n</html>\n",
        css = views::BASE_DASHBOARD_CSS,
        nav = views::render_nav("/dashboard/mobile"),
        today = model.today.scheduled_items.len() + model.today.undated_items.len(),
        rev = model.review.items.len(),
        inb = model.inbox.len()
    )
}

/// Shared theme for the native owner sign-in; auth and session rules remain in the API.
pub fn render_sign_in_html(message: &str) -> String {
    let theme = include_str!("theme.css");
    let message = html_escape(message);
    format!(r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Sign in to CognitiveOS</title>
<style>{theme}
*{{box-sizing:border-box}}
body{{font:1rem/1.5 var(--font-ui);margin:0;background:var(--canvas);color:var(--ink)}}
main{{width:100%;max-width:30rem;margin:clamp(1.5rem,8vw,6rem) auto;padding:1.75rem clamp(1rem,4vw,2rem);background:var(--panel);border:1px solid var(--border)}}
h1{{font-size:1.65rem;line-height:1.3;letter-spacing:-.025em}}
p{{color:var(--muted)}}
label,input,button{{display:block;margin:.75rem 0}}
input,button{{min-height:2.75rem;padding:.5rem .75rem;border-radius:5px;font:inherit}}
input{{width:100%;border:1px solid var(--field);color:var(--ink);background:var(--panel)}}
button{{background:var(--accent);color:var(--on-accent);border:1px solid var(--accent)}}
:focus-visible{{outline:2px solid var(--focus);outline-offset:3px}}
</style>
</head><body><main><h1>Sign in to CognitiveOS</h1><p role="status">{message}</p>
<form action="/sign-in" method="post">
<label for="secret">Controller secret</label>
<input type="password" id="secret" name="secret" required autocomplete="current-password">
<button type="submit">Sign in</button>
</form></main></body></html>"#)
}
