# CognitiveOS v3 handoff

The canonical checkout is the repository root. Read [AGENTS.md](AGENTS.md), the [task board](docs/task-board.md), and the [master specification](CognitiveOS_v3_Coding_Agent_Master_Prompt%20%281%29.md). Use one writer per worktree.

## Isolated routine scheduler · 2026-12-11

[Host: Ubuntu 26.04.1 Workstation] Branch `lab/routines-next-20261211` began clean at `fd9b595`. Owner-selected Slice B is the first execution slice. The canonical Dot repair queue was inspected read-only. The integrated regression job is outside the visible PID namespace. This session reserves the build window for that job.

The authenticated `POST /v1/routines/{id}/activate-task-briefing` accepts `expected_version`, `scope`, `quiet_start_hour` and `quiet_end_hour` in JSON. It requires a tested owner schedule with sole source `tasks`, output `local_task_briefing_v1`, approval boundary `read-only tasks; local notification only`, an empty consequential-action list and a positive action budget. Equal quiet endpoints disable quiet hours. The owner grant pins the recipe, definition, version, scope and quiet hours by SHA-256. Ordinary activation and legacy manual runs confer no scheduler authority.

The existing optional controller timer runs the consumer. Each tick admits up to eight due occurrences and considers up to eight pending deliveries. The scheduler keys each occurrence by routine, revision, scope and scheduled UTC instant (both distinct instants of a DST fold may run). It collapses overdue work into a single report or catch-up according to the definition. A tick at least one minute past due counts as late. Quiet hours follow the schedule timezone. A queued run stays visible in Today. Delivery counts at most 101 ordinary queued tasks in scope and displays at most `100+`. The run, task history, parent goal and notification receipt settle together. Global pause and lifecycle gates are checked inside the SQLite write reservation. Editing or disabling retires outstanding work. Responsibilities remain a separate slice.

Workflow evidence: Napkin supplied the ext4 WAL and reopen requirements. Ponytail selected the standing timer, durable queue insertion and existing cron, TZif and quiet-hours helpers. Karpathy limited authority to one fixed local read and one local notification. 100x follows the tested owner definition through queued task, deferred Today row and reopened receipt. Verification before completion ran `git diff --check` and `RUSTC_BOOTSTRAP=1 rustc -Z parse-crate-root-only --edition=2021 <file>` for each of the 13 changed Rust files. Both checks exited 0. [Fixture: Synthetic] A disposable ext4 WAL database containing a v18 legacy manual run upgraded to v19. Python's SQLite driver prepared the 18 embedded scheduler SQL statement sites, exercised queue insertion, replay, deferred eligibility, worker lease rejection, injected history-write rollback and two independent write contenders after reopen (one delivered, one observed no eligible row). Edit, disable, delete, run cancellation and task cancellation retired their pending run. Integrity and foreign keys passed. Python zoneinfo independently resolved both Chicago fall-back fixture instants. These checks exercised storage and the time oracle. Rust type checking, the Rust tests, the authenticated router and the timer remain unverified.

[Host: Ubuntu 26.04.1 Workstation] The source includes four store regressions and one authenticated router regression. The isolated branch uses an earlier worker-claim implementation than the integrated checkout. When integrating, retain the controller-owned task exclusion in every ordinary or goal-specific claim selector as well as the migration's fail-closed lease trigger. No merge or deployment was performed.

Git staging is blocked. The linked worktree index resides under the canonical checkout's read-only Git metadata. The explicit file-list `git add` failed to create `index.lock` (exit 128), and the approval system rejected the request for an escalated retry with “approval request failed”. The source, migration, tests and this handoff are present in the isolated working tree. The index is empty of changes.

After the integrated job releases the build window, run in this worktree on ext4:

