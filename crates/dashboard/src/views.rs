//! Extended accessible HTML views (`UI-01..11`) for the full CognitiveOS v3 operator surface.
//! Every template uses strict `html_escape`, contains zero `<script>` tags (strict CSP compliance),
//! and relies solely on progressive server-rendered HTML forms.

use cognitive_memory::automation::{WorkflowRunView, WorkflowVersionView};
use cognitive_memory::compartments::{CompartmentView, ConnectorView};
use cognitive_memory::ingestion::UniversalSearchHit;
use cognitive_memory::intelligence_d::DecisionJournalEntry;
use cognitive_memory::research_and_projects::{
    CitedResearchReport, PeriodReviewSummary, ProjectBoardView, ResearchSourceSummary,
};
use cognitive_memory::sync_assistant::NotificationView;
use cognitive_memory::workspace_ui::{
    ConversationMessageView, ConversationThreadView, WorkspaceArtifactView,
};

use crate::html_escape;

pub(crate) const BASE_DASHBOARD_CSS: &str =
    "body{font-family:system-ui,sans-serif;max-width:1160px;margin:1.5rem auto;padding:0 1rem;line-height:1.45;color:#111;background:#fafafa}\
     header,section{background:#fff;border:1px solid #d4d4d8;border-radius:8px;padding:1rem 1.25rem;margin-bottom:1rem}\
     nav.tabs{display:flex;flex-wrap:wrap;gap:.45rem;margin:.5rem 0 .75rem 0}\
     nav.tabs a{text-decoration:none;padding:.3rem .65rem;border:1px solid #d4d4d8;border-radius:6px;color:#111;background:#f4f4f5;font-weight:500}\
     nav.tabs a.active{background:#18181b;color:#fff;border-color:#18181b}\
     h1,h2,h3{margin-top:0}table{width:100%;border-collapse:collapse;margin-top:.5rem}\
     th,td{text-align:left;padding:.45rem .5rem;border-bottom:1px solid #e4e4e7;vertical-align:top}\
     .badge-warn{background:#fef3c7;color:#92400e;padding:.15rem .45rem;border-radius:4px;font-weight:600}\
     .badge-ok{background:#dcfce7;color:#166534;padding:.15rem .45rem;border-radius:4px;font-weight:600}\
     .grid-3{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:.75rem}\
     .lane{border:1px solid #e4e4e7;border-radius:6px;padding:.75rem;background:#fafafa}\
     form.inline{display:inline;margin-right:.35rem}form.stack{display:flex;flex-wrap:wrap;gap:.4rem;align-items:center;margin-bottom:.75rem}\
     input,select,textarea{padding:.3rem .45rem;border:1px solid #d4d4d8;border-radius:4px}\
     textarea{width:100%;min-height:4.5rem;font-family:monospace}\
     button{padding:.35rem .65rem;margin-right:.35rem;cursor:pointer}\
     pre.mono{background:#f4f4f5;padding:.5rem;border-radius:4px;overflow-x:auto;white-space:pre-wrap}\n";

pub(crate) fn render_nav(active_path: &str) -> String {
    let links = [
        ("/dashboard", "Overview"),
        ("/dashboard/mobile", "Mobile"),
        ("/dashboard/search", "Search"),
        ("/dashboard/workspace", "Threads & Artifacts"),
        ("/dashboard/connectors", "Connectors & Compartments"),
        ("/dashboard/workflows", "Workflows & Graphs"),
        ("/dashboard/projects", "Projects Kanban"),
        ("/dashboard/intelligence", "Research, Decisions & Review"),
    ];
    let mut out = String::from("<nav class=\"tabs\" aria-label=\"Dashboard navigation\">\n");
    for (href, label) in links {
        let cls = if active_path == href {
            " class=\"active\" aria-current=\"page\""
        } else {
            ""
        };
        out.push_str(&format!(
            "  <a href=\"{href}\"{cls}>{label}</a>\n",
            href = html_escape(href),
            label = html_escape(label),
        ));
    }
    out.push_str("</nav>\n");
    out
}

