# Frontend baseline audit

Runtime: verified, isolated 360e382; Chrome 158 on the Ubuntu workstation; populated Inbox plus otherwise mostly sparse synthetic state. Source: older committed baseline for all claims here. The previous active checkout had uncommitted assistant, branching, memory, commitment, PDF, workbook and external research work; those changes were not treated as a release. The freshly rendered evidence inventory lives in the original checkout at var/dot-qa/frontend-baseline-360e382, outside tracked source.

| Surface | Before behavior / visual evidence | Next product action |
|---|---|---|
| Sign in | Valid and invalid form behavior works; plain white sign-in remains visually separate under dark preference | Preserve labels, secret field and origin protection; style sign-in with the same tokens. |
| Overview / Today | One page combines agenda, review, career, Inbox and node health; 11 equivalent nav links and repeated cards; usual completion action is not a browser control in the pin | Agenda + contextual review; place capture and allowed completion at the row; move diagnostics to Settings/Advanced. |
| Threads & Artifacts | Forms ask for IDs, scope and model; manually append rather than send; no genuine generated reply on pin | Replace the default entry with conversation and durable status; old Workspace deep links retained. |
| Search | Scoped default Inbox lookup works; project-wide artifact/thread coverage is not proven | Typed scoped result list and meaningful empty/no-match states. |
| Projects | Create and move in real Kanban; blank state has minimal guidance | Board/list views backed by one model; allow keyboard moves. |
| Workflows | JSON editor, register/test/activate surfaces; durable run control not qualified | Preflight routine form and separate run view; raw graph JSON only in advanced. |
| Research | Supplied URL and excerpt; citation output means supplied evidence, not independent retrieval | Distinct origin labels, plan and source inspector. |
| Mobile | Actual 390px captured; nav occupies much of the first viewport before quick capture | Four stable primary destinations and an immediate compose/capture affordance. |
| Connectors | Compartments and lifecycle forms share one page; internal IDs dominate | Settings group by connection and permissions; show actual change before authorizing. |
| Evolution | Technical panels and exposed raw-error route; separate verified timer/Dream evidence exists | Advanced only; review-backed output and terminal state correctness. |
| Model Lab | Static recommendations shown with no measured runs in the synthetic baseline (not a proven parity defect) | Display telemetry provenance and explicit unloaded/unverified state. |
| Observatory | Real status; infrastructure fields are dense and high in navigation | Preserve deep links, hide from normal daily flow. |
| Career extension | Separate MV3 popup and isolated fixture path; review permissions distinctly from dashboard | Share copy, token roles and states, not dashboard CSP/runtime. |

Measured layout defect: Overview at 768 and 1024 CSS px uses 1073px layout width. Mobile 390 reflows visually but a busy header hides core actions below the fold. Not a screen-reader, localization, high-DPI or complete accessibility certification. Existing product UI notes and frontend ADR remain the authoritative legacy contract; this is a fresh qualification snapshot and delta.