```sh
export TMPDIR="$PWD"
cargo test --locked --offline -p cognitive-memory --lib routines::task_briefing::tests
cargo test --locked --offline -p cognitive-controller --test phase3_slice_a_api
cargo test --locked --offline -p cognitive-controller --test phase2_slice_b_api
cargo test --locked --offline --test close01_close02_daemon_wiring
cargo test --locked --offline --test next_level_ui_and_sse
```

## Agent features lab · 2026-12-10

### 2026-12-11 post-restart acceptance

[Host: Ubuntu 26.04.1 Workstation] The retained `post-restart-feature-tests-20261211T004800/workspace-test.log` and `workspace-test.exit` in the owner evidence directory record 319 passed, zero failed, one ignored and exit 0 from the Strata integration worktree. The named routine, Dream, Automate and Period Review cases passed in that run. The current feature worktree is the only write target. The SQLite lane owns the build window, so this slice uses source checks only.

| Case | Source change and pending acceptance |
|---|---|
| DOT-QA-027 | Inbox confirmation, commitment edit/reschedule and Career follow-up validate a canonical Gregorian date before writing. Invalid dates also fail when an explicit instant or a prior confirmation key is supplied. Career validates before creating its Inbox item or derivation. Date-only inputs resolve at 09:00 with the existing commitment time-zone rules. Confirmation retains the existing precedence for valid requests that supply both a date and an explicit instant. Old stored rows require separate evidence for any correction. The router fixture checks 422, unchanged Inbox/commitment records, a Chicago leap day and reopened replay. The Career fixture checks no partial Inbox record, New York conversion and one persisted link after replay. |
| DOT-QA-031 | Capability cancellation from Needs Review and direct task cancellation use the same task, goal and history writes under an immediate transaction. Existing review version and acquisition checks precede the write. Review accepts queued or blocked tasks. A sole task settles its active or suspended goal. A live or uncertain sibling holds the parent in its current state. Once all siblings are terminal, a failed sibling yields a failed open parent, otherwise the open parent becomes cancelled. Existing terminal parent states are preserved. The router fixture submits the dashboard form, retries a stale form and API decision after reopen, and compares goal and timeline state with direct cancellation. The memory fixture covers a live sibling, injected history failure, rollback, final sibling cancellation and reopened history counts. |

**Development workflow evidence.** Napkin supplied the ext4 and reopened-state rules. Systematic debugging traced civil-date rollover to unchecked arguments to the calendar conversion and traced parent drift to the separate Needs Review update. Karpathy scoped the changes to commitment date inputs and capability/direct cancellation. Ponytail reused the civil calendar helpers and immediate SQLite transactions. 100x defined the synthetic owner journeys from Inbox and Career through replay and from Needs Review through persisted task, parent and timeline reads. Verification before completion observed exit 0 for `git diff --check` and `RUSTC_BOOTSTRAP=1 rustc -Z parse-crate-root-only --edition=2021 <file>` for every changed Rust file. [Fixture: Synthetic] In-memory SQLite `EXPLAIN` prepared 11 affected statements against migrations 0001–0018. The first preparation attempt lacked the store's bootstrapped `schema_migrations` table. The corrected check included the source bootstrap. Python zoneinfo independently confirmed both 2032 leap-day fixture instants. Rust type checking, execution, browser and independent Dot retest are pending.

Run these commands in the feature worktree after the SQLite lane releases the build window.

```sh
test "$(findmnt -n -o FSTYPE -T "$PWD")" = ext4 || exit 1
export TMPDIR="$PWD"
cargo test --locked --offline -p cognitive-controller --test phase2_slice_a_api impossible_commitment_dates_leave_inbox_and_due_state_intact_after_reopen
cargo test --locked --offline --test career_snapshots_and_briefs invalid_followup_date_creates_no_inbox_row_and_valid_leap_day_replays
cargo test --locked --offline -p cognitive-controller --test phase2_slice_a_api capability_review_cancellation_matches_direct_route_after_reopen
cargo test --locked --offline -p cognitive-memory --lib review_cancellation_preserves_active_siblings_and_rolls_back_on_history_failure
cargo test --locked --offline -p cognitive-memory --lib cancel_task_
cargo test --locked --offline -p cognitive-controller --test phase2_slice_a_api
cargo test --locked --offline --test inbox_and_today_workflow
cargo test --locked --offline --test career_snapshots_and_briefs
cargo test --locked --offline --test review_queue_and_dashboard
```

