//! Lightweight, accessible local HTML dashboard (`GET /dashboard`, `POST /dashboard/*`)
//! (§16, §10.1, §16.1–16.4).
//! Zero Node.js or external CDN dependencies; works offline and with inference disabled.
//! Escapes all user/model/external text strictly to prevent XSS.

mod shell;
mod tasks;
pub use tasks::render_tasks_html;
pub mod views;
pub use shell::render_sign_in_html;
pub use views::{
    render_artifacts_html, render_connectors_html, render_evolution_html, render_intelligence_html, render_memory_html,
    render_models_html, render_observatory_html, render_projects_html, render_search_html,
    render_workflows_html, render_workspace_html, render_workspace_html_with_start, EvalRecordSummary, ModelLabEntry,
    SoakSampleSummary,
};

use cognitive_career::mock_ats::State as MockState;
use cognitive_career::{ApplicationSnapshotSummary, MockApplicationView};
use cognitive_contracts::ops::{
    InboxItem, NeedsReviewView, ReviewCategory, SystemHealthSnapshot, TodayView,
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DashboardSurface { Overview, Today, Inbox, Review, Career, Health }

impl DashboardSurface {
    pub fn from_query(query: Option<&str>) -> Self {
        match query {
            Some("today") => Self::Today,
            Some("inbox") => Self::Inbox,
            Some("review") => Self::Review,
            Some("career") => Self::Career,
            Some("health") => Self::Health,
            _ => Self::Overview,
        }
    }
    fn name(self) -> (&'static str, &'static str) {
        match self {
            Self::Overview => ("/dashboard", "Overview"),
            Self::Today => ("/dashboard?view=today", "Today"),
            Self::Inbox => ("/dashboard?view=inbox", "Inbox"),
            Self::Review => ("/dashboard?view=review", "Needs review"),
            Self::Career => ("/dashboard?view=career", "Career"),
            Self::Health => ("/dashboard?view=health", "System health"),
        }
    }
}

pub fn render_dashboard_html(model: &DashboardModel<'_>) -> String {
    render_dashboard_surface(model, DashboardSurface::Overview, "America/Chicago")
}

pub fn render_dashboard_surface(model: &DashboardModel<'_>, surface: DashboardSurface, tz: &str) -> String {
    let (active, heading) = surface.name();
    let mut html = shell::page_head(&format!("{heading} · CognitiveOS"), active, heading, model.status_announcement);
    if model.health.global_pause_active {
        html.push_str(&format!(
            "<p role=\"status\" class=\"notice warning\" id=\"operator-status-banner\">Global pause is active. {}</p>",
            html_escape(model.health.global_pause_reason.as_deref().unwrap_or(""))
        ));
    }
    let tz = html_escape(tz);

    if matches!(surface, DashboardSurface::Overview | DashboardSurface::Today) {
    // 1. Today View & Daily Briefing (§16.2)
    html.push_str("<section aria-labelledby=\"heading-today\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-today\">Today ({})</h2>\n<p id=\"daily-briefing\">{}</p>\n",
        html_escape(&model.today.owner_local_date),
        html_escape(&model.today.daily_briefing_text)
    ));
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Scheduled items due today\"><thead><tr><th>Due</th><th>Type</th><th>Title</th><th>Why Shown</th><th>Next Action</th></tr></thead><tbody>\n");
    if model.today.scheduled_items.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No scheduled items due.</td></tr>\n");
    } else {
        for item in &model.today.scheduled_items {
            // DOT-QA-003: commitment rows link back to the originating Inbox record
            // and expose a real Complete action; task rows link into Needs Review.
            let title_cell = match &item.origin_inbox_id {
                Some(origin) => format!(
                    "<a href=\"#inbox-row-{o}\">{t}</a>",
                    o = html_escape(origin),
                    t = html_escape(&item.title)
                ),
                None => html_escape(&item.title),
            };
            let action_cell = if item.item_kind == "commitment"
                && item.next_action == "complete_commitment"
            {
                format!(
                    "<form class=\"inline\" method=\"post\" action=\"/dashboard/commitments/complete\">\
                     <input type=\"hidden\" name=\"commitment_id\" value=\"{id}\">\
                     <input type=\"hidden\" name=\"tz\" value=\"{tz}\">\
                     <input type=\"text\" name=\"outcome_note\" placeholder=\"Outcome note (optional)\" aria-label=\"Outcome note for {id}\">\
                     <button type=\"submit\" aria-label=\"Complete commitment {id}: {title}\">Complete</button></form>",
                    id = html_escape(&item.item_id),
                    title = html_escape(&item.title),
                )
            } else if item.next_action == "open_needs_review" {
                "<a href=\"/dashboard?view=review#heading-review\">Open in Needs Review</a>".to_string()
            } else {
                html_escape(&item.next_action)
            };
            html.push_str(&format!(
                "<tr id=\"today-row-{id}\"><td>{due}</td><td>{kind}</td><td>{title}</td><td>{why}</td><td>{act}</td></tr>\n",
                id = html_escape(&item.item_id),
                due = html_escape(item.due_display.as_deref().unwrap_or("-")),
                kind = html_escape(&item.item_kind),
                title = title_cell,
                why = html_escape(&item.reason_shown),
                act = action_cell,
            ));
        }
    }
    html.push_str("</tbody></table></div>\n");

    if !model.today.undated_items.is_empty() {
        html.push_str("<h3>Items Without Deadline</h3>\n<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Items without deadline\"><thead><tr><th>ID</th><th>Type</th><th>Title</th><th>Reason</th><th>Next Action</th></tr></thead><tbody>\n");
        for item in &model.today.undated_items {
            let title_cell = match &item.origin_inbox_id {
                Some(origin) => format!(
                    "<a href=\"#inbox-row-{o}\">{t}</a>",
                    o = html_escape(origin),
                    t = html_escape(&item.title)
                ),
                None => html_escape(&item.title),
            };
            let action_cell = if item.item_kind == "commitment"
                && item.next_action == "complete_commitment"
            {
                format!(
                    "<form class=\"inline\" method=\"post\" action=\"/dashboard/commitments/complete\">\
                     <input type=\"hidden\" name=\"commitment_id\" value=\"{id}\">\
                     <input type=\"hidden\" name=\"tz\" value=\"{tz}\">\
                     <input type=\"text\" name=\"outcome_note\" placeholder=\"Outcome note (optional)\" aria-label=\"Outcome note for {id}\">\
                     <button type=\"submit\" aria-label=\"Complete commitment {id}: {title}\">Complete</button></form>",
                    id = html_escape(&item.item_id),
                    title = html_escape(&item.title),
                )
            } else if item.next_action == "open_needs_review" {
                "<a href=\"/dashboard?view=review#heading-review\">Open in Needs Review</a>".to_string()
            } else {
                html_escape(&item.next_action)
            };
            html.push_str(&format!(
                "<tr id=\"undated-row-{id}\"><td>{id}</td><td>{kind}</td><td>{title}</td><td>{why}</td><td>{act}</td></tr>\n",
                id = html_escape(&item.item_id),
                kind = html_escape(&item.item_kind),
                title = title_cell,
                why = html_escape(&item.reason_shown),
                act = action_cell,
            ));
        }
        html.push_str("</tbody></table></div>\n");
    }
    html.push_str("</section>\n");

    }

    if matches!(surface, DashboardSurface::Overview | DashboardSurface::Review) {
    // 2. Needs Review Queue (§16.3) with interactive forms
    html.push_str("<section aria-labelledby=\"heading-review\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-review\">Needs Review ({})</h2>\n",
        model.review.items.len()
    ));
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Items needing owner review\"><thead><tr><th>Item</th><th>Category</th><th>Goal / Source</th><th>Details</th><th>Destination</th><th>Actions</th></tr></thead><tbody>\n");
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

    }

    if matches!(surface, DashboardSurface::Overview | DashboardSurface::Career) {
    // 3. Career Applications, Mock ATS Drafts & Interview Follow-up (§12, §16.4)
    html.push_str("<section aria-labelledby=\"heading-career\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-career\">Career Snapshots ({}) &amp; Mock Drafts ({})</h2>\n",
        model.career_snapshots.len(),
        model.mock_applications.len()
    ));
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Prepared career snapshots\"><thead><tr><th>Snapshot</th><th>Role / Company</th><th>Platform</th><th>Résumé SHA-256</th><th>Schedule Follow-up (§16.4)</th></tr></thead><tbody>\n");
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
        html.push_str("<h3>Mock ATS Application Drafts</h3>\n<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Mock ATS drafts\"><thead><tr><th>Draft</th><th>State</th><th>Preview SHA-256</th><th>Receipt</th><th>Actions</th></tr></thead><tbody>\n");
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

    }

    if matches!(surface, DashboardSurface::Overview | DashboardSurface::Inbox) {
    // 4. Offline Inbox (§16.1)
    html.push_str("<section aria-labelledby=\"heading-inbox\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-inbox\">Inbox ({})</h2>\n",
        model.inbox.len()
    ));
    html.push_str(&format!(
        "<p class=\"muted\">Save a note, link, or follow-up without using a model.</p>\
         <form class=\"composer\" method=\"post\" action=\"/dashboard/inbox/capture\" aria-label=\"Capture inbox item\">\
         <input type=\"hidden\" name=\"tz\" value=\"{tz}\">\
         <label for=\"inbox-text\">Quick capture</label>\
         <textarea id=\"inbox-text\" name=\"raw_text\" placeholder=\"What should you remember?\" aria-label=\"Inbox capture text\" required></textarea>\
         <div class=\"composer-footer\"><span class=\"meta\">Saved to your personal Inbox</span><button class=\"primary\" type=\"submit\">Capture</button></div></form>",
    ));
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Captured inbox items\"><thead><tr><th>ID</th><th>Status</th><th>Captured Text</th><th>Proposed Date</th><th>Linked Commitment</th><th>Actions</th></tr></thead><tbody>\n");
    if model.inbox.is_empty() {
        html.push_str("<tr><td colspan=\"6\">Inbox is empty.</td></tr>\n");
    } else {
        for item in model.inbox {
            let date_note = match (&item.proposed_local_date, item.date_ambiguous) {
                (Some(d), true) => format!("{d} (confirm date)"),
                (Some(d), false) => d.clone(),
                (None, _) => "-".to_string(),
            };
            // DOT-QA-003: open captures expose a Confirm action (idempotent server-side);
            // a linked commitment is a link to its Today row (the underlying record).
            let linked_cell = match &item.linked_commitment_id {
                Some(cid) => format!(
                    "<a href=\"/dashboard?view=today#today-row-{c}\">{c}</a>",
                    c = html_escape(cid)
                ),
                None => "-".to_string(),
            };
            let action_cell = if item.status == "open" && item.linked_commitment_id.is_none() {
                format!(
                    "<details><summary>Plan a commitment</summary><form class=\"inline\" method=\"post\" action=\"/dashboard/inbox/confirm\">\
                     <input type=\"hidden\" name=\"inbox_id\" value=\"{id}\">\
                     <input type=\"hidden\" name=\"title\" value=\"{title}\">\
                     <input type=\"hidden\" name=\"tz\" value=\"{tz}\">\
                     <label>Due date <input type=\"date\" name=\"due_local_date\" required></label>\
                     <button type=\"submit\" aria-label=\"Confirm inbox item {id} as commitment\">Confirm commitment</button></form></details>",
                    id = html_escape(&item.inbox_id),
                    title = html_escape(&item.proposed_title),
                    tz = tz,
                )
            } else {
                html_escape(&item.status)
            };
            html.push_str(&format!(
                "<tr id=\"inbox-row-{id}\"><td>{id}</td><td>{st}</td><td>{txt}</td><td>{dt}</td><td>{cid}</td><td>{act}</td></tr>\n",
                id = html_escape(&item.inbox_id),
                st = html_escape(&item.status),
                txt = html_escape(&item.raw_text),
                dt = html_escape(&date_note),
                cid = linked_cell,
                act = action_cell,
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    }

    if matches!(surface, DashboardSurface::Overview | DashboardSurface::Health) {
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
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Node health table\"><thead><tr><th>Node</th><th>Role</th><th>Reachable</th><th>Protocol</th><th>Free Storage (B)</th><th>Sampled At (ms)</th><th>Suspension / Compatibility</th></tr></thead><tbody>\n");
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
    html.push_str("</tbody></table></div>\n</section>\n");
    }
    html.push_str(&shell::page_tail(active));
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
    let path = "/dashboard/mobile";
    let mut html = shell::page_head("CognitiveOS Mobile Companion", path, "Quick capture", model.status_announcement);
    html.push_str(&format!(
        "<section aria-labelledby=\"mobile-status\"><h2 id=\"mobile-status\">Quick Capture &amp; Status</h2>\
         <p class=\"muted\">Save a thought here. Approvals still require a live controller connection.</p>\
         <form class=\"composer\" method=\"post\" action=\"/dashboard/inbox/capture\">\
         <label for=\"mobile-inbox\">Quick Capture</label>\
         <textarea id=\"mobile-inbox\" name=\"raw_text\" required></textarea>\
         <div class=\"composer-footer\"><a href=\"/dashboard?view=inbox\">Go to Inbox</a>\
         <button class=\"primary\" type=\"submit\">Capture to Inbox</button></div></form>\
         <p class=\"meta\">{} items in Today · {} need review · {} in Inbox</p></section>",
        model.today.scheduled_items.len() + model.today.undated_items.len(),
        model.review.items.len(), model.inbox.len(),
    ));
    html.push_str(&shell::page_tail(path));
    html
}
