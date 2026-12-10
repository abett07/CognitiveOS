# CognitiveOS v3 handoff

The canonical checkout is the repository root. Read [AGENTS.md](AGENTS.md), the [task board](docs/task-board.md), and the [master specification](CognitiveOS_v3_Coding_Agent_Master_Prompt%20%281%29.md). Use one writer per worktree.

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