DOT-QA-028 and DOT-QA-029 remain open. The feed adapter supplies retrieval time as publication time, and the bounded response reader classifies upstream 429 as Storage. Timestamp repair needs a durable unknown/explicit provenance representation and freshness output based on the stored value. Throttling repair needs a typed operator response and persisted bounded retry deadline with permission and replay coverage. Canonical Dot QA evidence was read only. After verified defect repairs, Slice B remains the next separate autonomous routine occurrence slice.

### Dot QA hardening · source checks complete, Rust verification pending

[Host: Ubuntu 26.04.1 Workstation] The canonical `var/dot-qa/defects.json`, `repair-queue.json` and the public DOT-QA-013, 017 and 020 reproductions were read from the canonical checkout. The first owner-scoped case was DOT-QA-013, followed by 017 and 020. The lab remains at base `978519852543f48aa72ab39745fba4b25c972d8f` with the earlier routine and responsibility edits and tests preserved in the working diff.

| Case | Source changes | Regression and remaining boundary |
|---|---|---|
| DOT-QA-013 · Dream | `crates/memory/src/evolution.rs` makes queued cancellation and its receipt a single SQLite write transaction. It records `cancelled_by_owner_before_claim`, returns the existing cancelled receipt on retry, returns 404 for missing runs and rejects completed, failed, running and deferred states with 422. The classical consumer holds the same write reservation from claim through output. | `tests/evolution_dream_e1_e2.rs` compares the completed run and proposal with reopened storage after an authenticated late cancel. `tests/batch_b_dream_consumer.rs` races two connections, exercises deterministic cancellation first, and asserts candidate/proposal disposition and replay. Historical terminal rows previously rewritten by this defect require independent evidence for any restoration. |
| DOT-QA-017 · Automate | `crates/memory/src/routines.rs` commits the message, incomplete draft and additive `automate_draft_sends` receipt together. Replay matches the server-resolved thread and scope, selected key and exact decoded content. The transport timestamp is excluded from equality. A key bound to an Automate send conflicts with task-producing sends in either direction through the write boundary in `crates/memory/src/workspace_ui.rs`. `crates/api/src/workspace_api.rs` and `crates/controller/src/lib.rs` return the original message and draft IDs with `replayed=true`; different content returns 409. The lazy receipt table follows the existing thread send schema convention, without a schema-version bump. | The store fixture tests injected rollback, concurrent connections, reopen, scope/key separation and empty goal, task, run and notification tables. `crates/controller/tests/phase3_slice_a_api.rs` tests header precedence, restart and both cross-mode conflicts over the authenticated router. Older Automate requests have no replay receipts, so an old retry can create a first receipted draft. The existing non-Automate same-key replay semantics remain in their original path. |
| DOT-QA-020 · Period Review | `crates/memory/src/research_and_projects.rs`, `routines.rs` and `inbox_today.rs` use civil boundaries from the existing TZif and calendar helpers, and query by scope in a read snapshot. `/v1/review/period` and `/dashboard/intelligence` accept `period=weekly` or `period=monthly` (Monday-start current week or current month) and `timezone=<IANA zone>` (default `Etc/UTC`) with server clock. Bounds are start-inclusive and end-exclusive. The dashboard shows separate buckets and underlying record IDs in `crates/dashboard/src/views.rs`. `crates/cli/src/main.rs` uses the full scoped goal inventory for Obsidian instead of the now-bounded review. | The store fixture anchors the March 2026 Chicago DST week, exact boundaries, completion timestamps, scope and reopen. The controller fixture exercises both query options, invalid selections and generated HTML. Commitment due grouping uses the persisted due instant and carries unresolved overdue work forward. Undated commitments and open goals enter the review in their creation period. Goal completions use the current completed row's update time because goals have no dedicated completion timestamp. Shorter historical time-zone data and dates after the last TZif transition inherit the existing parser limitation. Browser navigation and independent Dot retest are open. |

