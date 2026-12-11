//! Extended accessible HTML views (`UI-01..11`) for the full CognitiveOS v3 operator surface.
//! Every template uses strict `html_escape`, contains zero `<script>` tags (strict CSP compliance),
//! and relies solely on progressive server-rendered HTML forms.

use cognitive_contracts::ops::SystemHealthSnapshot;
use cognitive_engineering::self_rewrite::FaultCluster;
use cognitive_memory::automation::{WorkflowRunView, WorkflowVersionView};
use cognitive_memory::evolution::{
    DreamRunView, EvolutionStatusView, ExperienceEpisodeView, LearningProposalView,
};
use cognitive_memory::evolution_e3::EvolutionCandidateView;
use cognitive_memory::metacognition_store::MetacognitionDashboardSummary;
use cognitive_memory::world_model_wm3::WorldModelDashboardSummary;
use cognitive_memory::compartments::{CompartmentView, ConnectorView};
use cognitive_memory::ingestion::UniversalSearchHit;
use cognitive_memory::intelligence_d::DecisionJournalEntry;
use cognitive_memory::research_and_projects::{
    CitedResearchReport, PeriodReviewSummary, ProjectBoardView, ResearchSourceSummary,
};
use cognitive_memory::sync_assistant::NotificationView;
use cognitive_memory::world::WorldAnswer;
use cognitive_memory::RetrievedMemory;
use cognitive_memory::workspace_ui::{
    ConversationMessageView, ConversationThreadView, WorkspaceArtifactView,
};

use crate::html_escape;

use crate::shell::{page_head, page_tail, query_value};

pub fn render_search_html(
    query: &str,
    scope: &str,
    hits: &[UniversalSearchHit],
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — Universal Search",
        "/dashboard/search",
        "Search",
        announcement,
    );
    html.push_str("<section aria-labelledby=\"search-heading\">\n<h2 id=\"search-heading\">Search Memory, Goals, Inbox, Artifacts &amp; Threads</h2>\n");
    html.push_str(&format!(
        "<form class=\"stack\" method=\"get\" action=\"/dashboard/search\" aria-label=\"Universal search form\">\
         <input type=\"text\" name=\"q\" value=\"{q}\" placeholder=\"Search keyword...\" aria-label=\"Search query\" required>\
         <input type=\"text\" name=\"scope\" value=\"{sc}\" placeholder=\"personal,inbox.personal\" aria-label=\"Scope filter (comma-separated)\">\
         <button type=\"submit\">Search</button></form>\n",
        q = html_escape(query),
        sc = html_escape(scope),
    ));
    html.push_str(&format!("<p>Results ({}):</p>\n", hits.len()));
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Search results\"><thead><tr><th>Kind</th><th>ID</th><th>Scope</th><th>Snippet</th></tr></thead><tbody>\n");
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
    html.push_str("</tbody></table></div>\n</section>\n");
    html.push_str(&page_tail("/dashboard/search"));
    html
}

pub fn render_workspace_html(
    threads: &[ConversationThreadView],
    selected_thread_id: Option<&str>,
    messages: &[ConversationMessageView],
    artifacts: &[WorkspaceArtifactView],
    announcement: Option<&str>,
    chat_inference: Option<&str>,
) -> String {
    render_workspace_html_with_start(threads, selected_thread_id, messages, artifacts, announcement, chat_inference, "")
}