fn page_head(title: &str, active_path: &str, heading: &str, announcement: Option<&str>) -> String {
    let mut html = String::with_capacity(2048);
    html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str(&format!("<title>{}</title>\n<style>\n", html_escape(title)));
    html.push_str(BASE_DASHBOARD_CSS);
    html.push_str("</style>\n</head>\n<body>\n<header role=\"banner\">\n");
    html.push_str(&format!("<h1>{}</h1>\n", html_escape(heading)));
    html.push_str(&render_nav(active_path));
    if let Some(msg) = announcement {
        html.push_str(&format!(
            "<p role=\"status\" aria-live=\"polite\" class=\"badge-ok\">{}</p>\n",
            html_escape(msg)
        ));
    } else {
        html.push_str("<p role=\"status\" aria-live=\"polite\">Ready</p>\n");
    }
    html.push_str("</header>\n<main>\n");
    html
}

fn page_tail() -> &'static str {
    "</main>\n</body>\n</html>\n"
}

pub fn render_search_html(
    query: &str,
    scope: &str,
    hits: &[UniversalSearchHit],
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — Universal Search",
        "/dashboard/search",
        "Universal Scoped Search",
        announcement,
    );
    html.push_str("<section aria-labelledby=\"search-heading\">\n<h2 id=\"search-heading\">Search Memory, Goals &amp; Inbox</h2>\n");
    html.push_str(&format!(
        "<form class=\"stack\" method=\"get\" action=\"/dashboard/search\" aria-label=\"Universal search form\">\
         <input type=\"text\" name=\"q\" value=\"{q}\" placeholder=\"Search keyword...\" aria-label=\"Search query\" required>\
         <input type=\"text\" name=\"scope\" value=\"{sc}\" placeholder=\"personal\" aria-label=\"Scope filter\">\
         <button type=\"submit\">Search</button></form>\n",
        q = html_escape(query),
        sc = html_escape(scope),
    ));
    html.push_str(&format!("<p>Results ({}):</p>\n", hits.len()));
    html.push_str("<table aria-label=\"Search results\"><thead><tr><th>Kind</th><th>ID</th><th>Scope</th><th>Snippet</th></tr></thead><tbody>\n");
    if hits.is_empty() {
        html.push_str("<tr><td colspan=\"4\">No matching scoped records found.</td></tr>\n");
    } else {
        for hit in hits {
            html.push_str(&format!(
                "<tr><td>{k}</td><td><code>{id}</code></td><td>{sc}</td><td>{sn}</td></tr>\n",
                k = html_escape(&hit.entity_kind),
                id = html_escape(&hit.entity_id),
                sc = html_escape(&hit.scope),
                sn = html_escape(&hit.snippet),
            ));
        }
    }
    html.push_str("</tbody></table>\n</section>\n");
    html.push_str(page_tail());
    html
}

