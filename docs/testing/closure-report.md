# CognitiveOS v3 (Schema v16) — Exhaustive Closure Report (`docs/testing/closure-report.md`)

- **Date:** `2026-12-09`
- **Baseline Commit:** `77e5a7b`. Follow-up fixture results are from the working tree.
- **Schema Version:** `16` (`migrations/0001`–`migrations/0016_asda_durable_state.sql`)
- **Canonical Specification Source:** `CognitiveOS_v3_Coding_Agent_Master_Prompt (1).md` (§21.1–§21.12, 136 immutable IDs)
- **Machine-Readable Matrix:** `docs/testing/closure-matrix.json`
- **Strict Validator:** `python3 scripts/validate_closure_matrix.py`
- **Adversarial Test Suite:** `python3 -m unittest -v tests/test_closure_matrix.py`

---

## 1. Exact Honest Denominators (Separated: §21 vs. Extended)

| Metric | All Rows (`197`) | §21 Canonical (`136`) | Extended (`61`: DRM/EVO/META/WM/DI/MA/ASDA/CLOSE) |
| --- | ---: | ---: | ---: |
| `total_rows` | **197** | **136** | **61** |
| `required_rows` | 170 | 119 | 51 |
| `optional_rows` | 27 | 17 | 10 |
| `PASS` | 107 | 58 | 49 |
| `PARTIAL` | 47 | 37 | 10 |
| `OPEN` | 3 | 2 | 1 |
| `BLOCKED` | 1 | 1 | 0 |
| `OPTIONAL_DISABLED` | 10 | 9 | 1 |
| `NOT_IMPLEMENTED` | 29 | 29 | 0 |
| `runtime_integrated` | 132 | 81 | 51 |
| `production_enabled` | 92 | 75 | 17 |
| `live_external_verified` | 0 | 0 | 0 |

---

Of the 170 required rows, 106 are PASS, 34 PARTIAL, 26 NOT_IMPLEMENTED, 3 OPEN and 1 BLOCKED. The Batch B–F contracts are recorded in the matrix outside the 197-row denominator. The [adaptive research audit](../reports/scrapling-research-adapter.md) regraded three research requirements after checking their ordinary callers.

## 2. §21 Canonical Requirement Breakdown (136 Exact IDs)

| Family | Total | PASS | PARTIAL | OPEN | BLOCKED | OPTIONAL_DISABLED | NOT_IMPLEMENTED | Runtime Integrated | Production Enabled |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `COG` | 15 | 9 | 4 | 0 | 0 | 0 | 2 | 10 | 10 |
| `MEM` | 13 | 7 | 3 | 0 | 0 | 0 | 3 | 9 | 8 |
| `AGT` | 12 | 8 | 1 | 0 | 1 | 0 | 2 | 9 | 8 |
| `AUT` | 10 | 5 | 3 | 0 | 0 | 0 | 2 | 8 | 8 |
| `PERS` | 13 | 2 | 3 | 0 | 0 | 0 | 8 | 3 | 3 |
| `INT` | 13 | 3 | 2 | 0 | 0 | 7 | 1 | 4 | 4 |
| `UI` | 12 | 7 | 1 | 0 | 0 | 0 | 4 | 8 | 8 |
| `MM` | 10 | 1 | 5 | 0 | 0 | 1 | 3 | 2 | 2 |
| `RES` | 6 | 0 | 5 | 0 | 0 | 0 | 1 | 5 | 5 |
| `JOB` | 10 | 4 | 5 | 0 | 0 | 0 | 1 | 5 | 5 |
| `SEC` | 14 | 8 | 3 | 2 | 0 | 0 | 1 | 13 | 11 |
| `LRN` | 8 | 4 | 2 | 0 | 0 | 1 | 1 | 5 | 3 |

---

## 3. Extended Subsystem Breakdown (61 Individual IDs)