pub fn render_workspace_html_with_start(
    threads: &[ConversationThreadView],
    selected_thread_id: Option<&str>,
    messages: &[ConversationMessageView],
    _artifacts: &[WorkspaceArtifactView],
    announcement: Option<&str>,
    chat_inference: Option<&str>,
    start_token: &str,
) -> String {
    let path = "/dashboard/workspace";
    let mut html = page_head("Assistant · CognitiveOS", path, "Assistant", announcement);
    let selected = selected_thread_id.and_then(|id| threads.iter().find(|t| t.thread_id == id));
    let title = selected.map(|thread| thread.title.as_str()).unwrap_or("New session");
    let is_start = selected.is_none() || messages.is_empty();
    let pane_class = if is_start { "assistant-pane is-start" } else { "assistant-pane" };
    let transcript_label = if is_start { "" } else {
        " role=\"region\" aria-label=\"Conversation transcript\" tabindex=\"0\""
    };
    let model_is_ready = chat_inference.is_some();
    html.push_str(&format!(
        "<div class=\"assistant-layout\"><div class=\"assistant-subbar\">\
         <span class=\"thread-name\" title=\"{}\">{}</span>\
         <div class=\"assistant-tools\"><a href=\"/dashboard/assistant/new\" class=\"new-thread\" aria-label=\"New conversation\">{}<span>New conversation</span></a></div></div>\
         <details class=\"thread-inspector\"><summary>{}<span>History</span></summary>\
         <aside class=\"thread-side\" aria-label=\"Conversation history\"><h2>Conversations</h2>",
        html_escape(title), html_escape(title), crate::shell::icon("plus"), crate::shell::icon("panel")
    ));
    if threads.is_empty() {
        html.push_str("<p class=\"muted\">Your conversation history will appear here.</p>");
    } else {
        html.push_str("<ul>");
        for thread in threads {
            let current = if selected_thread_id == Some(thread.thread_id.as_str()) { " aria-current=\"page\"" } else { "" };
            html.push_str(&format!(
                "<li><a href=\"/dashboard/workspace?thread_id={}\"{}>{}</a></li>",
                query_value(&thread.thread_id), current, html_escape(&thread.title)
            ));
        }
        html.push_str("</ul>");
    }
    if let Some(thread) = selected {
        html.push_str(&format!("<dl class=\"thread-scope\"><dt>Current scope</dt><dd>{}</dd></dl>", html_escape(&thread.scope)));
        html.push_str("<details><summary>Start a named conversation</summary>");
        create_thread_form(&mut html);
        html.push_str("</details>");
    }
    html.push_str("<p><a href=\"/dashboard/workspace?view=artifacts\">Open artifacts</a></p>\
        <details class=\"advanced-nav\"><summary>Conversation settings</summary>\
        <form class=\"create-thread\" method=\"post\" action=\"/dashboard/threads\" aria-label=\"Create scoped thread manually\">\
        <label>Thread ID<input name=\"thread_id\" required></label>\
        <label>Scope<input name=\"scope\" value=\"personal\" required></label>\
        <label>Title<input name=\"title\" required></label>\
        <label>Model ID<input name=\"model_id\" value=\"unconfigured\" required></label>\
        <button type=\"submit\">Create scoped thread</button></form></details></aside></details>");
    html.push_str(&format!("<div class=\"{pane_class}\"><div class=\"chat-scroll\"{transcript_label}><div class=\"chat-inner\">"));
    if let Some(thread) = selected {
        let tid = html_escape(&thread.thread_id);
        if messages.is_empty() {
            let prompt = if model_is_ready { "Send a message to start this conversation." } else {
                "No model is configured. You can still write and save a private note."
            };
            assistant_intro(&mut html, prompt);
        } else {
            html.push_str("<ol class=\"thread-messages\" aria-label=\"Conversation messages\">");
            for m in messages {
                let (class, label) = match (m.role.as_str(), m.model_id.is_some()) {
                    ("owner", _) => ("owner", "You"),
                    ("assistant", true) => ("assistant", "CognitiveOS"),
                    ("assistant", false) => ("note", "Manual note"),
                    _ => ("note", "System record"),
                };
                let meta = if class == "assistant" {
                    let provider = m.model_id.as_deref().unwrap_or_default();
                    format!("<span class=\"meta mono\" title=\"{}\">local model</span>", html_escape(provider))
                } else {
                    String::new()
                };
                let heading = format!("<div class=\"message-heading\"><strong>{label}</strong>{meta}</div>");
                let (head, foot) = if class == "owner" { ("", heading.as_str()) } else { (heading.as_str(), "") };
                html.push_str(&format!(
                    "<li class=\"thread-message {class}\"><article>{head}\
                     <p class=\"message-text\">{content}</p>{foot}\
                     <details class=\"message-actions\"><summary>Message options</summary>\
                     <form method=\"post\" action=\"/dashboard/threads/branch\" aria-label=\"Branch thread from this message\">\
                     <input type=\"hidden\" name=\"thread_id\" value=\"{tid}\">\
                     <input type=\"hidden\" name=\"message_id\" value=\"{mid}\">\
                     <button type=\"submit\">Branch from this message</button></form></details></article></li>",
                    content = html_escape(&m.content), mid = html_escape(&m.message_id)
                ));
            }
            html.push_str("</ol>");
        }
        html.push_str("</div></div>");
        let (action, button, help, placeholder) = if model_is_ready {
            ("/dashboard/threads/send", "Send", "Local model", "Ask CognitiveOS, or delegate a local task…")
        } else {
            ("/dashboard/threads/message", "Save note", "Local notes only", "Write a private note…")
        };
        html.push_str(&format!(
            "<div class=\"composer-dock\"><form class=\"composer\" method=\"post\" action=\"{action}\" aria-label=\"Conversation composer\">\
             <input type=\"hidden\" name=\"thread_id\" value=\"{tid}\">\
             <input type=\"hidden\" name=\"role\" value=\"owner\">\
             <label class=\"sr-only\" for=\"assistant-input\">Message</label>\
             <textarea id=\"assistant-input\" rows=\"1\" name=\"content\" aria-describedby=\"composer-help\" placeholder=\"{placeholder}\" required></textarea>\
             <div class=\"composer-footer\"><span id=\"composer-help\" class=\"meta mono\">{help}</span>\
             <div class=\"composer-actions\"><button type=\"submit\" class=\"primary\">{button}</button></div></div></form></div>"
        ));
    } else {
        let note = if model_is_ready {
            "Ask a question, capture a commitment without invoking a model, or delegate a file task with explicit approval."
        } else {
            "No model is configured. You can still save a private note, capture a commitment, or delegate a file task."
        };
        assistant_intro(&mut html, note);
        html.push_str("</div></div>");
        if !start_token.is_empty() {
            html.push_str(&format!(
                "<div class=\"composer-dock\"><form class=\"composer\" method=\"post\" action=\"/dashboard/assistant/start\" aria-label=\"Start with a message\">\
                <input type=\"hidden\" name=\"request_token\" value=\"{}\">\
                <label class=\"sr-only\" for=\"assistant-start\">{}</label>\
                <textarea id=\"assistant-start\" rows=\"1\" name=\"content\" maxlength=\"12000\" aria-describedby=\"assistant-start-help\" placeholder=\"{}\" required></textarea>\
                <div class=\"composer-footer\"><span class=\"meta mono\">{}</span><div class=\"composer-actions\">\
                <button type=\"submit\" class=\"primary\">{}</button></div></div></form></div>",
                html_escape(start_token),
                if model_is_ready { "Message" } else { "Private note" },
                if model_is_ready { "Ask CognitiveOS, or delegate a local task…" } else { "Write a private note…" },
                if model_is_ready { "Local model" } else { "Local notes only" },
                if model_is_ready { "Send" } else { "Save note" },
            ));
        }
    }
    if is_start {
        html.push_str(&format!("<div class=\"assistant-next\"><nav class=\"start-actions\" aria-label=\"Other ways to start\">\
            <a href=\"/dashboard?view=inbox\">{}<span>Capture in Inbox</span></a>\
            <a href=\"/dashboard/tasks#compose-task\">{}<span>Convert a table to XLSX</span></a></nav>",
            crate::shell::icon("inbox"), crate::shell::icon("task")));
        if selected.is_none() {
            html.push_str("<details class=\"secondary-setup\"><summary>Name a conversation first</summary>");
            create_thread_form(&mut html);
            html.push_str("</details>");
        }
        html.push_str("</div>");
    }
    html.push_str("</div></div>");
    html.push_str(&page_tail(path));
    html
}

fn assistant_intro(html: &mut String, prompt: &str) {
    html.push_str(&format!("<div class=\"chat-start\"><span class=\"assistant-emblem\" aria-hidden=\"true\">{}</span>\
        <h2>What would you like to work on?</h2><p id=\"assistant-start-help\">{}</p></div>",
        crate::shell::icon("mark"), html_escape(prompt)));
}

fn create_thread_form(html: &mut String) {
    html.push_str("<form class=\"create-thread\" method=\"post\" action=\"/dashboard/threads/new\" aria-label=\"New conversation\">\
        <label>Conversation title<input name=\"title\" maxlength=\"120\" placeholder=\"For example, Weekly planning\" required></label>\
        <button type=\"submit\" class=\"primary\">Start conversation</button></form>");
}