pub fn render_workspace_html(
    threads: &[ConversationThreadView],
    selected_thread_id: Option<&str>,
    messages: &[ConversationMessageView],
    artifacts: &[WorkspaceArtifactView],
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — Threads & Artifacts",
        "/dashboard/workspace",
        "Scoped Threads & Artifact Workspace",
        announcement,
    );

    html.push_str("<section aria-labelledby=\"threads-heading\">\n<h2 id=\"threads-heading\">Conversation Threads</h2>\n");
    html.push_str(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/threads\" aria-label=\"Create conversation thread\">\
         <input type=\"text\" name=\"thread_id\" placeholder=\"thread-id\" aria-label=\"Thread ID\" required>\
         <input type=\"text\" name=\"scope\" value=\"personal\" aria-label=\"Thread scope\" required>\
         <input type=\"text\" name=\"title\" placeholder=\"Thread title\" aria-label=\"Thread title\" required>\
         <input type=\"text\" name=\"model_id\" value=\"bonsai-2.5-27b\" aria-label=\"Model ID\" required>\
         <button type=\"submit\">Create Thread</button></form>\n",
    );
    html.push_str("<table aria-label=\"Conversation threads\"><thead><tr><th>Thread</th><th>Scope</th><th>Title</th><th>Model</th><th>Inspect</th></tr></thead><tbody>\n");
    if threads.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No conversation threads yet.</td></tr>\n");
    } else {
        for t in threads {
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>{sc}</td><td>{ti}</td><td>{mo}</td>\
                 <td><a href=\"/dashboard/workspace?thread_id={id}\">View Messages</a></td></tr>\n",
                id = html_escape(&t.thread_id),
                sc = html_escape(&t.scope),
                ti = html_escape(&t.title),
                mo = html_escape(&t.model_id),
            ));
        }
    }
    html.push_str("</tbody></table>\n");

    if let Some(tid) = selected_thread_id {
        html.push_str(&format!("<h3>Messages in {}</h3>\n", html_escape(tid)));
        html.push_str(&format!(
            "<form class=\"stack\" method=\"post\" action=\"/dashboard/threads/message\" aria-label=\"Append thread message\">\
             <input type=\"hidden\" name=\"thread_id\" value=\"{tid}\">\
             <select name=\"role\" aria-label=\"Message role\">\
               <option value=\"owner\">owner</option>\
               <option value=\"assistant\">assistant</option>\
               <option value=\"system\">system</option>\
             </select>\
             <input type=\"text\" name=\"content\" placeholder=\"Message content...\" aria-label=\"Message content\" required>\
             <button type=\"submit\">Append Message</button></form>\n",
            tid = html_escape(tid),
        ));
        html.push_str("<table aria-label=\"Thread messages\"><thead><tr><th>Role</th><th>Content</th><th>Model</th></tr></thead><tbody>\n");
        if messages.is_empty() {
            html.push_str("<tr><td colspan=\"3\">No messages in thread.</td></tr>\n");
        } else {
            for m in messages {
                html.push_str(&format!(
                    "<tr><td>{r}</td><td>{c}</td><td>{mo}</td></tr>\n",
                    r = html_escape(&m.role),
                    c = html_escape(&m.content),
                    mo = html_escape(m.model_id.as_deref().unwrap_or("-")),
                ));
            }
        }
        html.push_str("</tbody></table>\n");
    }
    html.push_str("</section>\n");

    html.push_str("<section aria-labelledby=\"artifacts-heading\">\n<h2 id=\"artifacts-heading\">Versioned Artifact Workspace</h2>\n");
    html.push_str(
        "<form method=\"post\" action=\"/dashboard/artifacts\" aria-label=\"Save workspace artifact\">\
         <div class=\"stack\">\
         <input type=\"text\" name=\"artifact_id\" placeholder=\"art-id\" aria-label=\"Artifact ID\" required>\
         <input type=\"text\" name=\"scope\" value=\"personal\" aria-label=\"Artifact scope\" required>\
         <input type=\"text\" name=\"title\" placeholder=\"Artifact title\" aria-label=\"Artifact title\" required>\
         <input type=\"text\" name=\"format\" value=\"markdown\" aria-label=\"Artifact format\" required>\
         </div>\
         <textarea name=\"content\" placeholder=\"Artifact body...\" aria-label=\"Artifact content\" required></textarea>\
         <p><button type=\"submit\">Save Draft Artifact</button></p></form>\n",
    );
    html.push_str("<table aria-label=\"Workspace artifacts\"><thead><tr><th>ID (v)</th><th>Scope</th><th>Title</th><th>Status</th><th>SHA-256</th><th>Action</th></tr></thead><tbody>\n");
    if artifacts.is_empty() {
        html.push_str("<tr><td colspan=\"6\">No workspace artifacts saved.</td></tr>\n");
    } else {
        for a in artifacts {
            let verify_form = if a.status != "verified" {
                format!(
                    "<form class=\"inline\" method=\"post\" action=\"/dashboard/artifacts/verify\">\
                     <input type=\"hidden\" name=\"artifact_id\" value=\"{id}\">\
                     <input type=\"hidden\" name=\"expected_sha256\" value=\"{sha}\">\
                     <button type=\"submit\">Verify SHA</button></form>",
                    id = html_escape(&a.artifact_id),
                    sha = html_escape(&a.content_sha256),
                )
            } else {
                "<span class=\"badge-ok\">verified</span>".to_string()
            };
            html.push_str(&format!(
                "<tr><td><code>{id}</code> (v{ver})</td><td>{sc}</td><td>{ti}</td><td>{st}</td><td><code>{short}</code></td><td>{act}</td></tr>\n",
                id = html_escape(&a.artifact_id),
                ver = a.version,
                sc = html_escape(&a.scope),
                ti = html_escape(&a.title),
                st = html_escape(&a.status),
                short = html_escape(&a.content_sha256[..16.min(a.content_sha256.len())]),
                act = verify_form,
            ));
        }
    }
    html.push_str("</tbody></table>\n</section>\n");
    html.push_str(page_tail());
    html
}

