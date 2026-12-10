//! Native dashboard chrome. Routes remain server-owned; disclosures need no scripts.
use std::fmt::Write;

use crate::html_escape;

pub(crate) const CSS: &str = include_str!("rune.css");

pub(crate) fn query_value(s: &str) -> String {
    let mut out = String::new();
    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn icon(key: &str) -> String {
    let shape = match key {
        "assistant" => "M20 11a7 7 0 0 1-7 7H5l1.6-3.2A7 7 0 1 1 20 11Z",
        "inbox" => "M3 12l3-7h12l3 7v7H3z M3 12h6l1 3h4l1-3h6",
        "today" => "M4 6h16v15H4z M4 10h16 M8 3v5 M16 3v5 M8 15h4",
        "review" => "M5 4h14v16H5z M8 9l1 1 2-2 M13 9h3 M8 15l1 1 2-2 M13 15h3",
        "memory" => "M4 5h6a2 2 0 0 1 2 2v13a3 3 0 0 0-3-3H4z M20 5h-6a2 2 0 0 0-2 2v13a3 3 0 0 1 3-3h5z",
        "search" => "M15 10a5 5 0 1 1-10 0 5 5 0 0 1 10 0Z M14 14l5 5",
        "mark" => "M4 18V7l8-3 8 3v11 M8 16v-6l4-2 4 2v6 M12 12v8",
        _ => "M5 8h14v12H5z M5 8V4h6l2 4",
    };
    format!("<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.65\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\" focusable=\"false\"><path d=\"{}\"/></svg>", shape)
}

const CORE: [(&str, &str, &str); 5] = [
    ("/dashboard/workspace", "Assistant", "assistant"),
    ("/dashboard?view=inbox", "Inbox", "inbox"),
    ("/dashboard?view=today", "Today", "today"),
    ("/dashboard/tasks", "Tasks", "review"),
    ("/dashboard/memory", "Memory", "memory"),
];
const WORKSPACE: [(&str, &str, &str); 7] = [
    ("/dashboard/search", "Search", "search"),
    ("/dashboard?view=review", "Needs review", "review"),
    ("/dashboard/projects", "Projects", "folder"),
    ("/dashboard/workflows", "Routines", "folder"),
    ("/dashboard/workspace?view=artifacts", "Artifacts", "folder"),
    ("/dashboard/intelligence", "Research & decisions", "folder"),
    ("/dashboard?view=career", "Career", "folder"),
];
const ADVANCED: [(&str, &str, &str); 6] = [
    ("/dashboard/connectors", "Connected apps", "folder"),
    ("/dashboard/models", "Model Lab", "folder"),
    ("/dashboard/observatory", "Observatory", "folder"),
    ("/dashboard/evolution", "Dream & Evolution", "folder"),
    ("/dashboard?view=health", "System health", "folder"),
    ("/dashboard/mobile", "Quick capture", "inbox"),
];

fn links(to: &mut String, active: &str, items: &[(&str, &str, &str)]) {
    for &(path, title, glyph) in items {
        let current = if path == active { " aria-current=\"page\"" } else { "" };
        let _ = write!(to, "<a href=\"{}\"{}>{}<span>{}</span></a>", html_escape(path), current, icon(glyph), html_escape(title));
    }
}

fn sign_out() -> &'static str {
    "<form class=\"session-action\" method=\"post\" action=\"/sign-out\"><button type=\"submit\">Sign out</button></form>"
}

fn secondary(out: &mut String, active: &str) {
    out.push_str("<div class=\"nav-heading\">Workspace</div>");
    links(out, active, &WORKSPACE);
    let open = if ADVANCED.iter().any(|x| x.0 == active) { " open" } else { "" };
    let _ = write!(out, "<details class=\"advanced-nav\"{}><summary>Advanced</summary><div class=\"nav-list\">", open);
    links(out, active, &ADVANCED);
    out.push_str("</div></details>");
}

pub(crate) fn page_head(title: &str, active: &str, heading: &str, announcement: Option<&str>) -> String {
    let mut html = document_head(title);
    let _ = write!(
        html,
        "<body class=\"app-body\"><a class=\"skip-link\" href=\"#main-content\">Skip to main content</a>\
         <div class=\"app-shell\"><aside class=\"sidebar\"><a class=\"brand\" href=\"/dashboard/workspace\">{}<span>CognitiveOS<small>Local workspace</small></span></a>\
         <nav class=\"nav-list\" aria-label=\"Workspace navigation\"><div class=\"nav-heading\">Everyday</div>",
        icon("mark"),
    );
    links(&mut html, active, &CORE);
    secondary(&mut html, active);
    let _ = write!(html, "</nav><div class=\"sidebar-footer\"><span>Local session</span>{}</div></aside>\
        <div class=\"work-surface\"><header class=\"topbar\" aria-label=\"Current workspace\">\
        <span class=\"topbar-name\">{}<span>CognitiveOS</span></span>\
        <span class=\"crumb\">{}</span>\
        <div class=\"topbar-tools\"><a class=\"search-link\" href=\"/dashboard/search\">{}<span>Search</span></a>\
        <details class=\"mobile-menu\"><summary>More</summary><nav class=\"nav-list\" aria-label=\"More destinations\">",
        sign_out(), icon("mark"), html_escape(heading), icon("search"));
    secondary(&mut html, active);
    let _ = write!(html, "{}</nav></details></div></header>\
        <main id=\"main-content\" class=\"page-content\" tabindex=\"-1\"><div class=\"page-title\">\
        <span class=\"eyebrow\">Workspace</span><h1>{}</h1></div>", sign_out(), html_escape(heading));
    if let Some(msg) = announcement {
        let _ = write!(html, "<p class=\"notice\" role=\"status\" aria-live=\"polite\" tabindex=\"-1\" autofocus>{}</p>", html_escape(msg));
    }
    html
}

pub(crate) fn page_tail(active: &str) -> String {
    let mut out = String::from("</main></div><nav class=\"mobile-dock\" aria-label=\"Primary navigation\">");
    links(&mut out, active, &CORE);
    out.push_str("</nav></div></body></html>");
    out
}

fn document_head(title: &str) -> String {
    let mut html = String::with_capacity(CSS.len()+1600);
    let _ = write!(html, "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
        <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
        <meta name=\"color-scheme\" content=\"light dark\"><title>{}</title><style>{}</style></head>", html_escape(title), CSS);
    html
}

pub fn render_sign_in_html(message: &str, invalid: bool) -> String {
    let mut html = document_head("Sign in to CognitiveOS");
    let _ = write!(html, "<body class=\"signin-body\"><main class=\"signin-panel\">\
        <span class=\"signin-mark\">{}</span><span class=\"eyebrow\">Local workspace</span>\
        <h1>Sign in to CognitiveOS</h1><p id=\"signin-note\"{}>{}</p>\
        <form action=\"/sign-in\" method=\"post\"><label for=\"secret\">Controller secret</label>\
        <input type=\"password\" id=\"secret\" name=\"secret\" aria-describedby=\"signin-note\" required autocomplete=\"current-password\"{}>\
        <button type=\"submit\" class=\"primary\">Sign in</button></form>\
        <p class=\"muted\">Your secret is sent only to this controller.</p></main></body></html>",
        icon("mark"), if invalid { " role=\"alert\" class=\"notice warning\"" } else { " class=\"muted\"" },
        html_escape(message), if invalid { " aria-invalid=\"true\"" } else { "" });
    html
}