**Development workflow evidence.** Napkin supplied the ext4 and reopened-state rules. Systematic debugging traced the Dot traces to an unconditional terminal write, two independent Automate writes and period queries without time predicates. Karpathy limited the transition, receipt and review policy to those entry points. Ponytail reused the immediate SQLite write reservation, existing routine insert and civil/TZif helpers. 100x defined three bounded owner paths through authenticated Dream cancellation, Automate send, and review selection, with persisted record evidence in each fixture. Verification before completion observed `git diff --check` and syntax-only `RUSTC_BOOTSTRAP=1 rustc -Z parse-crate-root-only --edition=2021 <file>` exit 0 for all changed Rust files. Rustfmt is unavailable on the path. [Fixture: Synthetic] Lightweight Python applied migrations 0001–0018 on a disposable ext4 WAL database, exercised the source SQL for the Dream predicates, Automate rollback, scope, reopen and receipt cascade, and date range, order and scope for Period Review. SQLite integrity and foreign keys passed. Python zoneinfo independently checked the 167-hour March 2026 Chicago week. This exercised SQLite and the calendar oracle; Cargo type checking, Rust execution and Chromium are pending under the BFCL resource constraint.

After the owner releases the benchmark restriction, run from this worktree. `/tmp` reports tmpfs on this host, so place the WAL fixtures on the checked workspace filesystem. Run the earlier atomic edit commands below as well.

```sh
test "$(findmnt -n -o FSTYPE -T "$PWD")" = ext4 || exit 1
export TMPDIR="$PWD"
cargo test --locked --offline --test evolution_dream_e1_e2
cargo test --locked --offline --test batch_b_dream_consumer queued_dream_cancellation_serializes_with_consumer
cargo test --locked --offline -p cognitive-memory --lib automate_draft_replays_across_connections_and_rolls_back_on_failure
cargo test --locked --offline -p cognitive-memory --lib period_review_partitions_scoped_commitments_across_dst_and_reopen
cargo test --locked --offline -p cognitive-controller --test phase3_slice_a_api
cargo test --locked --offline -p cognitive-controller --test thread_send_api
cargo test --locked --offline --test increment_d_intelligence_depth research_citations_change_diffs_project_boards_reviews_and_career_analytics
cargo test --locked --offline -p cognitive-cli
```

Then use a disposable authenticated controller and browser, select both periods and a non-UTC IANA zone on Research & decisions, and compare the visible source IDs with the API and persisted fixture. Record browser and independent Dot evidence individually.

### Slice B proposal · durable local occurrence consumer

Use the existing controller timer in `crates/controller/src/main.rs`. Start with an explicitly opted-in, typed local briefing/notification recipe. An owner must test and activate the exact definition version before dispatch. Keep legacy unpinned queued runs inspectable and require a new owner-authorized occurrence for execution. Add one versioned migration only when implementing this slice.