pub fn render_connectors_html(
    compartments: &[CompartmentView],
    connectors: &[ConnectorView],
    notifications: &[NotificationView],
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — Connectors & Compartments",
        "/dashboard/connectors",
        "Context Compartments & Connector Lifecycle",
        announcement,
    );

    html.push_str("<section aria-labelledby=\"compartments-heading\">\n<h2 id=\"compartments-heading\">Context Compartments</h2>\n");
    html.push_str(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/compartments\" aria-label=\"Create context compartment\">\
         <input type=\"text\" name=\"compartment_id\" placeholder=\"comp-id\" aria-label=\"Compartment ID\" required>\
         <input type=\"text\" name=\"name\" placeholder=\"Display Name\" aria-label=\"Compartment Name\" required>\
         <select name=\"kind\" aria-label=\"Compartment Kind\">\
           <option value=\"personal\">personal</option>\
           <option value=\"career\">career</option>\
           <option value=\"project\">project</option>\
         </select>\
         <input type=\"text\" name=\"scope\" placeholder=\"personal\" aria-label=\"Compartment Scope\" required>\
         <button type=\"submit\">Create Compartment</button></form>\n",
    );
    html.push_str(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/compartments/grant\" aria-label=\"Grant compartment read visibility\">\
         <input type=\"text\" name=\"from_id\" placeholder=\"from_compartment_id\" aria-label=\"From Compartment ID\" required>\
         <input type=\"text\" name=\"to_id\" placeholder=\"to_compartment_id\" aria-label=\"To Compartment ID\" required>\
         <button type=\"submit\">Grant Read Access</button></form>\n",
    );
    html.push_str("<table aria-label=\"Compartments table\"><thead><tr><th>ID</th><th>Name</th><th>Kind</th><th>Scope</th></tr></thead><tbody>\n");
    if compartments.is_empty() {
        html.push_str("<tr><td colspan=\"4\">No compartments configured.</td></tr>\n");
    } else {
        for c in compartments {
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>{nm}</td><td>{kd}</td><td>{sc}</td></tr>\n",
                id = html_escape(&c.compartment_id),
                nm = html_escape(&c.name),
                kd = html_escape(c.kind.as_str()),
                sc = html_escape(&c.scope),
            ));
        }
    }
    html.push_str("</tbody></table>\n</section>\n");

    html.push_str("<section aria-labelledby=\"connectors-heading\">\n<h2 id=\"connectors-heading\">External Connectors (Opt-In, Disabled by Default)</h2>\n");
    html.push_str(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/connectors/install\" aria-label=\"Install connector\">\
         <input type=\"text\" name=\"connector_id\" placeholder=\"rss-tech\" aria-label=\"Connector ID\" required>\
         <input type=\"text\" name=\"kind\" placeholder=\"rss|git_forge|home_assistant|ics\" aria-label=\"Connector Kind\" required>\
         <input type=\"text\" name=\"display_name\" placeholder=\"Display Name\" aria-label=\"Connector Display Name\" required>\
         <input type=\"text\" name=\"scopes\" value=\"research\" aria-label=\"Comma-separated scopes\">\
         <button type=\"submit\">Install (Disabled)</button></form>\n",
    );
    html.push_str(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/connectors/sync\" aria-label=\"Run read-only connector sync\">\
         <input type=\"text\" name=\"connector_id\" placeholder=\"connector_id\" aria-label=\"Sync Connector ID\" required>\
         <input type=\"text\" name=\"base_url\" placeholder=\"http://127.0.0.1:PORT\" aria-label=\"Connector Base URL\" required>\
         <input type=\"text\" name=\"allowed_host\" placeholder=\"127.0.0.1:PORT\" aria-label=\"Allowed Host\" required>\
         <input type=\"text\" name=\"path_or_repo\" placeholder=\"/feed.xml or owner/repo\" aria-label=\"Feed Path or Repo\">\
         <input type=\"text\" name=\"scope\" value=\"research\" aria-label=\"Target Scope\" required>\
         <button type=\"submit\">Run Read-Only Sync</button></form>\n",
    );
    html.push_str("<table aria-label=\"Connectors table\"><thead><tr><th>ID</th><th>Kind</th><th>Scopes</th><th>State</th><th>Last Health</th><th>Actions</th></tr></thead><tbody>\n");
    if connectors.is_empty() {
        html.push_str("<tr><td colspan=\"6\">No connectors installed.</td></tr>\n");
    } else {
        for c in connectors {
            let state_badge = if c.revoked {
                "<span class=\"badge-warn\">revoked</span>"
            } else if c.enabled {
                "<span class=\"badge-ok\">enabled</span>"
            } else {
                "<span class=\"badge-warn\">disabled</span>"
            };
            let mut acts = String::new();
            if !c.revoked {
                let toggle = if c.enabled { "disable" } else { "enable" };
                let label = if c.enabled { "Disable" } else { "Enable" };
                acts.push_str(&format!(
                    "<form class=\"inline\" method=\"post\" action=\"/dashboard/connectors/action\">\
                     <input type=\"hidden\" name=\"connector_id\" value=\"{id}\">\
                     <input type=\"hidden\" name=\"action\" value=\"{act}\">\
                     <button type=\"submit\">{lbl}</button></form>",
                    id = html_escape(&c.connector_id),
                    act = toggle,
                    lbl = label,
                ));
                acts.push_str(&format!(
                    "<form class=\"inline\" method=\"post\" action=\"/dashboard/connectors/action\">\
                     <input type=\"hidden\" name=\"connector_id\" value=\"{id}\">\
                     <input type=\"hidden\" name=\"action\" value=\"revoke\">\
                     <button type=\"submit\">Revoke</button></form>",
                    id = html_escape(&c.connector_id),
                ));
            }
            html.push_str(&format!(
                "<tr><td><code>{id}</code> ({nm})</td><td>{kd}</td><td>{sc}</td><td>{st}</td><td>{hl}</td><td>{acts}</td></tr>\n",
                id = html_escape(&c.connector_id),
                nm = html_escape(&c.display_name),
                kd = html_escape(&c.kind),
                sc = html_escape(&c.scopes.join(", ")),
                st = state_badge,
                hl = html_escape(c.last_health_status.as_deref().unwrap_or("-")),
                acts = acts,
            ));
        }
    }
    html.push_str("</tbody></table>\n</section>\n");

    html.push_str("<section aria-labelledby=\"notif-heading\">\n<h2 id=\"notif-heading\">Recent Notifications</h2>\n");
    html.push_str("<table aria-label=\"Notifications\"><thead><tr><th>ID</th><th>Scope</th><th>Title</th><th>Status</th></tr></thead><tbody>\n");
    if notifications.is_empty() {
        html.push_str("<tr><td colspan=\"4\">No notifications logged.</td></tr>\n");
    } else {
        for n in notifications {
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>{sc}</td><td>{ti}: {bd}</td><td>{st}</td></tr>\n",
                id = html_escape(&n.notification_id),
                sc = html_escape(&n.scope),
                ti = html_escape(&n.title),
                bd = html_escape(&n.body),
                st = html_escape(&n.status),
            ));
        }
    }
    html.push_str("</tbody></table>\n</section>\n");
    html.push_str(page_tail());
    html
}

