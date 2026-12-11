# CognitiveOS — UI/UX Architecture, Design Tokens & Accessibility Specification

- **Last updated:** 2026-12-09
- **Stack ADR:** [ADR-0001 Frontend Stack](../adr/0001-frontend-stack.md)

## 1. Design Tokens (`crates/dashboard/src/views.rs`)

- **Theme Modes:** Automatic Light & Dark via `:root` custom properties and `@media (prefers-color-scheme: dark)` (`--bg`, `--surface`, `--surface-muted`, `--border`, `--text`, `--text-muted`, `--accent`, `--accent-fg`, `--focus-ring`).
- **Typography & Spacing:** System UI sans (`system-ui, -apple-system, Segoe UI, Roboto, sans-serif`) at `16px` base (`line-height: 1.5`), monospace (`ui-monospace, SFMono-Regular, Menlo, monospace`) for IDs/digests/JSON, max container `1200px`, consistent `0.5rem / 0.75rem / 1rem / 1.25rem` spacing scale.
- **Reduced Motion:** `@media (prefers-reduced-motion: reduce)` disables all transitions/animations.
- **Semantic Status Pills (Real State Only — Never Fake Progress Bars):**
  - `.pill-ok`: `verified`, `completed`, `active`, `enabled`
  - `.pill-warn`: `awaiting_approval`, `queued`, `stale`, `blocked`, `disabled`, `unknown_outcome`
  - `.pill-err`: `failed`, `revoked`, `offline`, `cancelled`
  - `.pill-info`: `running`, `planning`, `draft`

## 2. Route Map (Progressive Disclosure)

| Route | Surface | Primary Owner Actions |
|---|---|---|
| `GET /dashboard` | Today / Home & Review Center | Daily briefing, commitments, Needs Review decisions, Career snapshots/mock ATS, quick Inbox capture, node health |
| `GET /dashboard/mobile` | Mobile Companion | Fast Inbox capture, status counts, online approval revalidation notice |
| `GET /dashboard/search` | Universal Search | Scoped search across `memory_records`, `goals`, and `inbox_items` |
| `GET /dashboard/workspace` | AI Workspace (Threads & Artifacts) | Scoped conversation threads, messages, draft/verified versioned artifacts |
| `GET /dashboard/connectors` | Integrations & Compartments | Context compartments, directional read grants, connector install/enable/disable/revoke & read-only sync, notifications |
| `GET /dashboard/workflows` | Automation Studio | Versioned workflow JSON registration, fixture dry-run test, activation, visual DAG graph (`/dashboard/workflows/{id}/{ver}`), runs |
| `GET /dashboard/projects` | Goals / Projects Kanban | Project creation, item creation, one-click lane moves (`todo` -> `in_progress` -> `done`) |
| `GET /dashboard/intelligence` | Research & Decision Journal | Research source ingestion, cited synthesis reports, append-only decision journal, period review |
| `GET /dashboard/models` | Model Lab | `models.lock` registry, actual recorded benchmark runs (`evals/results/`), operating profiles |
| `GET /dashboard/observatory` | System Observatory | Live controller/worker node health, storage, backup/restore timestamps, pause state, Pi soak telemetry summary |
| `GET /v1/events/stream` | Live SSE Stream | Authenticated `text/event-stream` status push with `id:` cursor & `Last-Event-ID` resync |

Period Review under **Research & decisions** defaults to the current Monday-start week in `Etc/UTC`. Choose **This month** or enter another IANA time zone, such as `America/Chicago`, to change the calendar window. API clients can use `GET /v1/review/period?scope=personal&period=monthly&timezone=America%2FChicago`. The response includes start-inclusive and end-exclusive bounds, with stable record IDs. Unresolved overdue commitments carry forward. Upcoming work uses its stored due instant, and completed work appears in the period when it was completed.

## 3. WCAG 2.2 AA Accessibility Checklist

- `<html lang="en">` and responsive `<meta name="viewport" content="width=device-width, initial-scale=1">` on every view.
- Keyboard-first `<a class="skip-link" href="#main-content">Skip to main content</a>` targeting `<main id="main-content">`.
- Explicit `:focus-visible` `2px solid var(--focus-ring)` outlines with `2px` offset.
- Landmarks on every page: `<header role="banner">`, `<nav aria-label="Dashboard navigation">`, `<main id="main-content">`, and `<p role="status" aria-live="polite">`.
- Every `<input>`, `<select>`, `<textarea>`, and `<table>` carries an explicit `<label>` or `aria-label`.
- Strict `html_escape` on all dynamic strings; zero `<script>` tags on extended views under `Content-Security-Policy: default-src 'none'`.

## 4. Measured Local UI Budgets (Populated from `scripts/bench-ui-chromium.py`)

- **Target Initial Gzip HTML Budget:** `<= 8 KiB` per route (actual measured values recorded in `var/audit-ui/ui-bench.json` after running `just bench-ui`).
- **Target Local p95 HTTP Render Latency:** `<= 25 ms` on loopback.
- **Target Desktop & Mobile Screenshots:** Real headless Chromium 158 captures (`1440x900` desktop, `390x844` mobile) stored in `var/audit-ui/`.

## Measured UI Performance & Accessibility Verification (`2026-12-09`)

Measured via `just bench-ui` (`scripts/bench-ui-chromium.py`) against an isolated release `cognitive-controller` binary (`20` samples per route, strict Bearer auth, real Chromium `158.0.8127.88` snap):

| Route | Raw HTML (B) | Gzip (B) | Median (ms) | p95 (ms) | WCAG / CSP / Zero-Script Checks |
| --- | ---: | ---: | ---: | ---: | --- |
| `/dashboard` | 8,068 | 2,918 | 2.154 | 3.135 | **7/7 PASS** |
| `/dashboard/models` | 11,362 | 3,335 | 0.459 | 0.636 | **7/7 PASS** |
| `/dashboard/observatory` | 9,018 | 2,737 | 1.956 | 2.500 | **7/7 PASS** |
| `/dashboard/projects` | 6,742 | 2,342 | 0.367 | 0.436 | **7/7 PASS** |
| `/dashboard/mobile` | 6,303 | 2,249 | 2.005 | 2.330 | **7/7 PASS** |

All routes stay >10x under the 50 KB gzip budget and >30x under the 100 ms p95 render budget.

### Captured Chromium 158 Screenshots (`var/audit-ui/`)
- `var/audit-ui/dashboard-desktop.png` (`1440x900`, `92,436 B`)
- `var/audit-ui/models-desktop.png` (`1440x900`, `138,018 B`)
- `var/audit-ui/observatory-desktop.png` (`1440x900`, `105,448 B`)
- `var/audit-ui/mobile.png` (`390x844`, `49,817 B`)
- Raw JSON report: `var/audit-ui/ui-bench.json`

