# Interaction patterns

**Conversation:** Owner message, queued run and final answer are distinct records. POST → 303 → GET prevents browser refresh from submitting again; server enforces a scoped request key across duplicate tabs/replayed submissions. Initially status is server-rendered with explicit refresh. Never auto-retry uncertain consequential effects or preserve sensitive text in browser localStorage. Maintain original branch and version links; no fake histories.

**Approvals:** Show immutable effect and scope. Reject stale versions and exact-approval mismatch. A successful decision is not an executed task. Keep technical lease/status fields in inspector; readable user states: waiting for an inference route, queued, working, ready, not completed, cancelled. Differentiate actual no-route state from completion.

**Motion review:** Existing baseline navigation is immediate; preserve that. No animation for keyboard traversal, server acknowledgments or success confirmation. Optional 80–120ms button feedback and 120–180ms small disclosures, only if they clarify state. No loading orb, parallax, auto-moving focus or persistent decoration. Reduced-motion removes nonessential transitions with no functional differences. If an inspector opens later, preserve locality, Escape/back behavior and original focus.

**Errors:** State what happened, whether the request is saved, and whether retry is safe. Keep basic Inbox/Today and manual controls available with inference disabled. Data reviewed/known/suggested must be distinguishable by text.
