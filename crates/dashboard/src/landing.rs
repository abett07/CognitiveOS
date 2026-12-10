//! PrismDL visual study applied to CognitiveOS's existing local sign-in surface.
use std::fmt::Write;

use crate::{html_escape, shell::{document_head, icon}};

const OPTICS: &str = include_str!("prism-optics.svg");

pub fn render_sign_in_html(message: &str, invalid: bool) -> String {
    let mut html = document_head("Sign in to CognitiveOS");
    let mark = icon("mark");
    let _ = write!(html,
        r##"<body class="prism-landing">
<a class="skip-link" href="#unlock">Skip to sign in</a>
<header class="prism-nav"><a href="#welcome" class="prism-brand" aria-label="CognitiveOS home">{mark}<span>CognitiveOS</span></a>
<nav class="prism-nav-links" aria-label="On this page"><a href="#unlock">Workspace</a><a href="#workflows">Workflows</a><a href="#guide">Guide</a><a href="#faq">FAQ</a></nav>
<div class="prism-nav-actions"><a href="#guide" class="prism-button prism-glass prism-small">How it works</a>
<a href="#unlock" class="prism-button prism-primary prism-small">Sign in</a>
<details class="prism-nav-menu"><summary aria-label="Show navigation">{}</summary><nav aria-label="On this page"><a href="#unlock">Workspace</a><a href="#workflows">Workflows</a><a href="#guide">Guide</a><a href="#faq">FAQ</a></nav></details>
</div></header>
<main id="welcome">
<div class="prism-optics" aria-hidden="true">{OPTICS}</div>
<div class="prism-content">
<section class="prism-hero" aria-labelledby="prism-hero-title">
<a class="prism-kicker" href="#guide"><span>Local</span> A private workspace for your day <b aria-hidden="true">→</b></a>
<h1 id="prism-hero-title" class="prism-display">One place.<br><span>Clear focus.</span></h1>
<p class="prism-proposition">A local workspace for your conversations, commitments, and files.</p>
<p class="prism-description">Ask your assistant, capture what needs doing, and follow a task through to its result. Start with a note even when the model is offline.</p>
<div class="prism-hero-actions"><a href="#unlock" class="prism-button prism-primary">{} Open workspace</a><a href="#workflows" class="prism-button prism-glass">Explore workflows</a><a href="#guide" class="prism-button prism-glass">Read the guide</a></div>
<p class="prism-caption">CognitiveOS · Your controller, your workspace</p>
<ul class="prism-trust"><li>Local sign-in</li><li>Inbox works without a model</li><li>No external assets on this page</li></ul>
</section>
<section id="unlock" class="prism-preview" aria-labelledby="unlock-title" tabindex="-1">
<div class="prism-window"><div class="prism-window-bar">{mark}<strong>CognitiveOS</strong><span>Local sign-in</span></div>
<div class="prism-unlock">
<div><span class="prism-eyebrow">Private workspace</span><h2 id="unlock-title">Sign in to CognitiveOS</h2><p>Enter the secret for this controller to open your workspace.</p></div>
<div><p id="signin-note"{}>{}</p>
<form action="/sign-in" method="post"><label for="secret">Controller secret</label><input type="password" id="secret" name="secret" aria-describedby="signin-note" required autocomplete="current-password"{}>
<button class="prism-button prism-primary" type="submit">Sign in</button></form>
<p class="prism-caption">Your secret is sent only to this controller.</p></div></div></div>
</section>
<section id="workflows" class="prism-section" aria-labelledby="prism-workflows-title"><span class="prism-eyebrow">Workflows</span>
<h2 id="prism-workflows-title">Capture it. <span>Then carry it through.</span></h2>
<div class="prism-flow-grid">
<article><span>01 · Chat</span><h3>Start with a conversation.</h3><p>Ask a configured local model or save a private note. Return to the same thread later.</p></article>
<article><span>02 · Inbox</span><h3>Give it a date.</h3><p>Turn an Inbox note into a dated commitment and complete it in Today. No inference required.</p></article>
<article><span>03 · Tasks</span><h3>Get a real file back.</h3><p>Queue a table-to-workbook task. Open the verified spreadsheet in Artifacts when it’s ready.</p></article></div>
</section>
<section id="guide" class="prism-section prism-guide" aria-labelledby="prism-guide-title"><span class="prism-eyebrow">Guide</span>
<h2 id="prism-guide-title">Start wherever the work is.</h2><ol><li>Sign in with your local controller secret.</li><li>Use Assistant to start a thread, or Inbox to capture a note.</li><li>Check Today or Tasks to see what’s due and what’s ready.</li></ol></section>
<section id="faq" class="prism-section prism-faq" aria-labelledby="prism-faq-title"><span class="prism-eyebrow">FAQ</span>
<h2 id="prism-faq-title">Questions, answered.</h2><div class="prism-questions">
<details><summary>Can I work without a model?</summary><p>Yes. Inbox capture and dated commitments work without model inference. Assistant can also save a private note.</p></details>
<details><summary>Where does the controller secret go?</summary><p>The sign-in form sends it to this controller for authentication. This page does not load external assets.</p></details>
<details><summary>Where can I find a completed workbook?</summary><p>Open Artifacts after the task reports that its verified workbook is ready.</p></details></div></section>
<footer class="prism-footer"><span>CognitiveOS</span><a href="#welcome">Back to top ↑</a></footer></div></main></body></html>"##,
        icon("menu"), icon("assistant"),
        if invalid { " role=\"alert\" class=\"prism-signin-error\"" } else { " class=\"prism-caption\"" },
        html_escape(message),
        if invalid { " aria-invalid=\"true\" autofocus" } else { "" },
    );
    html
}