pub fn render_artifacts_html(
    artifacts: &[WorkspaceArtifactView],
    workbooks: &[cognitive_memory::workbook::WorkbookListing],
    announcement: Option<&str>,
) -> String {
    use cognitive_memory::workbook::{WORKBOOK_MIME, WORKBOOK_PREFIX};
    let path = "/dashboard/workspace?view=artifacts";
    let mut html = page_head("Artifacts · CognitiveOS", path, "Artifacts", announcement);
    html.push_str("<section aria-labelledby=\"artifacts-heading\"><h2 id=\"artifacts-heading\">Saved output</h2>\
        <p class=\"muted\">Inspect drafts and download verified workbooks from completed tasks.</p><ul class=\"ledger-list\">");
    if artifacts.is_empty() {
        html.push_str("<li class=\"empty\">No saved artifacts yet. Draft an item below or open a task that produces a workbook.</li>");
    }
    for a in artifacts {
        let id = html_escape(&a.artifact_id);
        let sha = html_escape(&a.content_sha256);
        html.push_str(&format!(
            "<li class=\"ledger-row\"><div><h3>{}</h3><p class=\"meta\">{} · Version {} · {}</p></div>",
            html_escape(&a.title), html_escape(&a.scope), a.version, html_escape(&a.status),
        ));
        if a.format == WORKBOOK_MIME && a.status == "verified" && a.artifact_id.starts_with(WORKBOOK_PREFIX) {
            html.push_str(&format!(
                "<a class=\"button-link\" href=\"/dashboard/artifacts/download?id={}&amp;scope={}&amp;revision={}&amp;digest={}\">Download XLSX</a>\
                 <details class=\"artifact-details\"><summary>Workbook details</summary>\
                 <p class=\"meta\">Workbook SHA-256: <code>{sha}</code></p>",
                query_value(&a.artifact_id), query_value(&a.scope), a.version, query_value(&a.content_sha256)
            ));
            if let Some(book) = workbooks.iter().find(|w| w.artifact_id == a.artifact_id) {
                html.push_str(&format!(
                    "<p class=\"meta\">{} bytes · {} independently checked cells</p>\
                     <p class=\"meta\">Skill: {} · Verifier: {}</p><p class=\"meta\">Source SHA-256: <code>{}</code></p>\
                     <p class=\"meta\">Recipe SHA-256: <code>{}</code></p>",
                    book.byte_len, book.verified_cells, html_escape(&book.skill_version),
                    html_escape(&book.verifier), html_escape(&book.source_sha256), html_escape(&book.recipe_sha256),
                ));
            }
            html.push_str("</details>");
        } else {
            if a.status != "verified" && a.format != WORKBOOK_MIME {
                html.push_str(&format!(
                    "<form method=\"post\" action=\"/dashboard/artifacts/verify\">\
                     <input type=\"hidden\" name=\"artifact_id\" value=\"{id}\">\
                     <input type=\"hidden\" name=\"expected_sha256\" value=\"{sha}\">\
                     <button type=\"submit\">Verify digest</button></form>",
                ));
            }
            if a.format != WORKBOOK_MIME {
                let preview: String = a.content.chars().take(8000).collect();
                html.push_str(&format!(
                    "<details class=\"artifact-details\"><summary>Preview &amp; provenance</summary>\
                     <pre class=\"artifact-preview\">{}</pre><p class=\"meta\">SHA-256: <code>{sha}</code></p></details>",
                    html_escape(&preview)
                ));
            }
        }
        html.push_str("</li>");
    }
    html.push_str("</ul></section><section><h2>Save a text draft</h2>\
        <form class=\"composer\" method=\"post\" action=\"/dashboard/artifacts\" aria-label=\"Save workspace artifact\">\
        <div class=\"stack\"><label>Artifact ID <input name=\"artifact_id\" required></label>\
        <label>Title <input name=\"title\" required></label>\
        <label>Scope <input name=\"scope\" value=\"personal\" required></label></div>\
        <input type=\"hidden\" name=\"format\" value=\"markdown\">\
        <label for=\"artifact-content\">Draft content</label><textarea id=\"artifact-content\" name=\"content\" required></textarea>\
        <button type=\"submit\" class=\"primary\">Save draft</button></form></section>");
    html.push_str(&page_tail(path));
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
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Compartments table\"><thead><tr><th>ID</th><th>Name</th><th>Kind</th><th>Scope</th></tr></thead><tbody>\n");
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
    html.push_str("</tbody></table></div>\n</section>\n");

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
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Connectors table\"><thead><tr><th>ID</th><th>Kind</th><th>Scopes</th><th>State</th><th>Last Health</th><th>Actions</th></tr></thead><tbody>\n");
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
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str("<section aria-labelledby=\"notif-heading\">\n<h2 id=\"notif-heading\">Recent Notifications</h2>\n");
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Notifications\"><thead><tr><th>ID</th><th>Scope</th><th>Title</th><th>Status</th></tr></thead><tbody>\n");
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
    html.push_str("</tbody></table></div>\n</section>\n");
    html.push_str(&page_tail("/dashboard/connectors"));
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
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Workflow versions\"><thead><tr><th>Workflow</th><th>Version</th><th>Status</th><th>Tested</th><th>Graph &amp; Actions</th></tr></thead><tbody>\n");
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
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str("<section aria-labelledby=\"wf-runs-heading\">\n<h2 id=\"wf-runs-heading\">Workflow Runs</h2>\n");
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Workflow runs\"><thead><tr><th>Run ID</th><th>Workflow (v)</th><th>Trigger Event</th><th>Status</th><th>Reason</th></tr></thead><tbody>\n");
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
    html.push_str("</tbody></table></div>\n</section>\n");
    html.push_str(&page_tail("/dashboard/workflows"));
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

    html.push_str(&page_tail("/dashboard/projects"));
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
    html.push_str("<h3>Stored Sources</h3>\n<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Research sources\"><thead><tr><th>ID</th><th>Rev</th><th>URL</th><th>Excerpt</th></tr></thead><tbody>\n");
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
    html.push_str("</tbody></table></div>\n");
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
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Decision journal\"><thead><tr><th>ID</th><th>Choice</th><th>Alternatives</th><th>Evidence</th></tr></thead><tbody>\n");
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
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str("<section aria-labelledby=\"rev-heading\">\n<h2 id=\"rev-heading\">Source-Linked Period Review</h2>\n");
    html.push_str(&format!(
        "<form method=\"get\" action=\"/dashboard/intelligence\">\
         <input type=\"hidden\" name=\"scope\" value=\"{scope}\">\
         <input type=\"hidden\" name=\"topic\" value=\"{topic}\">\
         <label>Period <select name=\"period\">\
         <option value=\"weekly\"{week}>This week</option>\
         <option value=\"monthly\"{month}>This month</option></select></label>\
         <label>Time zone (IANA) <input name=\"timezone\" value=\"{zone}\" required></label>\
         <button type=\"submit\">Update review</button></form>\n\
         <p>{start} to {end} (end date excluded), {zone}. Unresolved overdue commitments carry forward.</p>\n",
        scope = html_escape(&period_review.scope),
        topic = html_escape(&report.topic),
        week = if period_review.period == "weekly" { " selected" } else { "" },
        month = if period_review.period == "monthly" { " selected" } else { "" },
        zone = html_escape(&period_review.timezone),
        start = html_escape(&period_review.start_local_date),
        end = html_escape(&period_review.end_local_date_exclusive),
    ));
    for (label, ids) in [
        ("Overdue commitments", &period_review.overdue_commitment_ids),
        ("Upcoming commitments", &period_review.upcoming_commitment_ids),
        ("Undated commitments added this period", &period_review.undated_commitment_ids),
        ("Completed commitments", &period_review.completed_commitment_ids),
        ("Completed goals", &period_review.completed_goal_ids),
        ("Open goals added this period", &period_review.open_goal_ids),
    ] {
        html.push_str(&format!("<h3>{label} ({})</h3>\n", ids.len()));
        if !ids.is_empty() {
            html.push_str("<ul>\n");
            for id in ids {
                html.push_str(&format!("<li><code>{}</code></li>\n", html_escape(id)));
            }
            html.push_str("</ul>\n");
        }
    }
    html.push_str("</section>\n");
    html.push_str(&page_tail("/dashboard/intelligence"));
    html
}

/// Summary row for a locked model entry in `models.lock` displayed in Model Lab.
#[derive(Debug, Clone)]
pub struct ModelLabEntry {
    pub id: String,
    pub tier: String,
    pub target_node: String,
    pub format: String,
    pub size_mib: u64,
    pub default_context_tokens: u64,
    pub status: String,
}

/// Summary row for a standardized benchmark JSONL record (`evals/results/*.jsonl`).
#[derive(Debug, Clone)]
pub struct EvalRecordSummary {
    pub run_id: String,
    pub model_id: String,
    pub runtime: String,
    pub task_suite: String,
    pub passed: u64,
    pub total: u64,
    pub decode_tok_s: Option<f64>,
    pub peak_vram_mib: Option<f64>,
    pub oom_events: u64,
}