| Family | Total | PASS | PARTIAL | OPEN | BLOCKED | OPTIONAL_DISABLED | NOT_IMPLEMENTED | Runtime Integrated | Production Enabled |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `DRM` | 11 | 9 | 1 | 0 | 0 | 1 | 0 | 9 | 0 |
| `EVO` | 7 | 5 | 1 | 1 | 0 | 0 | 0 | 6 | 1 |
| `META` | 8 | 8 | 0 | 0 | 0 | 0 | 0 | 8 | 1 |
| `WM` | 6 | 4 | 2 | 0 | 0 | 0 | 0 | 4 | 2 |
| `DI` | 3 | 2 | 1 | 0 | 0 | 0 | 0 | 2 | 0 |
| `MA` | 6 | 5 | 1 | 0 | 0 | 0 | 0 | 6 | 4 |
| `ASDA` | 11 | 7 | 4 | 0 | 0 | 0 | 0 | 7 | 0 |
| `CLOSE` | 9 | 9 | 0 | 0 | 0 | 0 | 0 | 9 | 9 |

---

## 4. Open & Blocked Items (`OPEN` / `BLOCKED`)

| ID | Priority | Verdict | Config State | Defects | Remaining Work |
| --- | --- | --- | --- | --- | --- |
| `AGT-10` | P1 | **BLOCKED** | `blocked` | DEF-006 | Workflow human pause/resume passes offline (tests/increment_c_automation_and_skills.rs), but live Antigravity (`agy`) <-> Codex CLI interactive takeover/handoff is BLOCKED because `agy` binary is absent on host (DEF-006). |
| `SEC-09` | P0 | **OPEN** | `opt_in_disabled` | DEF-007 | Synthetic backup restore and retained deletion replay passed. Pending authorized live Pi replacement and recovery for the exact release. |
| `SEC-10` | P1 | **OPEN** | `opt_in_disabled` | DEF-007 | A populated synthetic v13 clone upgraded to v16 and passed SQLite integrity and foreign-key checks. Pending authorized live rollout. |
| `EVO-07` | P0 | **OPEN** | `opt_in_disabled` | DEF-007 | Pending current release rollout, live recovery, and 24-hour continuity on the matching binary. The historical v13 soak cannot qualify the new release. |

---

## 5. Partial Items (`PARTIAL`, n=47)