1. In an immediate transaction, read eligible rows and pin definition ID, version, scope, normalized inputs, recipe version and authorization/approval digest to a durable occurrence. Use a uniqueness key for definition, scope, version and logical trigger. Scheduled identities include the local occurrence and DST choice, manual requests include a client replay key, and later event support uses the authorized source and event ID. Claim, advance the schedule and persist the receipt atomically. Replays return the existing occurrence. Changed content under a manual or event key conflicts. Definition rollback creates a new version without replaying earlier occurrences.
2. Check global pause, lifecycle, version, activation and exact recipe authority under the same write reservation as the local effect. Pause makes eligible work visible but holds delivery. Cancel, disable and delete retire unstarted occurrences with durable reasons. Stale occurrences from edited definitions stop at the version fence. Explicit resume revalidates before new dispatch and applies the recorded missed-run policy. No external actions qualify for the first recipe. Any later action requiring approval must bind to the exact pinned effect, scope, expiry and effect count and pass the existing policy check at execution.
3. Commit the deterministic local output and notification receipt together with the occurrence. Quiet hours defer delivery while Today shows the due occurrence and reason. Report misses or form one bounded catch-up digest according to existing policy. A dispatch attempt without its authoritative receipt is not a completed run. The recipe performs zero LLM calls. Unsupported or model-dependent recipes remain blocked with a durable reason when inference is unavailable.
4. Verify with a synthetic ext4 fixture, a controlled clock and independent controller connections or lifetimes. Exercise duplicate tick and manual replay, two claimants, restart before and after commit, changed payload and version fences, scope isolation, pause/cancel/revoke, quiet hours, DST and outage catch-up. Compare the reopened occurrence, notification and Today response. No consumer source was added in this patch.

### Preserved routine and responsibility edit slice

[Host: Ubuntu 26.04.1 Workstation] The isolated `lab/agent-features-20261210` worktree started clean at `978519852543f48aa72ab39745fba4b25c972d8f`. The owner-scoped acceptance case is a routine or responsibility edit that survives failure, restart and a stale client retry without corrupting its definition history. Napkin provided the ext4 and reopened-state fixture rules. Systematic debugging traced the first divergent write to the history insert preceding a fallible next-occurrence lookup. Karpathy limits the change to the definition-edit path. Ponytail reuses the existing versions, SQLite transaction pattern and controller routes.

The previous edit path commits a history row before calculating the next occurrence. A valid Feb 29 expression can be outside the 366-day lookup window, leaving a history row at the live version that causes a duplicate-key error on retry. The update can also fail after the insert. Edits now commit the snapshot and draft revision together, and a successful edit repairs any old redundant snapshot at the live version. History lists and delete receipt counts exclude that redundant row while it still shares the live version. The lookahead policy is retained. `PUT /v1/routines/{id}?expected_version=N` and `PUT /v1/responsibilities/{id}?expected_version=N` apply an optional precondition under the transaction and return 422 on a mismatch. Requests without the precondition retain the existing unconditional edit behavior. The precondition covers definition edits only. Lifecycle actions still accept owner requests without a definition version bound to the request.

100x defined a single owner-facing journey from a saved definition through a reopened controller to a rejected stale edit and readable history. Verification before completion was limited to source checks by the owner’s benchmark-prep constraint. [Host: Ubuntu 26.04.1 Workstation] `git diff --check` exited 0, all four edited Rust files parsed with `RUSTC_BOOTSTRAP=1 rustc -Z parse-crate-root-only --edition=2021 <file>`, and SQLite `EXPLAIN` prepared eight changed SQL statements against the routine and responsibility tables from migration 0018 in memory. `findmnt -n -o FSTYPE -T "$PWD"` returned `ext4`. Rust type checking and execution are pending. Rustfmt was unavailable on the command path.

After benchmark prep, run from this worktree on ext4. `TMPDIR` points the disposable WAL fixtures at the checked filesystem.

```sh
test "$(findmnt -n -o FSTYPE -T "$PWD")" = ext4 || exit 1
TMPDIR="$PWD" cargo test --locked --offline -p cognitive-memory --lib definition_edits_leave_no_partial_history_and_recover_legacy_rows
TMPDIR="$PWD" cargo test --locked --offline -p cognitive-controller --test phase3_slice_a_api stale_definition_edits_are_rejected_after_controller_reopen
TMPDIR="$PWD" cargo test --locked --offline -p cognitive-controller --test phase3_slice_a_api
```