pub fn render_workflows_html(
    versions: &[WorkflowVersionView],
    runs: &[WorkflowRunView],
    selected_graph_html: Option<&str>,
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — Workflows & Visual Graphs",
        "/dashboard/workflows",
        "Versioned Workflows & Execution Runs",
        announcement,
    );

    if let Some(graph) = selected_graph_html {
        html.push_str(graph);
    }

    html.push_str("<section aria-labelledby=\"wf-create-heading\">\n<h2 id=\"wf-create-heading\">Register Workflow Version (JSON Definition)</h2>\n");
    html.push_str(
        "<form method=\"post\" action=\"/dashboard/workflows\" aria-label=\"Save workflow definition\">\
         <textarea name=\"definition_json\" placeholder='{\"workflow_id\":\"wf-demo\",\"version\":1,\"schema_version\":1,\"trigger_event_kind\":\"webhook\",\"required_scopes\":[\"research\"],\"max_loop_iterations\":4,\"steps\":[{\"step_id\":\"s1\",\"action_kind\":\"read_rss\",\"depends_on\":[],\"irreversible_external\":false}]}' aria-label=\"Workflow JSON\" required></textarea>\
         <p><button type=\"submit\">Save Disabled Version</button></p></form>\n",
    );

    html.push_str("<h3>Saved Workflow Versions</h3>\n");
    html.push_str("<table aria-label=\"Workflow versions\"><thead><tr><th>Workflow</th><th>Version</th><th>Status</th><th>Tested</th><th>Graph &amp; Actions</th></tr></thead><tbody>\n");
    if versions.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No workflow versions saved.</td></tr>\n");
    } else {
        for v in versions {
            let mut acts = format!(
                "<a href=\"/dashboard/workflows/{id}/{ver}\">Graph</a> ",
                id = html_escape(&v.workflow_id),
                ver = v.version,
            );
            acts.push_str(&format!(
                "<form class=\"inline\" method=\"post\" action=\"/dashboard/workflows/action\">\
                 <input type=\"hidden\" name=\"workflow_id\" value=\"{id}\">\
                 <input type=\"hidden\" name=\"version\" value=\"{ver}\">\
                 <input type=\"hidden\" name=\"action\" value=\"test\">\
                 <button type=\"submit\">Fixture Test</button></form>",
                id = html_escape(&v.workflow_id),
                ver = v.version,
            ));
            if v.test_passed && v.status != "active" {
                acts.push_str(&format!(
                    "<form class=\"inline\" method=\"post\" action=\"/dashboard/workflows/action\">\
                     <input type=\"hidden\" name=\"workflow_id\" value=\"{id}\">\
                     <input type=\"hidden\" name=\"version\" value=\"{ver}\">\
                     <input type=\"hidden\" name=\"action\" value=\"activate\">\
                     <button type=\"submit\">Activate</button></form>",
                    id = html_escape(&v.workflow_id),
                    ver = v.version,
                ));
            }
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>v{ver}</td><td>{st}</td><td>{tp}</td><td>{acts}</td></tr>\n",
                id = html_escape(&v.workflow_id),
                ver = v.version,
                st = html_escape(&v.status),
                tp = if v.test_passed { "yes" } else { "no" },
                acts = acts,
            ));
        }
    }
    html.push_str("</tbody></table>\n</section>\n");

    html.push_str("<section aria-labelledby=\"wf-runs-heading\">\n<h2 id=\"wf-runs-heading\">Workflow Runs</h2>\n");
    html.push_str("<table aria-label=\"Workflow runs\"><thead><tr><th>Run ID</th><th>Workflow (v)</th><th>Trigger Event</th><th>Status</th><th>Reason</th></tr></thead><tbody>\n");
    if runs.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No workflow runs recorded.</td></tr>\n");
    } else {
        for r in runs {
            html.push_str(&format!(
                "<tr><td><code>{rid}</code></td><td>{wid} (v{ver})</td><td><code>{ev}</code></td><td>{st}</td><td>{rs}</td></tr>\n",
                rid = html_escape(&r.run_id),
                wid = html_escape(&r.workflow_id),
                ver = r.workflow_version,
                ev = html_escape(&r.trigger_event_id),
                st = html_escape(&r.status),
                rs = html_escape(r.status_reason.as_deref().unwrap_or("-")),
            ));
        }
    }
    html.push_str("</tbody></table>\n</section>\n");
    html.push_str(page_tail());
    html
}