| ID | Priority | Title | Runtime Integrated | Remaining Work |
| --- | --- | --- | --- | --- |
| `COG-06` | P1 | Belief revision | yes | Owner correction now withdraws dependent universal-search hits. Durable reevaluation and use by the unified executive cycle remain unverified. |
| `DRM-04` | P1 | Deep Dream | no | Prior isolated local-model experiment exercises reflection. Wire the normal scheduler's queued row to a fenced worker lease and durable outcome, then verify pause and source deletion with real processes. |
| `MA-03` | P0 | Pure-Rust Classical ML Fast-Path & Non-LLM Learning Dream | yes | Isolated offline process verified on synthetic episodes. Verify HTTP timer and worker activation/revocation with separately authorized exact digest. Ordinary task episode capture lacks the labeled inputs used by this fixture. |
| `COG-03` | P1 | Goal conflict resolution | `False` | Wire detect_goal_conflicts into ControllerService scheduling and Needs Review UI. |
| `COG-08` | P2 | Curiosity / bounded research | `False` | Bounded curiosity/curriculum planner exists in library; not auto-scheduled from standing goals. |
| `COG-11` | P2 | Counterfactual comparison | `False` | Counterfactual comparison is implemented in library/dream_router; not yet exposed as interactive pre-plan CLI/UI workflow. |
| `MEM-02` | P2 | Associative recall | `False` | Associative hypothesis expansion exists in dream_router; not yet wired into /v1/search with recall-gain benchmark. |
| `MEM-03` | P1 | Memory importance ranking | `True` | FTS5 relevance ranking is live; explicit owner-preference & usefulness weighting not yet separated from BM25. |
| `MEM-04` | P2 | Active forgetting / decay | `True` | Episode compaction exists under DRM-11 (paused by default); general memory downranking/decay with pin protection not yet wired in search. |
| `AGT-05` | P1 | Critic and reviewer workflows | `False` | Evidence-driven correction exists in metacognition kernel; dedicated second-pass critic workflow for high-risk outputs not yet wired. |
| `AUT-04` | P2 | Visual workflow editor | `True` | Server-rendered workflow graph inspection exists; interactive drag/edit graph editor not implemented. |
| `AUT-05` | P1 | Templates and import/export | `True` | Versioned workflows start disabled; portable template packaging CLI import/export command not yet exposed. |
| `AUT-09` | P1 | Workflow statistics | `True` | Run status listing exists; aggregated latency and budget-use statistics panel not yet rendered. |
| `PERS-01` | P1 | Email assistant | `False` | Synthetic email ingestion & commitment extraction tested; live mailbox summarization, reply drafting, and unanswered tracking not wired. |
| `PERS-02` | P1 | Calendar assistant | `False` | Synthetic/CalDAV ICS import & conflict detection tested; meeting-time proposal and live external calendar sync disabled by policy. |
| `PERS-12` | P1 | Notification delivery center | `True` | SQLite notification queue, acknowledgements, and quiet-hours deferral work; desktop GNOME and remote push delivery transports not yet wired. |
| `INT-11` | P1 | Mobile capture | `True` | Mobile web capture view (/dashboard/mobile) is wired; native OS share-to-Inbox intent not implemented. |
| `INT-13` | P2 | External client API and SDK | `False` | ExternalClientContract validator exists in library; no standalone packaged external client SDK. |
| `UI-08` | P2 | Mobile companion / PWA | `True` | Responsive /dashboard/mobile view works; offline service-worker PWA caching not implemented. |
| `MM-01` | P2 | Multi-turn conversational voice | `False` | Only VoiceTurnController state machine exists; no live local STT/TTS audio capture or playback pipeline. |
| `MM-02` | P2 | Voice interruption | `False` | Only VoiceTurnController::interrupt_active_turn struct method exists; no live audio playback interruption. |
| `MM-05` | P2 | Consent-based screen context | `False` | Only MediaConsentConfig struct exists; no real owner-triggered screen/window capture. |
| `MM-08` | P1 | Document generation | `True` | Validated Markdown, CSV, and XLSX generation implemented; PDF and DOCX generation not yet implemented. |
| `MM-09` | P2 | Spreadsheet data analysis | `False` | Deterministic CSV numeric column analysis exists in library; charting and XLSX formula validation not wired. |
| `RES-01` | P1 | Search and source collection | `True` | Scoped excerpt intake is runtime-integrated. The controller still needs an authorized retrieval path with pinned HTTPS and fetch provenance. |
| `RES-02` | P1 | Citation-grounded research reports | `True` | Scoped citations survived the containment regression and reopen. Verify claim-to-passage support, contradictions and uncertainty handling. |
| `RES-03` | P1 | Source credibility and freshness | `True` | Access dates and digests are recorded; automatic primary-vs-secondary credibility scoring and stale-source warnings not yet wired. |
| `RES-04` | P1 | Change monitoring and diffs | `True` | Manual reingestion records a digest revision. Authorized monitoring, substantive diffs and deduplicated cited notices remain open. |
| `RES-05` | P2 | Offline reference library | `True` | Research source snapshots stored in SQLite; explicit copyright/retention limit enforcement for offline reference library not yet implemented. |
| `JOB-04` | P1 | Résumé variants and format validation | `True` | Profile & snapshot pinning works; rendered PDF résumé layout & text-extraction validation not yet automated. |
| `JOB-05` | P1 | Application correspondence reconciliation | `False` | reconcile_application_correspondence works on synthetic messages; not wired to live email connector (disabled by owner policy). |
| `JOB-07` | P2 | Interview practice | `False` | generate_mock_interview_questions exists in library; recording owner answers & grounded feedback UI not yet wired. |
| `JOB-09` | P2 | Career analytics | `False` | compute_career_funnel exists in library; not yet exposed on /dashboard/career. |
| `JOB-10` | P2 | Offer comparison | `False` | compare_job_offers exists in library; not yet exposed via CLI/dashboard. |
| `SEC-06` | P1 | Data egress preview | `True` | Effect-boundary scope enforcement exists; dedicated first-transfer data egress preview modal not yet built. |
| `SEC-07` | P1 | Retention-policy control panel | `True` | Deletion tombstones survive backup/restore; per-source retention-policy UI control panel not yet built. |
| `SEC-08` | P1 | Skill/connector supply-chain checks | `True` | SHA-256 digest pinning and SBOM generation work; external third-party connector signature verification not yet implemented. |
| `LRN-01` | P1 | Preference-learning review | `True` | Owner-reviewed learning proposals exist (evolution_paused=true by default); dedicated preference-stability classifier not yet built. |
| `LRN-03` | P2 | Shadow evaluation | `False` | evaluate_shadow_replay exists in library; not wired into live daemon shadow-routing loop. |
| `EVO-06` | P2 | Controlled Source Self-Rewriting in bwrap Sandbox | `False` | Safety & bwrap rejection verified, but autonomous 4B/9B self-rewriting was honestly Rejected by compiler; auto_activated=false. |
| `WM-04` | P2 | Active Perception & Lowest-Cost Observation Planning | `False` | Verified in kernel integration tests; not yet wired into live controller dispatch loop. |
| `WM-06` | P2 | Empirical Prediction & Counterfactual Replay | `False` | Verified in library/integration tests; not yet wired into live controller pre-task dispatch loop. |
| `DI-03` | P2 | Autonomous Source-Code Self-Rewriting | `False` | Safety/sandbox rejection verified, but DI8 (4B), ASDA7 (9B), and ASDA12 (9B) were all honestly Rejected by compiler; remains disabled (auto_activated=false). |
| `ASDA-07` | P2 | 9B Compiler-Guided Self-Rewrite Benchmark | `False` | Harness and safety rejection verified; 9B model patches honestly Rejected by compiler. |
| `ASDA-08` | P2 | Classical Regression, Anomaly & Failure-Risk ML | `False` | Verified in standalone library & integration tests; not yet wired into live WorkerRuntime scheduling. |
| `ASDA-09` | P2 | Self-Education Curriculum Planner | `False` | Verified in standalone library & integration tests; not auto-scheduled in live daemon loop. |
| `ASDA-10` | P1 | Browser Workflow Acquisition & Isolated Chromium Containment | `False` | The synthetic offline fixture recovered changed layout after SQLite reopen. Ordinary task dispatch, live browser containment and Scrapling qualification remain open. |