/// Summary row for a Raspberry Pi soak telemetry sample (`var/pi-soak.jsonl`).
#[derive(Debug, Clone)]
pub struct SoakSampleSummary {
    pub timestamp_utc: String,
    pub controller_active: String,
    pub mem_avail_mib: String,
    pub throttled: String,
    pub temp_c: String,
}

/// Renders the Model Lab view (`/dashboard/models`): locked inventory from `models.lock`
/// plus measured benchmark runs from `evals/results/baseline-2026-12-09.jsonl`.
pub fn render_models_html(
    models: &[ModelLabEntry],
    evals: &[EvalRecordSummary],
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — Model Lab",
        "/dashboard/models",
        "Model Lab & Inference Benchmarks",
        announcement,
    );

    html.push_str("<section aria-labelledby=\"ml-summary\">\n<h2 id=\"ml-summary\">Hardware-Measured Summary (RTX 4050 6 GiB)</h2>\n");
    html.push_str("<div class=\"kpi-grid\">\n");
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Locked Models</div><div class=\"kpi-val\">{}</div></div>\n",
        models.len()
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Recorded Eval Runs</div><div class=\"kpi-val\">{}</div></div>\n",
        evals.len()
    ));
    html.push_str("<div class=\"kpi-card\"><div class=\"kpi-label\">Recommended Unattended Default</div><div class=\"kpi-val\">9B PTQ1_0 (Vulkan1)</div></div>\n");
    html.push_str("<div class=\"kpi-card\"><div class=\"kpi-label\">Always-On Fallback</div><div class=\"kpi-val\">4B CPU (0 MiB VRAM)</div></div>\n");
    html.push_str("</div>\n");
    html.push_str("<p class=\"muted\">Unmeasured metrics are rendered as <code>n/a</code> (stored as <code>null</code> in JSONL). Switching live inference servers remains an explicit owner-approved operation.</p>\n");
    html.push_str("</section>\n");

    html.push_str("<section aria-labelledby=\"ml-evals\">\n<h2 id=\"ml-evals\">Benchmark Runs (evals/results)</h2>\n");
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Benchmark runs\"><thead><tr><th>Run ID</th><th>Model</th><th>Runtime</th><th>Suite</th><th>Pass</th><th>Decode tok/s</th><th>Peak VRAM</th><th>OOM</th></tr></thead><tbody>\n");
    if evals.is_empty() {
        html.push_str("<tr><td colspan=\"8\">No benchmark JSONL records loaded yet. Run <code>just eval</code> to populate <code>evals/results/baseline-2026-12-09.jsonl</code>.</td></tr>\n");
    } else {
        for e in evals {
            let tok = e
                .decode_tok_s
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "n/a".into());
            let vram = e
                .peak_vram_mib
                .map(|v| format!("{v:.0} MiB"))
                .unwrap_or_else(|| "n/a".into());
            let oom_pill = if e.oom_events == 0 {
                "<span class=\"pill-ok\">0</span>".to_string()
            } else {
                format!("<span class=\"pill-err\">{}</span>", e.oom_events)
            };
            html.push_str(&format!(
                "<tr><td><code>{rid}</code></td><td>{m}</td><td>{rt}</td><td>{su}</td><td>{p}/{t}</td><td>{tok}</td><td>{vram}</td><td>{oom}</td></tr>\n",
                rid = html_escape(&e.run_id),
                m = html_escape(&e.model_id),
                rt = html_escape(&e.runtime),
                su = html_escape(&e.task_suite),
                p = e.passed,
                t = e.total,
                tok = html_escape(&tok),
                vram = html_escape(&vram),
                oom = oom_pill,
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str("<section aria-labelledby=\"ml-lock\">\n<h2 id=\"ml-lock\">Locked Model Inventory (models.lock)</h2>\n");
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Locked models\"><thead><tr><th>ID</th><th>Tier</th><th>Target Node</th><th>Format</th><th>Size (MiB)</th><th>Ctx</th><th>Status</th></tr></thead><tbody>\n");
    if models.is_empty() {
        html.push_str("<tr><td colspan=\"7\">No <code>models.lock</code> entries found in working directory.</td></tr>\n");
    } else {
        for m in models {
            let pill_cls = if m.status.contains("primary") || m.status.contains("verified") {
                "pill-ok"
            } else if m.status.contains("untested") {
                "pill-warn"
            } else {
                "pill-info"
            };
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>{ti}</td><td>{no}</td><td>{fm}</td><td>{sz}</td><td>{cx}</td><td><span class=\"{pc}\">{st}</span></td></tr>\n",
                id = html_escape(&m.id),
                ti = html_escape(&m.tier),
                no = html_escape(&m.target_node),
                fm = html_escape(&m.format),
                sz = m.size_mib,
                cx = m.default_context_tokens,
                pc = pill_cls,
                st = html_escape(&m.status),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");
    html.push_str(&page_tail("/dashboard/models"));
    html
}

/// Renders the System Observatory view (`/dashboard/observatory`): live node health,
/// backup/restore posture, SSE endpoint metadata, and Raspberry Pi soak telemetry tail.
pub fn render_observatory_html(
    health: &SystemHealthSnapshot,
    review_count: usize,
    soak_samples: &[SoakSampleSummary],
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — System Observatory",
        "/dashboard/observatory",
        "System Observatory & Live Telemetry",
        announcement,
    );

    let posture = if health.global_pause_active {
        "<span class=\"pill-warn\">GLOBAL PAUSE</span>"
    } else {
        "<span class=\"pill-ok\">ACTIVE</span>"
    };

    html.push_str("<section aria-labelledby=\"obs-kpi\">\n<h2 id=\"obs-kpi\">Controller Posture</h2>\n");
    html.push_str("<div class=\"kpi-grid\">\n");
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Execution Policy</div><div class=\"kpi-val\">{}</div></div>\n",
        posture
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Schema / Protocol</div><div class=\"kpi-val\">v{} / v{}</div></div>\n",
        health.schema_version, health.controller_protocol_version
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Needs Review</div><div class=\"kpi-val\">{}</div></div>\n",
        review_count
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Soak Samples Loaded</div><div class=\"kpi-val\">{}</div></div>\n",
        soak_samples.len()
    ));
    html.push_str("</div>\n");
    html.push_str("<p class=\"muted\">Authenticated Server-Sent Events stream: <code>GET /v1/events/stream</code> (supports <code>Last-Event-ID</code>).</p>\n");
    html.push_str("</section>\n");

    html.push_str("<section aria-labelledby=\"obs-nodes\">\n<h2 id=\"obs-nodes\">Cluster Nodes</h2>\n");
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Cluster node health\"><thead><tr><th>Node</th><th>Role</th><th>Reachable</th><th>Protocol</th><th>Free Storage (B)</th><th>Sampled At</th><th>Status</th></tr></thead><tbody>\n");
    if health.nodes.is_empty() {
        html.push_str("<tr><td colspan=\"7\">No nodes registered yet.</td></tr>\n");
    } else {
        for n in &health.nodes {
            let reach_pill = if n.reachable {
                "<span class=\"pill-ok\">online</span>"
            } else {
                "<span class=\"pill-err\">offline</span>"
            };
            let note = n
                .compatibility_reason
                .as_deref()
                .or(n.suspended_reason.as_deref())
                .unwrap_or("healthy");
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>{role}</td><td>{reach}</td><td>v{proto}</td><td>{free}</td><td>{samp}</td><td>{note}</td></tr>\n",
                id = html_escape(&n.node_id),
                role = html_escape(&n.role),
                reach = reach_pill,
                proto = n.active_protocol_version,
                free = n.free_storage_bytes,
                samp = n.sampled_at_ms,
                note = html_escape(note),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str("<section aria-labelledby=\"obs-soak\">\n<h2 id=\"obs-soak\">Raspberry Pi 24-Hour Soak Tail (var/pi-soak.jsonl)</h2>\n");
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Recent Pi soak samples\"><thead><tr><th>Timestamp (UTC)</th><th>Controller</th><th>Avail RAM (MiB)</th><th>Throttled</th><th>Temp (C)</th></tr></thead><tbody>\n");
    if soak_samples.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No local <code>var/pi-soak.jsonl</code> samples present in this deployment directory.</td></tr>\n");
    } else {
        for s in soak_samples {
            let ctl_pill = if s.controller_active == "active" {
                "<span class=\"pill-ok\">active</span>".to_string()
            } else {
                format!("<span class=\"pill-err\">{}</span>", html_escape(&s.controller_active))
            };
            html.push_str(&format!(
                "<tr><td><code>{ts}</code></td><td>{ctl}</td><td>{mem}</td><td><code>{thr}</code></td><td>{tmp}</td></tr>\n",
                ts = html_escape(&s.timestamp_utc),
                ctl = ctl_pill,
                mem = html_escape(&s.mem_avail_mib),
                thr = html_escape(&s.throttled),
                tmp = html_escape(&s.temp_c),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");
    html.push_str(&page_tail("/dashboard/observatory"));
    html
}

/// Renders the Evolution Center (`/dashboard/evolution`, Section 14):
/// Governor posture, independent experiment pause, Experience Reservoir, Dream Journal,
/// and actionable Learning Proposals with optimistic version locking (`EVO-T33`).
pub fn render_evolution_html(
    status: &EvolutionStatusView,
    episodes: &[ExperienceEpisodeView],
    dreams: &[DreamRunView],
    proposals: &[LearningProposalView],
    candidates: &[EvolutionCandidateView],
    faults: &[FaultCluster],
    metacognition: &MetacognitionDashboardSummary,
    world_model: &WorldModelDashboardSummary,
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — Evolution Center",
        "/dashboard/evolution",
        "Evolution Center & Dream Journal",
        announcement,
    );

    let posture = if status.global_pause_active {
        "<span class=\"pill-err\">GLOBAL PAUSE OVERRIDE</span>"
    } else if status.evolution_paused {
        "<span class=\"pill-warn\">EXPERIMENTS PAUSED</span>"
    } else {
        "<span class=\"pill-ok\">OPT-IN ACTIVE</span>"
    };

    html.push_str("<section aria-labelledby=\"evo-gov\">\n<h2 id=\"evo-gov\">Evolution Governor &amp; Budget</h2>\n");
    html.push_str("<div class=\"kpi-grid\">\n");
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Governor Posture</div><div class=\"kpi-val\">{posture}</div></div>\n"
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Token Budget Used</div><div class=\"kpi-val\">{} / {}</div></div>\n",
        status.tokens_used_total, status.daily_token_budget
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Episodes / Dreams</div><div class=\"kpi-val\">{} / {}</div></div>\n",
        status.episodes_count, status.dream_runs_count
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Pending Proposals</div><div class=\"kpi-val\">{}</div></div>\n",
        status.pending_proposals_count
    ));
    html.push_str("</div>\n");

    let toggle_action = if status.evolution_paused {
        ("false", "Enable Opt-In Experiments")
    } else {
        ("true", "Pause Experiments")
    };
    html.push_str(&format!(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/evolution/pause\" aria-label=\"Toggle evolution pause\">\
         <input type=\"hidden\" name=\"paused\" value=\"{val}\">\
         <input type=\"text\" name=\"reason\" placeholder=\"Reason (optional)\" aria-label=\"Pause reason\">\
         <button type=\"submit\">{lbl}</button></form>\n",
        val = toggle_action.0,
        lbl = toggle_action.1
    ));
    html.push_str("</section>\n");

    html.push_str("<section aria-labelledby=\"evo-props\">\n<h2 id=\"evo-props\">Learning Proposals (Owner Review Required)</h2>\n");
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Learning proposals\"><thead><tr><th>Proposal</th><th>Scope</th><th>Claim</th><th>Citations</th><th>Status</th><th>Actions</th></tr></thead><tbody>\n");
    if proposals.is_empty() {
        html.push_str("<tr><td colspan=\"6\">No learning proposals generated yet.</td></tr>\n");
    } else {
        for p in proposals {
            let pill = match p.status.as_str() {
                "approved" => "<span class=\"pill-ok\">approved</span>",
                "rejected" | "invalidated" => "<span class=\"pill-err\">closed</span>",
                _ => "<span class=\"pill-warn\">requires_review</span>",
            };
            let actions = if p.status == "requires_review" {
                format!(
                    "<form class=\"inline\" method=\"post\" action=\"/dashboard/evolution/proposals/decide\">\
                     <input type=\"hidden\" name=\"proposal_id\" value=\"{id}\">\
                     <input type=\"hidden\" name=\"expected_version\" value=\"{ver}\">\
                     <input type=\"hidden\" name=\"choice\" value=\"approve\">\
                     <button type=\"submit\">Approve</button></form>\
                     <form class=\"inline\" method=\"post\" action=\"/dashboard/evolution/proposals/decide\">\
                     <input type=\"hidden\" name=\"proposal_id\" value=\"{id}\">\
                     <input type=\"hidden\" name=\"expected_version\" value=\"{ver}\">\
                     <input type=\"hidden\" name=\"choice\" value=\"reject\">\
                     <button type=\"submit\">Reject</button></form>",
                    id = html_escape(&p.proposal_id),
                    ver = p.version
                )
            } else {
                html_escape(&p.status)
            };
            html.push_str(&format!(
                "<tr><td><code>{id}</code> (v{ver})</td><td>{sc}</td><td>{cl}</td><td><code>{refs}</code></td><td>{pill}</td><td>{act}</td></tr>\n",
                id = html_escape(&p.proposal_id),
                ver = p.version,
                sc = html_escape(&p.scope),
                cl = html_escape(&p.claim),
                refs = html_escape(&p.source_refs.join(", ")),
                act = actions
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str("<section aria-labelledby=\"evo-dreams\">\n<h2 id=\"evo-dreams\">Dream Journal</h2>\n");
    // DOT-QA-004: while experiments (or the whole system) are paused, dream actions
    // are disabled in place with the policy reason, so a click can never navigate
    // away to a raw JSON denial — and no dream run starts while paused.
    let dreams_disabled = status.evolution_paused || status.global_pause_active;
    let disabled_attr = if dreams_disabled {
        " disabled aria-disabled=\"true\""
    } else {
        ""
    };
    if status.global_pause_active {
        html.push_str("<p class=\"pill-err\">Dream runs disabled: global pause is active. No dream runs while paused.</p>\n");
    } else if status.evolution_paused {
        html.push_str("<p class=\"pill-warn\">Dream runs disabled: experiments are paused. Enable opt-in experiments to run dreams. No dream runs while paused.</p>\n");
    }
    html.push_str(&format!(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/evolution/dreams/consolidate\" aria-label=\"Run consolidation dream\">\
         <input type=\"text\" name=\"scope\" value=\"personal\" aria-label=\"Consolidation scope\" required>\
         <button type=\"submit\"{dis}>Run Consolidation (DRM-03)</button></form>\n\
         <form class=\"stack\" method=\"post\" action=\"/dashboard/evolution/dreams/compact\" aria-label=\"Run forgetting compaction dream\">\
         <input type=\"text\" name=\"scope\" value=\"personal\" aria-label=\"Compaction scope\" required>\
         <input type=\"number\" name=\"max_age_ms\" value=\"604800000\" aria-label=\"Max age ms\" required>\
         <button type=\"submit\"{dis}>Run Compaction (DRM-11)</button></form>\n",
        dis = disabled_attr,
    ));
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Dream runs\"><thead><tr><th>Run ID</th><th>Kind</th><th>Scope</th><th>Status</th><th>Tokens</th><th>Summary</th></tr></thead><tbody>\n");
    if dreams.is_empty() {
        html.push_str("<tr><td colspan=\"6\">No dream cycles executed yet.</td></tr>\n");
    } else {
        for d in dreams {
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>{k}</td><td>{sc}</td><td>{st}</td><td>{tu}/{bt}</td><td>{sm}</td></tr>\n",
                id = html_escape(&d.run_id),
                k = html_escape(&d.kind),
                sc = html_escape(&d.scope),
                st = html_escape(&d.status),
                tu = d.tokens_used,
                bt = d.budget_tokens,
                sm = html_escape(&d.summary)
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str(&format!(
        "<section aria-labelledby=\"evo-eps\">\n<h2 id=\"evo-eps\">Experience Reservoir ({} Active)</h2>\n",
        episodes.len()
    ));
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Experience episodes\"><thead><tr><th>Episode</th><th>Scope</th><th>Outcome</th><th>Summary</th></tr></thead><tbody>\n");
    if episodes.is_empty() {
        html.push_str("<tr><td colspan=\"4\">No experience episodes captured yet.</td></tr>\n");
    } else {
        for e in episodes {
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>{sc}</td><td>{oc}</td><td>{sm}</td></tr>\n",
                id = html_escape(&e.episode_id),
                sc = html_escape(&e.scope),
                oc = html_escape(&e.outcome_class),
                sm = html_escape(&e.summary)
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str(&format!(
        "<section aria-labelledby=\"evo-cands\">\n<h2 id=\"evo-cands\">Prompt &amp; Skill Candidates ({})</h2>\n",
        candidates.len()
    ));
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Prompt and skill candidates\"><thead><tr><th>Candidate</th><th>Kind</th><th>Scope / Name</th><th>Version</th><th>Digest</th><th>Status</th></tr></thead><tbody>\n");
    if candidates.is_empty() {
        html.push_str("<tr><td colspan=\"6\">No versioned prompt or skill candidates registered yet.</td></tr>\n");
    } else {
        for c in candidates {
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>{k}</td><td>{sc} / {nm}</td><td>v{ver}</td><td><code>{dig}</code></td><td>{st}</td></tr>\n",
                id = html_escape(&c.candidate_id),
                k = html_escape(&c.kind),
                sc = html_escape(&c.scope),
                nm = html_escape(&c.name),
                ver = c.version,
                dig = html_escape(&c.artifact_digest_sha256[..16.min(c.artifact_digest_sha256.len())]),
                st = html_escape(&c.status)
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str(&format!(
        "<section aria-labelledby=\"evo-faults\">\n<h2 id=\"evo-faults\">Runtime Fault Clusters ({})</h2>\n",
        faults.len()
    ));
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Runtime fault clusters\"><thead><tr><th>Signature</th><th>Component</th><th>Error Class</th><th>Count</th><th>Recommended Action</th></tr></thead><tbody>\n");
    if faults.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No runtime fault clusters observed.</td></tr>\n");
    } else {
        for f in faults {
            html.push_str(&format!(
                "<tr><td><code>{sig}</code></td><td>{comp}</td><td>{ec}</td><td>{cnt}</td><td><code>{act:?}</code></td></tr>\n",
                sig = html_escape(&f.signature_id),
                comp = html_escape(&f.component),
                ec = html_escape(&f.error_class),
                cnt = f.count,
                act = f.recommended_action
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    let brier_str = metacognition
        .audit
        .brier_score
        .map(|b| format!("{b:.4}"))
        .unwrap_or_else(|| "n/a".into());
    html.push_str("<section aria-labelledby=\"evo-metacog\">\n<h2 id=\"evo-metacog\">Metacognition Center (Empirical Calibration &amp; Strategy Control)</h2>\n");
    html.push_str("<div class=\"kpi-grid\">\n");
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Verified Accuracy (n={})</div><div class=\"kpi-val\">{:.1}%</div></div>\n",
        metacognition.audit.total_records,
        metacognition.audit.overall_accuracy * 100.0
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Empirical Brier Score</div><div class=\"kpi-val\">{brier_str}</div></div>\n"
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Mean Tokens / Task</div><div class=\"kpi-val\">{:.1}</div></div>\n",
        metacognition.audit.mean_tokens_per_task
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Harmful Revisions Blocked / Strategies (Act/Rej)</div><div class=\"kpi-val\">{} / {}-{}</div></div>\n",
        metacognition.audit.harmful_revisions_blocked,
        metacognition.audit.active_strategies,
        metacognition.audit.rejected_strategies
    ));
    html.push_str("</div>\n");

    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Evaluated cognitive strategies\"><thead><tr><th>Strategy</th><th>Category</th><th>Baseline vs Candidate Acc</th><th>Tokens (Base vs Cand)</th><th>Verdict</th><th>Status</th></tr></thead><tbody>\n");
    if metacognition.strategy_evals.is_empty() {
        html.push_str("<tr><td colspan=\"6\">No cognitive strategies independently evaluated yet.</td></tr>\n");
    } else {
        for s in &metacognition.strategy_evals {
            html.push_str(&format!(
                "<tr><td><code>{nm}</code> v{ver}</td><td>{cat}</td><td>{ba:.1}% &rarr; {ca:.1}%</td><td>{bt:.1} &rarr; {ct:.1}</td><td>{vd}</td><td>{st}</td></tr>\n",
                nm = html_escape(&s.strategy_name),
                ver = s.version,
                cat = html_escape(&s.task_category),
                ba = s.baseline_success_rate * 100.0,
                ca = s.candidate_success_rate * 100.0,
                bt = s.baseline_mean_tokens,
                ct = s.candidate_mean_tokens,
                vd = html_escape(&s.verdict),
                st = html_escape(&s.status),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n");

    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Recent metacognitive outcomes\"><thead><tr><th>Task</th><th>Model</th><th>Strategy</th><th>Conf</th><th>Verified</th><th>Tokens</th><th>Revision</th></tr></thead><tbody>\n");
    if metacognition.recent_records.is_empty() {
        html.push_str("<tr><td colspan=\"7\">No metacognitive execution records persisted yet.</td></tr>\n");
    } else {
        for r in &metacognition.recent_records {
            html.push_str(&format!(
                "<tr><td><code>{tid}</code></td><td>{mdl}</td><td>{strg}</td><td>{conf:.2}</td><td>{ok}</td><td>{tok}</td><td>{rev}</td></tr>\n",
                tid = html_escape(&r.task_id),
                mdl = html_escape(&r.model_id),
                strg = html_escape(&r.strategy),
                conf = r.predicted_confidence,
                ok = if r.verified_correct { "yes" } else { "no" },
                tok = r.tokens_used,
                rev = html_escape(&r.revision_outcome),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str("<section aria-labelledby=\"evo-wm\">\n<h2 id=\"evo-wm\">Dynamic World Model &amp; Causal Hypotheses</h2>\n");
    html.push_str("<div class=\"kpi-grid\">\n");
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Active Facts / Planned / Contradicted</div><div class=\"kpi-val\">{} / {} / {}</div></div>\n",
        world_model.total_active_observations,
        world_model.planned_changes_count,
        world_model.contradicted_count
    ));
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">Causal Hypotheses (Verified / Total)</div><div class=\"kpi-val\">{} / {}</div></div>\n",
        world_model.verified_causal_count,
        world_model.causal_hypotheses_count
    ));
    html.push_str("</div>\n");

    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"World model observations\"><thead><tr><th>Entity</th><th>Attribute</th><th>Value</th><th>State</th><th>Source</th></tr></thead><tbody>\n");
    if world_model.recent_observations.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No temporal world-model observations recorded yet.</td></tr>\n");
    } else {
        for o in &world_model.recent_observations {
            html.push_str(&format!(
                "<tr><td><code>{ek}:{eid}</code></td><td>{attr}</td><td><code>{val}</code></td><td>{st}</td><td><code>{src}</code></td></tr>\n",
                ek = html_escape(&o.entity_kind),
                eid = html_escape(&o.entity_id),
                attr = html_escape(&o.attribute),
                val = html_escape(&o.value_json),
                st = html_escape(&o.evidence_state),
                src = html_escape(&o.source_ref),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n");

    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Causal hypotheses\"><thead><tr><th>Cause</th><th>Effect</th><th>Strength</th><th>Status</th><th>Intervention</th></tr></thead><tbody>\n");
    if world_model.causal_hypotheses.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No causal hypotheses recorded yet.</td></tr>\n");
    } else {
        for c in &world_model.causal_hypotheses {
            html.push_str(&format!(
                "<tr><td>{ca}</td><td>{ef}</td><td><code>{strn}</code></td><td>{st}</td><td><code>{iv}</code></td></tr>\n",
                ca = html_escape(&c.cause_desc),
                ef = html_escape(&c.effect_desc),
                strn = html_escape(&c.relation_strength),
                st = html_escape(&c.status),
                iv = html_escape(c.intervention_evidence_ref.as_deref().unwrap_or("none")),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str("<section aria-labelledby=\"evo-obsidian\">\n<h2 id=\"evo-obsidian\">Obsidian Knowledge Bridge (Optional, SQLite-Authoritative)</h2>\n");
    html.push_str("<div class=\"kpi-grid\">\n");
    html.push_str("<div class=\"kpi-card\"><div class=\"kpi-label\">Source of Truth</div><div class=\"kpi-val\"><span class=\"pill-ok\">SQLite Authoritative</span></div></div>\n");
    html.push_str("<div class=\"kpi-card\"><div class=\"kpi-label\">Vault Layout</div><div class=\"kpi-val\">16 Folders (Local-Only)</div></div>\n");
    html.push_str("<div class=\"kpi-card\"><div class=\"kpi-label\">Import Policy</div><div class=\"kpi-val\"><span class=\"pill-info\">Review Proposals Only</span></div></div>\n");
    html.push_str("</div>\n");
    html.push_str("<p class=\"muted\">Optional local-only Markdown bridge across the 16-folder layout (<code>00-Inbox</code> through <code>15-Archive</code>). Exports use deterministic YAML frontmatter with secret redaction and conflict protection; owner edits scanned from the vault emit reviewable proposals and are never auto-applied.</p>\n");
    html.push_str("<pre class=\"mono\">cogctl obsidian export --db ./var/controller/cognitive.db --vault ./var/obsidian-vault --scope personal\ncogctl obsidian import --vault ./var/obsidian-vault</pre>\n");
    html.push_str("</section>\n");

    let skill_candidate_count = candidates.iter().filter(|c| c.kind == "skill").count();
    html.push_str("<section id=\"evo-asda\" aria-labelledby=\"evo-asda-title\">\n<h2 id=\"evo-asda-title\">Skill Acquisition Center (ASDA)</h2>\n");
    html.push_str("<div class=\"kpi-grid\">\n");
    html.push_str("<div class=\"kpi-card\"><div class=\"kpi-label\">Lifecycle Pipeline</div><div class=\"kpi-val\"><code>Discovered &rarr; Quarantined &rarr; Verified &rarr; Authorized &rarr; Active</code></div></div>\n");
    html.push_str("<div class=\"kpi-card\"><div class=\"kpi-label\">Authorization-Gap Policy</div><div class=\"kpi-val\"><span class=\"pill-err\">DENIED (Never Triggers Research)</span></div></div>\n");
    html.push_str(&format!(
        "<div class=\"kpi-card\"><div class=\"kpi-label\">LLM-Independent Skill Tracking</div><div class=\"kpi-val\"><span class=\"pill-ok\">0-Token Preferred</span> ({skill_candidate_count} tracked)</div></div>\n"
    ));
    html.push_str("</div>\n");
    html.push_str("<p class=\"muted\">Autonomous capability-gap detection checks active skills, builtin tools, classical models, GOAP actions, and symbolic predicates before allowing bounded allowlisted HTTP/API research. Missing permissions are classified as <code>authorization</code> gaps and denied from research; quarantined candidates never execute automatically and require independent verification plus exact SHA-256 digest authorization before activation.</p>\n");
    html.push_str("</section>\n");

    html.push_str(&page_tail("/dashboard/evolution"));
    html
}
/// Owner-facing memory inspection, correction and deletion (`UI-10`, DOT-QA-006).
/// Shows every source record behind a lookup with provenance, flags conflicting
/// statements instead of silently picking one, and offers a reviewable correction
/// (new fact superseding a chosen source) and deletion (tombstone-tracked).
pub fn render_memory_html(
    scope: &str,
    subject: &str,
    relation: &str,
    answer: Option<&WorldAnswer>,
    search_query: &str,
    search_scope: &str,
    search_results: &[RetrievedMemory],
    announcement: Option<&str>,
) -> String {
    let mut html = page_head(
        "CognitiveOS v3 — Memory Inspection & Correction",
        "/dashboard/memory",
        "Memory Inspection & Correction",
        announcement,
    );

    html.push_str("<section aria-labelledby=\"memory-lookup\">\n<h2 id=\"memory-lookup\">Inspect a Fact (with Provenance)</h2>\n");
    html.push_str(&format!(
        "<form class=\"stack\" method=\"get\" action=\"/dashboard/memory\" aria-label=\"Look up a memory fact\">\
         <input type=\"text\" name=\"scope\" value=\"{sc}\" aria-label=\"Scope\" required>\
         <input type=\"text\" name=\"subject\" value=\"{su}\" placeholder=\"subject\" aria-label=\"Subject\" required>\
         <input type=\"text\" name=\"relation\" value=\"{re}\" placeholder=\"relation\" aria-label=\"Relation\" required>\
         <button type=\"submit\">Look Up</button></form>\n",
        sc = html_escape(scope),
        su = html_escape(subject),
        re = html_escape(relation),
    ));
    if let Some(ans) = answer {
        if ans.claims.len() > 1 {
            html.push_str(&format!(
                "<p class=\"pill-warn\" role=\"alert\">Conflicting sources: {} distinct statements for {} / {} in scope {}. Consolidation abstains — no single answer. Correct one source below to resolve it.</p>\n",
                ans.claims.len(),
                html_escape(subject),
                html_escape(relation),
                html_escape(scope),
            ));
        } else if let Some(resolved) = &ans.answer {
            html.push_str(&format!(
                "<p><span class=\"pill-ok\">Agreed answer</span> {}</p>\n",
                html_escape(resolved)
            ));
        } else if ans.claims.is_empty() {
            html.push_str("<p class=\"muted\">No current source records for this subject / relation in this scope.</p>\n");
        }
        if ans.truncated {
            html.push_str("<p class=\"pill-warn\">Source list truncated at 64 records.</p>\n");
        }
        html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Source records\"><thead><tr><th>Statement</th><th>Record ID</th><th>Source Ref</th><th>Source Kind</th><th>Correct This Source</th></tr></thead><tbody>\n");
        if ans.claims.is_empty() {
            html.push_str("<tr><td colspan=\"5\">No source records.</td></tr>\n");
        } else {
            for (statement, evidences) in &ans.claims {
                for ev in evidences {
                    html.push_str(&format!(
                        "<tr><td>{st}</td><td><code>{rid}</code></td><td>{sr}</td><td>{sk}</td>\
                         <td><form class=\"inline\" method=\"post\" action=\"/dashboard/memory/record\" aria-label=\"Correct source {rid}\">\
                         <input type=\"hidden\" name=\"scope\" value=\"{sc}\">\
                         <input type=\"hidden\" name=\"subject\" value=\"{su}\">\
                         <input type=\"hidden\" name=\"relation\" value=\"{re}\">\
                         <input type=\"hidden\" name=\"replaces\" value=\"{rid}\">\
                         <input type=\"text\" name=\"statement\" placeholder=\"Corrected statement...\" aria-label=\"Corrected statement for {rid}\" required>\
                         <input type=\"text\" name=\"source_ref\" placeholder=\"Correction source ref\" aria-label=\"Correction source reference for {rid}\" required>\
                         <button type=\"submit\">Correct</button></form></td></tr>\n",
                        st = html_escape(statement),
                        rid = html_escape(&ev.record_id),
                        sr = html_escape(&ev.source_ref),
                        sk = html_escape(&ev.source_kind),
                        sc = html_escape(scope),
                        su = html_escape(subject),
                        re = html_escape(relation),
                    ));
                }
            }
        }
        html.push_str("</tbody></table></div>\n");
    }
    html.push_str("</section>\n");

    html.push_str("<section aria-labelledby=\"memory-record\">\n<h2 id=\"memory-record\">Record a New Fact</h2>\n");
    html.push_str(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/memory/record\" aria-label=\"Record a new owner fact\">\
         <input type=\"text\" name=\"scope\" value=\"personal\" aria-label=\"Scope\" required>\
         <input type=\"text\" name=\"subject\" placeholder=\"subject\" aria-label=\"Subject\" required>\
         <input type=\"text\" name=\"relation\" placeholder=\"relation\" aria-label=\"Relation\" required>\
         <input type=\"text\" name=\"statement\" placeholder=\"Statement...\" aria-label=\"Statement\" required>\
         <input type=\"text\" name=\"source_ref\" placeholder=\"Source ref\" aria-label=\"Source reference\" required>\
         <button type=\"submit\">Record Fact</button></form>\n",
    );
    html.push_str("<p class=\"muted\">Corrections keep the subject, relation and scope of the superseded source and preserve audit history; the old record is superseded, not silently rewritten.</p>\n</section>\n");

    html.push_str("<section aria-labelledby=\"memory-forget\">\n<h2 id=\"memory-forget\">Delete a Fact (Tombstone-Tracked)</h2>\n");
    html.push_str(
        "<form class=\"stack\" method=\"post\" action=\"/dashboard/memory/forget\" aria-label=\"Forget a memory record\">\
         <input type=\"text\" name=\"record_id\" placeholder=\"fact-<id>\" aria-label=\"Record ID to forget\" required>\
         <button type=\"submit\">Forget Record</button></form>\n",
    );
    html.push_str("<p class=\"muted\">Deletion removes the record, its search entries and tracked derivatives, and records a tombstone so restored backups purge it before retrieval. Historical limitations are not hidden: the tombstone itself remains inspectable.</p>\n</section>\n");

    html.push_str("<section aria-labelledby=\"memory-search\">\n<h2 id=\"memory-search\">Search Memory Records</h2>\n");
    html.push_str(&format!(
        "<form class=\"stack\" method=\"get\" action=\"/dashboard/memory\" aria-label=\"Search memory records\">\
         <input type=\"text\" name=\"q\" value=\"{q}\" placeholder=\"Search keyword...\" aria-label=\"Memory search query\">\
         <input type=\"text\" name=\"search_scope\" value=\"{ss}\" aria-label=\"Search scope (comma-separated)\">\
         <button type=\"submit\">Search</button></form>\n",
        q = html_escape(search_query),
        ss = html_escape(search_scope),
    ));
    html.push_str("<div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"Scrollable table\"><table aria-label=\"Memory search results\"><thead><tr><th>Record ID</th><th>Statement</th><th>Source Kind</th><th>Source Ref</th><th>Sensitivity</th></tr></thead><tbody>\n");
    if search_query.trim().is_empty() {
        html.push_str("<tr><td colspan=\"5\">Enter a keyword to search memory records.</td></tr>\n");
    } else if search_results.is_empty() {
        html.push_str("<tr><td colspan=\"5\">No matching memory records found.</td></tr>\n");
    } else {
        for hit in search_results {
            html.push_str(&format!(
                "<tr><td><code>{id}</code></td><td>{st}</td><td>{sk}</td><td>{sr}</td><td>{se}</td></tr>\n",
                id = html_escape(&hit.record_id),
                st = html_escape(&hit.statement),
                sk = html_escape(&hit.source_kind),
                sr = html_escape(&hit.source_ref),
                se = html_escape(&hit.sensitivity),
            ));
        }
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    html.push_str(&page_tail("/dashboard/memory"));
    html
}
