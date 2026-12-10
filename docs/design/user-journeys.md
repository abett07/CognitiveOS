# Acceptance journeys

## First shipping slice: real assistant
1. Isolated user signs in on a pinned build and opens Assistant via the main route, with no model secret in the browser.
2. Send a novel user prompt; route immediately returns toward a persisted conversation containing a correlated queued turn. Duplicate submission returns the original turn.
3. A configured isolated local model generates a verifiable response; persisted assistant origin and model provenance identify the final response, not an owner-appended claim. Send a second request that requires context from the first. Verify both via the UI and an independent state read.
4. Restart at a pending boundary and after completion. Reopen URL, show the actual state, prevent duplicate results; no-model and transient failures stay honest. Preserve safe completion/cancellation semantics and normal scope and authorization.
5. Sign out and verify access denied. No external effects, unsafe rendering, misleading percentages or relaxed CSP. Provide real desktop and narrow screenshots from exact source and binary. Native browser works without JavaScript.

## Next slices
- Capture → confirm → see in Today → complete → read persisted result after reload. Include duplicate confirmation and no-inference path.
- Browse fact with source → correct conflicting value → verify old and derived state and history. Show authority and redaction.
- Save request → visible task steps → verify downloadable output, content, authorized scope, SHA and identical bytes after restart; separately test PDF physical citations.
- Draft routine → preview/case test → activate → history/authorized cancel → pause/resume across restart. Do not equate configuration with delivery.
- Request research → approve exact source/budget → live retrieval with evidence → compare contradictions/missing evidence → report or honest abstention. Never claim pasted excerpts were fetched.
- Verify scope, duplicate/stale/replay, offline behavior, keyboard navigation and mobile per journey. Independent reviews must identify exact binary and original 197-ledger IDs; new product checks stay supplemental.

Implementation boundary of the first slice: opt-in loopback model consumer within the existing controller process, and durable scoped SQLite conversation turns. It does not yet dispatch a general-purpose job through a remote WorkerRuntime or execute tools. Durable restart can wait for the active lease to expire. The current sign-in redirect remains the compatible Overview; Assistant is available from its first navigation link. These boundaries must stay visible in technical handoff rather than implied complete.