---

## 6. Intentionally Disabled Opt-In Items (`OPTIONAL_DISABLED`, n=10)

| ID | Priority | Title | Remaining Work |
| --- | --- | --- | --- |
| `INT-03` | P1 | Email connector | Opt-in external email connector (IMAP/SMTP/Gmail/Outlook) disabled by owner local-first policy; synthetic mailbox verified only. |
| `INT-04` | P1 | Calendar and contact connectors | CalDAV ICS parser verified against loopback server; live external CalDAV/CardDAV accounts disabled by owner opt-in policy. |
| `INT-05` | P1 | Feed and web-monitor connector | RSS/Atom parser verified against loopback server; live external polling disabled by default. |
| `INT-07` | P2 | Development connector | Git forge read/write adapter verified against loopback mock; live GitHub/GitLab/Gitea disabled by owner opt-in policy. |
| `INT-08` | P2 | Messaging connector | External messaging connectors (Telegram/Matrix/Discord) intentionally disabled and unimplemented by owner local-first policy. |
| `INT-09` | P2 | Task-service integration | External task-service connectors (Todoist/Trello/Linear) intentionally disabled and unimplemented by owner policy. |
| `INT-12` | P3 | Smart-home connector | P3 Home Assistant adapter loopback-tested; disabled by default. |
| `MM-03` | P3 | Optional local wake word | P3 optional local wake word disabled by default; only MediaConsentConfig flag exists. |
| `LRN-08` | P3 | Optional local model adaptation experiments | P3 optional local model weight adaptation intentionally disabled; 6 GiB VRAM budget reserves weights read-only. |
| `DRM-08` | P3 | REM-Inspired Dream | Explicitly deferred & disabled by default per docs/reports/dream-cycles-audit.md. |

---

## 7. Unimplemented §21 Backlog (`NOT_IMPLEMENTED`, n=29)

