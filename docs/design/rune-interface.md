# Quiet Dock: native frontend

The owner asked for the **Rune Native Interface — Direction A (Quiet Dock)** as the visual target, not as loose inspiration. The shell uses the prototype’s exact warm dark and light tokens, 40px full-width chrome, 236px desktop rail, centered 720px conversation, restrained controls, separate docked composer, 52px mobile navigation, and a closed-by-default conversation inspector. The prototype's 48px mobile titlebar was a comment only; its CSS renders 40px. Prototype state switches, fake hardware readouts, and native window buttons are not shipped on the browser app. The layout uses the same font stack offline; no browser font fetch is required.

## Architecture and states

- The same Rust shell renders every dashboard destination and the same tokens style browser sign-in. No frontend build, fonts, remote assets, client authority, or script execution were added. Existing routes remain; legacy `/dashboard` links still show the operator overview. The browser session opens Assistant by default.
- Everyday navigation: Assistant, Inbox, Today, Tasks, Memory. Projects, search, artifacts, career, routines, research, and needs-review sit below it. The operator views remain behind Advanced. Mobile has a visible dock plus a native More disclosure.
- Use native forms and browser navigation. Conversation history, replies, branching, Inbox, commitments, memory, and tasks render persisted server data. Without inference the composer explicitly saves an owner note only; it does not imply that a reply was produced. The current upstream chat call is synchronous, not a durable turn; don't equate it with task restart recovery.
- The workbook page delegates to the existing durable local goal/worker pipeline. It exposes the observed state and verified output only. Built-in recipe approval deliberately remains in the existing local owner CLI, including exact-digest verification; design approval in a mock is not permission to replace that boundary.
- Download resolves a current verified scope, version and digest under the existing owner authentication. It refuses stale or mismatched requests and returns the workbook bytes, never the stored hex envelope. Ordinary text drafts are previewed as escaped text. There is no spreadsheet editor.
- Both themes follow the operating system preference. Keyboard focus is visible, native disclosures work without scripting, and wide tables scroll within their own focusable region. Running without external CSS/font fetch is part of acceptance.

## Verification gate

Use a clean, isolated workstation instance on ext4 with synthetic records and commit-pinned binaries. Measure real viewport, no document overflow, authorized routes, text rendering, native keyboard focus, and persistent records after restart. Do not promote a screenshot, a manually appended reply, a mock assignment or a local candidate into release evidence. Native Pi, full screen-reader coverage, approved owner-live sources and production release remain separate.

The desktop and mobile acceptance renders use the same synthetic transcript on both sides. The reference is reconstructed as inert HTML from its original palette and shell; no supplied script runs. Compare computed core colors and dimensions, and retain the real side-by-side browser screenshots. These checks are visual fidelity evidence, not pixel-identity or a deployment.
