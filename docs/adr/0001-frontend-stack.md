# ADR-0001: Local-First Frontend Stack Selection

- **Date:** 2026-12-09
- **Status:** Accepted
- **Context:** CognitiveOS serves its operator workspace directly from the persistent Raspberry Pi 4B controller (`8 GB RAM`, `aarch64`, `ext4`) over a private Tailscale link, while working offline when the workstation is asleep and enforcing strict browser CSP (`default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'`).

## Candidates Compared

| Criterion | Rust Server-Rendered HTML + CSS Design Tokens + Progressive SSE (**Selected**) | HTMX + Server HTML | Leptos / Dioxus (WASM) | Svelte / React + shadcn/ui | Tauri Desktop Shell |
|---|---|---|---|---|---|
| **Compressed Initial Payload** | **~2–4 KiB gzip** (measured via `scripts/bench-ui-chromium.py`) | ~18–25 KiB gzip | ~150–400 KiB WASM | ~60–180 KiB JS bundle | Native binary (~10+ MB) |
| **Pi 4B Idle RAM / CPU** | **~10–15 MiB RSS**, zero Node runtime | ~10–15 MiB RSS | ~15 MiB RSS + heavy ARM64 WASM build | Static assets OK, requires Node build pipeline | Not runnable on headless Pi |
| **Browser Security (CSP)** | **Strictest:** zero inline `<script>` on extended views, `default-src 'none'` | Requires `script-src 'self'` | Requires `wasm-unsafe-eval` | Requires `script-src 'self'` | Separate IPC surface |
| **WCAG 2.2 AA Accessibility** | Native semantic HTML forms, landmarks, skip link, keyboard-first by default | Good with careful focus management | Requires manual focus & ARIA plumbing | Strong with shadcn/Radix, larger maintenance | Platform WebView quirks |
| **Offline / Degraded Reliability** | Works with JS disabled & inference offline | Degrades to forms if configured | Fails if WASM fails to load | Blank screen without JS | Desktop-only (breaks mobile companion) |
| **Maintainability** | Single Rust workspace, zero npm supply-chain surface | Small vendor JS file | Rust-only, slower compile | Dual Rust + npm toolchain | Dual toolchain + WebKitGTK dep |

## Decision

Keep **Rust server-rendered HTML (`crates/dashboard`) + CSS custom-property design tokens (light/dark/system, reduced-motion, WCAG 2.2 AA) + authenticated Server-Sent Events (`GET /v1/events/stream`)** as the production frontend stack.

## Consequences
- Zero Node.js or npm dependencies in production or CI; `--offline` builds stay fast and self-contained.
- Every HTML route remains inspectable, keyboard-navigable, and protected by `dashboard_security_middleware` (CSP + CSRF origin checks) and constant-time Bearer/session-cookie auth.
- If a future surface (e.g., drag-and-drop visual workflow graph editing) demonstrates a measured interaction bottleneck that progressive HTML forms + SSE cannot satisfy, introduce one tiny, vendored, SRI-pinned client module behind a dedicated ADR rather than adopting a full SPA framework.