| ID | Priority | Title | Remaining Work |
| --- | --- | --- | --- |
| `COG-12` | P2 | Multi-perspective review | Implement sequential bounded specialist-role review workflow with disagreement recording. |
| `COG-13` | P2 | User routine learning | Implement opt-in user routine detection with evidence preview and owner activation gate. |
| `MEM-07` | P2 | Knowledge graph visualization | Build scoped bounded-neighborhood graph visualization in dashboard without revealing restricted records. |
| `MEM-09` | P2 | Memory snapshots and diffs | Implement point-in-time retained knowledge snapshots and diffs honoring deletion rules. |
| `MEM-11` | P1 | Owner-editable assistant profile | Add owner-editable assistant profile (name, tone, working hours) isolated from policy authority. |
| `AGT-03` | P2 | Temporary specialist roles | Implement allowlisted ephemeral specialist role instantiation with depth and token caps. |
| `AGT-06` | P2 | Agent disagreement resolution | Implement bounded multi-agent disagreement comparison with owner escalation. |
| `AUT-03` | P2 | Natural-language workflow authoring | Implement natural-language-to-declarative-workflow draft generator with mandatory manual activation. |
| `AUT-08` | P2 | Authorized macro recording | Implement owner-selected macro recording with secret redaction and fixture replay. |
| `PERS-03` | P1 | Contacts and personal CRM | Implement contacts and personal CRM schema, interaction links, and evidence-gated duplicate merge. |
| `PERS-04` | P2 | Meeting assistant | Implement consent-gated meeting recording transcription and commitment extraction. |
| `PERS-05` | P2 | Personal finance organizer | Implement personal finance statement importer, categorization, and editable budgets. |
| `PERS-06` | P2 | Shopping assistant | Implement shopping lists and permitted price-watch tracking with approval gate. |
| `PERS-07` | P2 | Travel assistant | Implement travel itinerary and confirmation organizer separating suggestions from bookings. |
| `PERS-08` | P2 | Learning assistant | Implement study-plan, quiz, flashcard, and spaced-repetition assistant. |
| `PERS-09` | P2 | Personal journal | Implement owner-authored personal journal with isolated sensitivity and retention controls. |
| `PERS-10` | P2 | Habit tracker | Implement explicit habit tracker with manual corrections. |
| `INT-10` | P1 | Desktop integration | Implement GNOME desktop notifications, explicit clipboard capture, and desktop shortcuts. |
| `UI-02` | P2 | Conversation branching and editing | Implement conversation branching and message editing without mutating prior branch histories. |
| `UI-05` | P2 | Command palette | Implement keyboard command palette compatible with strict zero-<script> CSP or explicit progressive policy. |
| `UI-09` | P1 | First-run setup wizard | Implement guided first-run setup wizard for node pairing, models, storage limits, and time zone. |
| `UI-12` | P2 | Attention and focus modes | Implement UI focus/do-not-disturb project mode preserving overdue obligation visibility. |
| `MM-04` | P2 | Uploaded-image understanding | No local vision model or image analysis pipeline wired. |
| `MM-07` | P2 | OCR and scanned-document pipeline | Scanned-document OCR pipeline not implemented (DEF-004). |
| `MM-10` | P2 | Audio file transcription | Asynchronous audio file transcription durable task not implemented. |
| `RES-06` | P2 | Comparative decision reports | Implement editable comparative decision matrix report builder. |
| `JOB-08` | P2 | Skill-gap and learning roadmap | Implement recurring role skill-gap analyzer and learning roadmap. |
| `SEC-05` | P2 | Tamper-evident audit option | Implement hash-chained tamper-evident audit log option with host-compromise caveat. |
| `LRN-07` | P2 | Personalized knowledge tests | Implement opt-in sanitized personalized recurring-workflow test generator. |

## Browser entry repair checkpoint

[Host: Ubuntu 26.04.1 Workstation] [Fixture: Loopback HTTP Wire Test] DOT-QA-001 and DOT-QA-002 passed engineering verification in real Chromium 158 and the five-test security/admission suite. The 197-row ledger and qualification counts stay at 106 required PASS and 64 unresolved until acceptance evidence supports a status change. Independent verification uses the build manifest in `var/dot-qa/stable-build.json` and is pending.

## Ordinary ASDA continuation checkpoint

[Host: Ubuntu 26.04.1 Workstation] [Fixture: Loopback HTTP Wire Test] Ordinary worker gap reporting, owner approval, restart resumption, and offline reuse passed for the built-in table recipe. The existing classification receipt is persisted. External discovery, automatic synthesis and owner workbook delivery remain open. The requirement denominators are unchanged. [Verification and limitations](../reports/ordinary-acquisition.md)

## Repository consolidation and schema 17

[Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] During repository consolidation the isolated user-service runner exercised all 46 tests that previously stopped or failed. The first rerun passed 42 of those cases. Four reached application assertions and exposed three dashboard presentation regressions and an outdated SSE schema assertion. The affected areas were interview follow-up confirmation, the mobile online revalidation notice, the Needs Review live status, and the public SSE schema field. See the [current handoff](../../HANDOFF.md) for the final integrated run and release gates.
