//! Lightweight, accessible local HTML dashboard (`GET /dashboard`) (§16, §10.1, §16.1–16.3).
//! Zero Node.js or external CDN dependencies; works offline and with inference disabled.
//! Escapes all user/model/external text strictly to prevent XSS.

use cognitive_contracts::ops::{
    InboxItem, NeedsReviewView, SystemHealthSnapshot, TodayView,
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
    pub status_announcement: Option<&'a str>,
}

pub fn render_dashboard_html(model: &DashboardModel<'_>) -> String {
    let mut html = String::with_capacity(8192);
    html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n");
    html.push_str("<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str("<title>CognitiveOS v3 — Local Operator Dashboard</title>\n");
    html.push_str("<style>\n");
    html.push_str(
        "body{font-family:system-ui,sans-serif;max-width:1080px;margin:1.5rem auto;padding:0 1rem;line-height:1.45;color:#111;background:#fafafa}\
         header,section{background:#fff;border:1px solid #d4d4d8;border-radius:8px;padding:1rem 1.25rem;margin-bottom:1rem}\
         h1,h2{margin-top:0}table{width:100%;border-collapse:collapse;margin-top:.5rem}\
         th,td{text-align:left;padding:.45rem .5rem;border-bottom:1px solid #e4e4e7;vertical-align:top}\
         .badge-warn{background:#fef3c7;color:#92400e;padding:.15rem .45rem;border-radius:4px;font-weight:600}\
         .badge-ok{background:#dcfce7;color:#166534;padding:.15rem .45rem;border-radius:4px;font-weight:600}\
         button{padding:.35rem .65rem;margin-right:.35rem;cursor:pointer}\n",
    );
    html.push_str("</style>\n</head>\n<body>\n");

    // Live accessible status region (§16.3: announce changed status in text)
    html.push_str("<header role=\"banner\">\n");
    html.push_str("<h1>CognitiveOS v3 — Sovereign Local Controller</h1>\n");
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
    html.push_str("</p>\n</header>\n<main>\n");

    // 1. Today View & Daily Briefing (§16.2)
    html.push_str("<section aria-labelledby=\"heading-today\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-today\">Today ({})</h2>\n<p id=\"daily-briefing\">{}</p>\n",
        html_escape(&model.today.owner_local_date),
        html_escape(&model.today.daily_briefing_text)
    ));
    html.push_str("<table aria-label=\"Scheduled items due today\"><thead><tr><th>Due</th><th>Type</th><th>Title</th><th>Why Shown</th><th>Next Action</th></tr></thead><tbody>\n");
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
                act = html_escape(&item.next_action),
            ));
        }
    }
    html.push_str("</tbody></table>\n");

    if !model.today.undated_items.is_empty() {
        html.push_str("<h3>Items Without Deadline</h3>\n<table aria-label=\"Items without deadline\"><thead><tr><th>ID</th><th>Type</th><th>Title</th><th>Reason</th><th>Next Action</th></tr></thead><tbody>\n");
        for item in &model.today.undated_items {
            html.push_str(&format!(
                "<tr id=\"undated-row-{id}\"><td>{id}</td><td>{kind}</td><td>{title}</td><td>{why}</td><td>{act}</td></tr>\n",
                id = html_escape(&item.item_id),
                kind = html_escape(&item.item_kind),
                title = html_escape(&item.title),
                why = html_escape(&item.reason_shown),
                act = html_escape(&item.next_action),
            ));
        }
        html.push_str("</tbody></table>\n");
    }
    html.push_str("</section>\n");

    // 2. Needs Review Queue (§16.3)
    html.push_str("<section aria-labelledby=\"heading-review\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-review\">Needs Review ({})</h2>\n",
        model.review.items.len()
    ));
    html.push_str("<table aria-label=\"Items needing owner review\"><thead><tr><th>Item</th><th>Category</th><th>Goal / Source</th><th>Details</th><th>Destination</th><th>Actions</th></tr></thead><tbody>\n");
    if model.review.items.is_empty() {
        html.push_str("<tr><td colspan=\"6\">No items awaiting owner review.</td></tr>\n");
    } else {
        for item in &model.review.items {
            let cat = match item.category {
                cognitive_contracts::ops::ReviewCategory::PendingApproval => "pending_approval",
                cognitive_contracts::ops::ReviewCategory::UncertainOutcome => "uncertain_outcome",
                cognitive_contracts::ops::ReviewCategory::DisputedMemoryFact => {
                    "disputed_memory_fact"
                }
                cognitive_contracts::ops::ReviewCategory::BlockedWorkerCapability => {
                    "blocked_worker_capability"
                }
            };
            let mut buttons = String::new();
            for choice in &item.valid_choices {
                buttons.push_str(&format!(
                    "<button type=\"button\" data-review-id=\"{id}\" data-version=\"{ver}\" data-choice=\"{ch}\" aria-label=\"{ch} for review item {id}\">{ch}</button>",
                    id = html_escape(&item.review_id),
                    ver = item.version,
                    ch = html_escape(choice),
                ));
            }
            html.push_str(&format!(
                "<tr id=\"review-row-{id}\" tabindex=\"-1\"><td>{id} (v{ver})</td><td>{cat}</td><td>{src}</td><td>{sum}</td><td>{dst}</td><td>{btns}</td></tr>\n",
                id = html_escape(&item.review_id),
                ver = item.version,
                cat = html_escape(&cat),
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
    html.push_str("</tbody></table>\n</section>\n");

    // 3. Offline Inbox (§16.1)
    html.push_str("<section aria-labelledby=\"heading-inbox\">\n");
    html.push_str(&format!(
        "<h2 id=\"heading-inbox\">Inbox ({})</h2>\n",
        model.inbox.len()
    ));
    html.push_str("<table aria-label=\"Captured inbox items\"><thead><tr><th>ID</th><th>Status</th><th>Captured Text</th><th>Proposed Date</th><th>Linked Commitment</th></tr></thead><tbody>\n");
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
                cid = html_escape(item.linked_commitment_id.as_deref().unwrap_or("-")),
            ));
        }
    }
    html.push_str("</tbody></table>\n</section>\n");

    // 4. Node & Storage Health Snapshot (§10.1)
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
    html.push_str("<table aria-label=\"Node health table\"><thead><tr><th>Node</th><th>Role</th><th>Reachable</th><th>Protocol</th><th>Free Storage (B)</th><th>Sampled At (ms)</th><th>Suspension / Compatibility</th></tr></thead><tbody>\n");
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
    html.push_str("</tbody></table>\n</section>\n</main>\n</body>\n</html>\n");
    html
}