pub fn render_projects_html(
    boards: &[ProjectBoardView],
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — Projects Kanban",
        "/dashboard/projects",
        "Projects & Kanban Task Boards",
        announcement,
    );

    html.push_str("<section aria-labelledby=\"proj-create-heading\">\n<h2 id=\"proj-create-heading\">Create Project or Item</h2>\n");
    html.push_str(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/projects\" aria-label=\"Create project\">\
         <input type=\"text\" name=\"project_id\" placeholder=\"proj-id\" aria-label=\"Project ID\" required>\
         <input type=\"text\" name=\"scope\" value=\"personal\" aria-label=\"Project scope\" required>\
         <input type=\"text\" name=\"name\" placeholder=\"Project name\" aria-label=\"Project name\" required>\
         <button type=\"submit\">Create Project</button></form>\n",
    );
    html.push_str(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/projects/items\" aria-label=\"Add project item\">\
         <input type=\"text\" name=\"project_id\" placeholder=\"proj-id\" aria-label=\"Target Project ID\" required>\
         <input type=\"text\" name=\"item_id\" placeholder=\"item-id\" aria-label=\"Item ID\" required>\
         <input type=\"text\" name=\"title\" placeholder=\"Task title\" aria-label=\"Item title\" required>\
         <select name=\"lane\" aria-label=\"Initial lane\">\
           <option value=\"todo\">todo</option>\
           <option value=\"in_progress\">in_progress</option>\
           <option value=\"done\">done</option>\
         </select>\
         <button type=\"submit\">Add Item</button></form>\n",
    );
    html.push_str("</section>\n");

    if boards.is_empty() {
        html.push_str("<section><p>No project boards yet.</p></section>\n");
    } else {
        for board in boards {
            html.push_str(&format!(
                "<section aria-labelledby=\"board-{id}\">\n<h2 id=\"board-{id}\">{nm} (<code>{id}</code>, scope: {sc}, {st})</h2>\n<div class=\"grid-3\">\n",
                id = html_escape(&board.project_id),
                nm = html_escape(&board.name),
                sc = html_escape(&board.scope),
                st = html_escape(&board.status),
            ));
            for (lane_key, lane_label) in [
                ("todo", "To Do"),
                ("in_progress", "In Progress"),
                ("done", "Done"),
            ] {
                html.push_str(&format!("<div class=\"lane\"><h3>{lane_label}</h3>\n"));
                let mut count = 0usize;
                for item in board.items.iter().filter(|i| i.lane == lane_key) {
                    count += 1;
                    let next_lane = match lane_key {
                        "todo" => Some(("in_progress", "Start")),
                        "in_progress" => Some(("done", "Complete")),
                        _ => None,
                    };
                    let move_btn = if let Some((target, lbl)) = next_lane {
                        format!(
                            "<form class=\"inline\" method=\"post\" action=\"/dashboard/projects/items/move\">\
                             <input type=\"hidden\" name=\"item_id\" value=\"{iid}\">\
                             <input type=\"hidden\" name=\"new_lane\" value=\"{tg}\">\
                             <button type=\"submit\">{lbl}</button></form>",
                            iid = html_escape(&item.item_id),
                            tg = target,
                            lbl = lbl,
                        )
                    } else {
                        String::new()
                    };
                    html.push_str(&format!(
                        "<p><strong>{ti}</strong> (<code>{iid}</code>) {btn}</p>\n",
                        ti = html_escape(&item.title),
                        iid = html_escape(&item.item_id),
                        btn = move_btn,
                    ));
                }
                if count == 0 {
                    html.push_str("<p>Empty</p>\n");
                }
                html.push_str("</div>\n");
            }
            html.push_str("</div>\n</section>\n");
        }
    }

    html.push_str(page_tail());
    html
}

