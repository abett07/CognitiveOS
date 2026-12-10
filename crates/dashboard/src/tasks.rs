//! Owner view over the existing durable goal/task store.
use cognitive_contracts::{GoalSummary, TaskStatus};
use crate::{html_escape, shell::{page_head, page_tail, query_value}};

fn display_state(g: &GoalSummary) -> (&'static str, &'static str) {
    if g.status_reason.as_deref() == Some("acquisition_pending") {
        return ("Needs skill approval", "Execution is suspended. Use the existing local owner workflow to inspect and approve the exact recipe.");
    }
    match g.task_status {
        TaskStatus::Queued => ("Queued", "Waiting for an eligible worker."),
        TaskStatus::Leased | TaskStatus::Planning => ("Preparing", "An eligible worker picked up this task."),
        TaskStatus::AwaitingApproval => ("Needs approval", "Review the request before authorizing an effect."),
        TaskStatus::Executing => ("Running", "The worker is executing the task."),
        TaskStatus::Verifying => ("Verifying", "The controller is checking the result."),
        TaskStatus::Completed => ("Completed", "The controller recorded completion."),
        TaskStatus::RetryWait => ("Waiting to retry", "The next attempt is controlled by the controller."),
        TaskStatus::Blocked => ("Blocked", "Execution cannot continue with the current inputs or permissions."),
        TaskStatus::Failed => ("Failed", "The task did not produce a verified result."),
        TaskStatus::Cancelled => ("Cancelled", "The controller recorded cancellation."),
        TaskStatus::UnknownOutcome => ("Outcome uncertain", "Check the outcome before repeating the action."),
    }
}

fn task_name(goal: &GoalSummary) -> &'static str {
    if goal.input_ref == "browser:rune-table" { "Convert table to XLSX" } else { "Local task" }
}

pub fn render_tasks_html(goals: &[GoalSummary], selected: Option<&GoalSummary>, token: &str, notice: Option<&str>) -> String {
    let path = "/dashboard/tasks";
    let mut html = page_head("Tasks · CognitiveOS", path, "Tasks", notice);
    html.push_str("<div class=\"task-toolbar\"><p class=\"muted\">Work continues after you close this page. Refresh to see the latest recorded state.</p>\
        <div><a class=\"button-link\" href=\"#compose-task\">New workbook task</a>\
        <a class=\"button-link\" href=\"/dashboard?view=review\">Needs review</a></div></div>");
    html.push_str("<div class=\"task-workbench\"><section class=\"task-queue\" aria-labelledby=\"task-list-heading\">\
        <h2 id=\"task-list-heading\">Recent tasks</h2><p class=\"meta\">Up to 40 tasks in your personal and local notes scopes.</p><ul class=\"ledger-list\">");
    if goals.is_empty() {
        html.push_str("<li class=\"empty\">No local work has been delegated yet.</li>");
    }
    for g in goals {
        let (state, _) = display_state(g);
        let current = if selected.is_some_and(|goal| goal.goal_id == g.goal_id) { " aria-current=\"true\"" } else { "" };
        html.push_str(&format!(
            "<li><a class=\"task-choice\" href=\"/dashboard/tasks?goal={}#task-inspector\"{current}>\
             <strong>{}</strong><span>{state}</span><small class=\"meta\">{}</small></a></li>",
             query_value(&g.goal_id), task_name(g), html_escape(&g.scope)));
    }
    html.push_str("</ul></section>");
    if let Some(goal) = selected {
        let (state, summary) = display_state(goal);
        html.push_str(&format!(
            "<section class=\"task-inspector\" aria-labelledby=\"task-inspector\">\
             <p class=\"layout-kicker\">Task detail</p><h2 id=\"task-inspector\" tabindex=\"-1\">{}</h2>\
             <p><strong>{state}</strong> · {summary}</p>\
             <p class=\"meta\">Worker attempts: {} · Scope: {}</p>",
            task_name(goal), goal.attempt_count, html_escape(&goal.scope)));
        if goal.task_status == TaskStatus::Completed
            && goal.result_artifact_ref.as_deref().is_some_and(|r| r.starts_with("xlsx-task-"))
        {
            html.push_str("<p><a class=\"button-link\" href=\"/dashboard/workspace?view=artifacts\">Open verified workbook in Artifacts</a></p>");
        }
        html.push_str(&format!(
            "<p><a class=\"button-link\" href=\"/dashboard/tasks?goal={}#task-inspector\">Refresh status</a></p>\
             <details><summary>Execution details</summary><dl><dt>Task reference</dt><dd><code>{}</code></dd>\
             <dt>Input SHA-256</dt><dd><code>{}</code></dd></dl></details></section>",
             query_value(&goal.goal_id), html_escape(&goal.task_id), html_escape(&goal.input_sha256)));
    }
    html.push_str("</div>");
    html.push_str(&format!(
        "<section class=\"task-compose\" aria-labelledby=\"compose-task\"><h2 id=\"compose-task\" tabindex=\"-1\">Convert a table to XLSX</h2>\
         <p class=\"muted\">Paste a CSV or Markdown table. This queues a local task, not an external action. If the built-in recipe is not active, the task waits for exact-digest approval through the local owner workflow.</p>\
         <form class=\"composer\" method=\"post\" action=\"/dashboard/tasks/workbook\" aria-label=\"Queue workbook task\">\
         <input type=\"hidden\" name=\"request_token\" value=\"{}\">\
         <label for=\"task-table\">Table</label><textarea id=\"task-table\" name=\"table\" maxlength=\"32768\" required></textarea>\
         <button type=\"submit\" class=\"primary\">Queue workbook task</button></form></section>",
         html_escape(token)));
    html.push_str(&page_tail(path));
    html
}
