# CognitiveOS workspace layout: focus plus context

**Decision:** Keep the approved Prism landing, optical art and tokens. Change the signed-in layout, not the product identity. Use one main workspace, a stable group of daily destinations, and a second pane only when work has relevant details.

## What the baseline showed

The ruler is the archived Chromium capture of `fb4a039`, not a design mock. In the empty Assistant, the “start” card and the composer sat hundreds of CSS pixels apart. A short, real conversation had a largely empty transcript, and history overlaid it. Today’s scheduled and undated items led with a spreadsheet of metadata; the provenance link on dedicated Today pointed to an Inbox fragment on a page without that row. Tasks put an optional detail above the chooser and a form below them with no visible selected relationship. The Prism landing itself did not have these layout problems.

### Reference review

| Evidence | Documented pattern | Applied here / left out |
|---|---|---|
| [PrismDL](https://prismdl.site/) and [desktop demo](https://prismdl.site/demo/) | The entry site establishes identity; the demo uses a quieter, denser workspace. | Keep the existing landing and violet/tinted workspace. Do not move the marketing hero inside the app or copy its static mobile demo. |
| [ChatGPT Projects](https://help.openai.com/en/articles/10169521-projects-in-chatgpt) and [Claude work alongside the conversation](https://www.anthropic.com/news/projects) | Project context groups related material; a companion surface avoids replacing the thread. | Keep current thread and draft visible when history opens. Do not imply every artifact belongs to this thread or that source-level context is available. |
| [Dot Activity](https://help.openai.com/en/articles/20001530-getting-started-with-your-dot) and [Linear Inbox](https://linear.app/docs/inbox) / [My Issues](https://linear.app/docs/my-issues) | Work and exceptions can be tracked outside the conversation; bounded lists make items scannable. | Separate Tasks, Today, and Needs Review; keep actions beside their records. Do not import team-specific taxonomy or synthesize activity counts. |
| [Apple split views](https://developer.apple.com/design/human-interface-guidelines/split-views), [GNOME adaptive layouts](https://gnome.pages.gitlab.gnome.org/libadwaita/doc/main/adaptive-layouts.html), [Atlassian contextual panel](https://atlassian.design/components/panel/usage) | Split views work for list/detail; widths change; contextual panels are dismissible. | Use a compact rail at tablet width, and collapse split work to one reading column on phones. Use normal browser navigation/anchors and a native disclosure; no dragging, trapping, or custom shortcuts required. |
| [NN/g hidden-navigation study](https://www.nngroup.com/articles/hamburger-menus/) | In a 179-person website study, hiding all navigation lowered discoverability compared with visible or combination navigation. It did not determine the ideal tab count for a local app. | Keep labeled daily destinations visible, and use More only for secondary routes. Keep Search visible in the header. |
| [Amershi et al., CHI 2019](https://www.microsoft.com/en-us/research/publication/guidelines-for-human-ai-interaction/) | Match capability expectations, give relevant context, and support correction/recovery. | Distinguish saving a note from asking a configured model; use scope from the real selected thread. Mark unavailable reminder actions and keep review links tied to behavior. No fake live state or evidence. |
| [W3C Reflow](https://www.w3.org/WAI/WCAG22/Understanding/reflow), [Focus Not Obscured](https://www.w3.org/WAI/WCAG22/Understanding/focus-not-obscured-minimum.html), and [supplemental cognitive guidance](https://www.w3.org/WAI/WCAG2/supplemental/objectives/o4-minimize-mistakes/) | Test narrow reflow and keyboard focus against persistent UI; keep important action context available. Supplemental guidance is not a conformance claim. | Put dock, composer, and history in the layout, not over focused inputs. Keep completion labels specific, provenance expandable, and task anchors navigable on phones. |

### Alternatives considered

Scores are a design judgment (1–5), not measured usability: task scores are equal unless “ask/reach review” takes priority as the common workflow. “Fit” includes the no-script and existing persistence constraints.

| Direction | Ask / act quickly | Review details in context | Mobile/focus | Fit | Main tradeoff |
|---|---:|---:|---:|---:|---|
| Dashboard-first (Today and bento cards on entry) | 2 | 3 | 3 | 5 | Good overview, but makes the most common action secondary. |
| Chat-only (everything reached through prompts/menus) | 5 | 2 | 4 | 2 | A clean starting canvas, but deterministic workflows and durable commitments become hard to find. |
| **Focus + context** (chosen) | **5** | **5** | **4** | **5** | Preserves both chat and deterministic work; requires care at intermediate widths. |

## Implemented behavior

- **Assistant:** one readable conversation column. Blank threads put the opening prompt, composer, and real shortcuts together. Populated threads keep a distinct typing area. History is optional, shares the row with the title, and never replaces the composer. Open history exposes the current thread’s real scope and existing scoped-thread controls; the app does not claim to show source citations or all context used.
- **Daily navigation:** Assistant, Today, Inbox, Tasks and Needs Review with text and current state. Workspace includes Memory, Search, Projects, Routines, Artifacts, Research and Career; infrequent systems are under Advanced. Phones use a dock and header search; tablet uses a labeled slim rail plus secondary destinations in the header. All previous paths remain available.
- **Today:** daily briefing separated from agenda. Due date, item type, title, and valid actions visible without opening a table. Why/source stays attached to each item. Existing source URLs work on both dedicated Today and Overview; completion still requires the original server path and persists the entered outcome. Browser reminder actions are still out of scope here.
- **Tasks:** recent work beside the selected task on wide screens; direct detail anchor and a stacked layout on phones. Queue-new action goes to the real existing workbook form; the route, scopes, request token, inspector refresh, and verified artifact path are unchanged.
- **Guardrails:** Rust HTML and existing CSS only. No JavaScript or new fonts/dependencies/network calls. No session, authorization, ordering, persistence, or CSP changes. No production rollout.

## How to accept this slice

Verify unchanged Prism landing and auth, no page overflow or script at 320–1920px in light/dark, keyboard-only path to history and composer with the dock, mobile navigation with active state, preserved draft on disclosure, persisted real chat and no-model note, working Today provenance and durable completion with outcome, and selecting/refreshing a task through its real artifact. Compare desktop/mobile captures and check narrow landscape separately. Browser emulation is not a physical phone or screen reader audit. This does not change the 197-row baseline.