pub fn render_intelligence_html(
    scope: &str,
    report: &CitedResearchReport,
    sources: &[ResearchSourceSummary],
    decisions: &[DecisionJournalEntry],
    period_review: &PeriodReviewSummary,
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — Research, Decisions & Period Review",
        "/dashboard/intelligence",
        "Research Citations, Decision Journal & Period Review",
        announcement,
    );

    html.push_str("<section aria-labelledby=\"res-heading\">\n<h2 id=\"res-heading\">Ingest Research Source &amp; Cited Report</h2>\n");
    html.push_str(&format!(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/research\" aria-label=\"Ingest research source\">\
         <input type=\"text\" name=\"scope\" value=\"{sc}\" aria-label=\"Research scope\" required>\
         <input type=\"text\" name=\"url\" placeholder=\"https://example.org/spec\" aria-label=\"Source URL\" required>\
         <input type=\"text\" name=\"excerpt\" placeholder=\"Source excerpt or finding...\" aria-label=\"Source excerpt\" required>\
         <button type=\"submit\">Ingest Source</button></form>\n",
        sc = html_escape(scope),
    ));
    html.push_str("<h3>Stored Sources</h3>\n<table aria-label=\"Research sources\"><thead><tr><th>ID</th><th>Rev</th><th>URL</th><th>Excerpt</th></tr></thead><tbody>\n");
    if sources.is_empty() {
        html.push_str("<tr><td colspan=\"4\">No research sources ingested in scope.</td></tr>\n");
    } else {
        for s in sources {
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>r{rev}</td><td>{u}</td><td>{ex}</td></tr>\n",
                id = html_escape(&s.source_id),
                rev = s.revision,
                u = html_escape(&s.url),
                ex = html_escape(&s.excerpt),
            ));
        }
    }
    html.push_str("</tbody></table>\n");
    html.push_str(&format!(
        "<h3>Cited Synthesis ({} cited, {} unsupported)</h3>\n<ul>\n",
        report.cited_claims.len(),
        report.unsupported_claims.len()
    ));
    for c in &report.cited_claims {
        html.push_str(&format!(
            "<li><strong>{}</strong> — source <code>{}</code> ({})</li>\n",
            html_escape(&c.claim),
            html_escape(&c.source_id),
            html_escape(&c.source_url),
        ));
    }
    html.push_str("</ul>\n</section>\n");

    html.push_str("<section aria-labelledby=\"dec-heading\">\n<h2 id=\"dec-heading\">Append-Only Decision Journal</h2>\n");
    html.push_str(&format!(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/decisions\" aria-label=\"Record decision\">\
         <input type=\"text\" name=\"decision_id\" placeholder=\"dec-id\" aria-label=\"Decision ID\" required>\
         <input type=\"text\" name=\"scope\" value=\"{sc}\" aria-label=\"Decision scope\" required>\
         <input type=\"text\" name=\"choice\" placeholder=\"Chosen option\" aria-label=\"Choice\" required>\
         <input type=\"text\" name=\"alternatives\" placeholder=\"alt1, alt2\" aria-label=\"Alternatives\">\
         <input type=\"text\" name=\"evidence_refs\" placeholder=\"ev-1\" aria-label=\"Evidence refs\">\
         <button type=\"submit\">Record Decision</button></form>\n",
        sc = html_escape(scope),
    ));
    html.push_str("<table aria-label=\"Decision journal\"><thead><tr><th>ID</th><th>Choice</th><th>Alternatives</th><th>Evidence</th></tr></thead><tbody>\n");
    if decisions.is_empty() {
        html.push_str("<tr><td colspan=\"4\">No decisions logged in scope.</td></tr>\n");
    } else {
        for d in decisions {
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>{ch}</td><td>{al}</td><td>{ev}</td></tr>\n",
                id = html_escape(&d.decision_id),
                ch = html_escape(&d.choice),
                al = html_escape(&d.alternatives.join(", ")),
                ev = html_escape(&d.evidence_refs.join(", ")),
            ));
        }
    }
    html.push_str("</tbody></table>\n</section>\n");

    html.push_str("<section aria-labelledby=\"rev-heading\">\n<h2 id=\"rev-heading\">Source-Linked Period Review</h2>\n");
    html.push_str(&format!(
        "<p>Scope: <strong>{sc}</strong> | Completed Goals: {cg} | Open Goals: {og} | Completed Commitments: {cc} | Open Commitments: {oc}</p>\n",
        sc = html_escape(&period_review.scope),
        cg = period_review.completed_goal_ids.len(),
        og = period_review.open_goal_ids.len(),
        cc = period_review.completed_commitment_ids.len(),
        oc = period_review.open_commitment_ids.len(),
    ));
    html.push_str("</section>\n");
    html.push_str(page_tail());
    html
}
