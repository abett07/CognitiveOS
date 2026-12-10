# Information architecture

**Everyday:** Assistant (default after qualified), Today, Tasks, Search. **Workspace:** Projects, Knowledge, Artifacts, Routines, Activity. **Settings:** General, Assistant, Appearance, Data & privacy, Connections, Devices, and Advanced. Advanced is where Intelligence Lab, Evolution/Dreams, Model Lab, Observatory and Backup live. These are one application and one assistant identity; task, artifact and source IDs resolve to the same record from each route.

Desktop rail 224–260px, main content fluid, optional contextual inspector 300–380px only while open. At narrow widths use stable Assistant/Today/Tasks/More navigation and full-width child views, with a visible Back destination for details. Preserve existing /dashboard and legacy links; do not redirect a deep link to a landing screen. Migrating routes requires explicit aliases and auth/scope regression.

Only expose qualified actions. Pinned surfaces: browser sign-in, Inbox capture, scoped basic search, creation of a stored thread, draft artifact, synthetic project move and supplied research; CLI/API only or partial: durable commitment and acquisition controls, advanced data interfaces, existing health, research fetch, memory correction, artifact download, routine cancel and genuine replies. Implemented-but-unpinned is not qualified. Use the baseline audit and repository feature matrix; do not publish one feature list implying full closure.

Label unavailable reasons locally: not supported by this build; model not configured; waiting for workstation; needs approval; reconnect required. Distinguish implemented but disabled from missing. Offer an action only if it is valid for the current backend state.