[Fixture: Synthetic] Expected outcomes are zero history writes after a failed lookahead or injected update failure, repair of a legacy live-version snapshot after retry, one prior version after reopen, fresh fixture approval required for the edited routine, and no new run or notification. The two authenticated stale PUTs should return 422 after reopen and retain the winning approval boundary, scope, and two-entry history. The existing full API suite covers ordinary pause/resume, cancellation, fixture gating, and notification dismissal.

Slice B remains open. `run_standing_scheduler` ticks standing notes and Dreams. It never reads due routine or responsibility rows and never claims `routine_runs`. `run-now` only writes a manual queue row, with no replay key or definition-version pin. Pause, disable and delete do not retire existing queued rows, and responsibilities report `execution_wired: false`. The separate `evaluate_reminders` store path implements quiet hours and catch-up for daily reminders and has no controller timer caller. It has no routine/responsibility linkage, owner opt-in or cancellation/version fence for those records. An owner-visible follow-up would require explicit opt-in and an atomic, scope-bound, pause-aware occurrence and receipt through the existing timer and notification/Today path. No consumer was added during this edit slice.

## Consolidation

- The candidate is a descendant of GitHub main `15fe101da4cd2c82560b37c13ba997391fdd8e98` and published General AI `37c96f5464bea413d09da3353269f93d9fdac92c`. See the [source and branch inventory](docs/consolidation/README.md). The original local main, earlier candidates, detached patches and the newer schema-18 draft are preserved privately.
- Prism is the canonical Rust dashboard. The General AI worker-backed conversation, task and commitment APIs, notifications, and scoped schema-17 search are integrated. The browser composer still uses its configured controller-local reply path. Browser-to-worker unification remains open.
- The [closure matrix](docs/testing/closure-matrix.json) retains 197 requirements, including 170 required and 27 optional. The [defect register](docs/testing/defect-register.md) retains independent findings and lists the remaining metacognition replay, lease-state verification and remote no-LLM admission checks.

## Verification

[Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] The preserved bundle checksum and all 373 previous candidate file digests matched. The focused schema-17 API suite passed seven tests. The prior 46 failures were reproduced in an isolated user-service runner. Forty-two passed on the first rerun. The remaining four exposed an interview follow-up notice, mobile revalidation notice, Needs Review status region and SSE schema expectation that required repair. After the fixes, all 46 and all 289 unit and integration tests passed, with the live PrismML comparison ignored. Python assurance passed 25 tests, the deterministic evaluation verified seven records, and the matrix validator passed all 197 rows. Rustfmt was unavailable on this host.

[Fixture: Loopback HTTP Wire Test] Chromium exercised bad-secret rejection, sign-in, capture, scoped search and sign-out against a disposable controller and checked the persisted Inbox row. The mock ATS extension completed Greenhouse and Lever and blocked Ashby for owner input. The acquisition audit completed two independently parsed workbook deliveries, including one inference-disabled reuse. The separate pinned-HTTPS audit exercised authorized public research, wrong-digest denial, private-address and redirect denial, budgets, pause, expiry, restart, and byte-identical workbook download.

## Development workflows

Napkin supplied prior scope and restart lessons. Systematic debugging compared prior and current test outcomes to distinguish denied loopback and namespaces from dashboard regressions. Karpathy scoped the fixes to the failing acceptance contracts. Ponytail reused the Rust HTML shell, SQLite store and scoped query. 100x exercised real browser sign-in through persisted capture and the separate acquisition-to-workbook journey. Verification before completion uses the locked workspace run and compares the published revision and tree with the immutable QA build.

## Release and QA

Keep the exact-binary production soak, production deploy, native Pi migration, and independent review open until their own evidence exists. Production services were outside the consolidation work. Private bundles, evidence, build and cleanup manifests stay under ignored `var/`. Carry forward the Dot and Muse originals without editing their findings.
