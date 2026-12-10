use std::fmt::Write;
use cognitive_memory::assistant::{AssistantView, MAX_ASSISTANT_PROMPT_BYTES};
use crate::html_escape;

const STYLE: &str = concat!(include_str!("theme.css"), include_str!("assistant.css"));

/// Native files/forms only. All non-static text is escaped and model output is never interpreted.
pub fn render(view: Option<&AssistantView>, enabled: bool, notice: Option<&str>, draft: &str) -> String {
    let mut out=format!("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Assistant · CognitiveOS</title><style>{STYLE}</style></head><body>
<a class=\"skip\" href=\"#main\">Skip to conversation</a>
<header class=\"bar\"><a class=\"brand\" href=\"/dashboard/assistant\">CognitiveOS</a><nav aria-label=\"Workspace\"><a href=\"/dashboard/assistant\" aria-current=\"page\">Assistant</a><a href=\"/dashboard\">Today</a><a href=\"/dashboard/search\">Search</a></nav><form method=\"post\" action=\"/sign-out\"><button class=\"plain\">Sign out</button></form></header>
<div class=\"layout\"><aside aria-label=\"Conversations\"><a class=\"new\" href=\"/dashboard/assistant\">New conversation</a><h2>Recent conversations</h2><ul>");
    if let Some(view)=view {
        for t in &view.threads {
            let current=if view.thread_id.as_deref()==Some(&t.id) {" aria-current=\"page\""} else {""};
            let _=write!(out,"<li><a href=\"/dashboard/assistant?thread={}\"{current}>{}</a></li>",html_escape(&t.id), html_escape(&t.title));
        }
    }
    out.push_str("</ul></aside><main id=\"main\" tabindex=\"-1\"><div class=\"intro\"><p class=\"eyebrow\">Personal workspace</p><h1>Assistant</h1><p>Private conversation with your local model.</p></div>");
    if let Some(msg)=notice { let _=write!(out,"<p class=\"notice\" role=\"alert\">{}</p>",html_escape(msg)); }
    if let Some(view)=view {
        let waiting=view.turns.iter().any(|t| t.state=="queued" || t.state=="running");
        if !view.turns.is_empty() {
            out.push_str("<ol class=\"transcript\" aria-label=\"Conversation messages\">");
            for turn in &view.turns {
                let _=write!(out,"<li class=\"turn\"><section><h2>You</h2><p class=\"message\">{}</p></section><section><h2>CognitiveOS</h2>",html_escape(&turn.prompt));
                if let Some(ref reply)=turn.reply {
                    let _=write!(out,"<p class=\"message\">{}</p><p class=\"model\">Generated with {}</p>",html_escape(reply),html_escape(turn.model.as_deref().unwrap_or("the local model")));
                } else {
                    let status=match turn.state.as_str() {
                        "queued" => "Waiting for the local model.",
                        "running" => "Preparing a reply.",
                        _ => "No reply was received. Your message was saved; you can send it again.",
                    };
                    let _=write!(out,"<p class=\"model\">{status}</p>");
                }
                out.push_str("</section></li>");
            }
            out.push_str("</ol>");
        }
        if waiting {
            let _=write!(out,"<p role=\"status\">Your message is saved. You can leave this page while work continues.</p><a class=\"new\" href=\"/dashboard/assistant?thread={}\">Refresh reply status</a>",html_escape(view.thread_id.as_deref().unwrap_or("")));
        } else {
            if view.paused {
                out.push_str("<p class=\"notice\" role=\"status\">Replies are paused. The conversation is still readable.</p>");
            } else if !enabled {
                out.push_str("<p class=\"notice\" role=\"status\">Local inference is not configured. Existing conversations are still readable.</p>");
            }
            let disabled=if !enabled || view.paused {" disabled"} else {""};
            let _=write!(out,"<form class=\"composer\" method=\"post\" action=\"/dashboard/assistant\"><input type=\"hidden\" name=\"request\" value=\"{}\">",html_escape(&view.request_id));
            if let Some(ref id)=view.thread_id {
                let _=write!(out,"<input type=\"hidden\" name=\"thread\" value=\"{}\">",html_escape(id));
            }
            let _=write!(out,"<label for=\"prompt\">Your message</label><textarea name=\"prompt\" id=\"prompt\" aria-describedby=\"prompt-help\" rows=\"4\" maxlength=\"{MAX_ASSISTANT_PROMPT_BYTES}\" required>{}</textarea><p class=\"model\" id=\"prompt-help\">Enter adds a new line. Use Send to submit.</p><button type=\"submit\"{disabled}>Send</button></form>",html_escape(draft));
        }
    }
    out.push_str("</main></div></body></html>");
    out
}
