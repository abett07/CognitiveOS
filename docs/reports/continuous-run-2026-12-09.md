# Single continuous runtime execution (P2) — 2026-12-09

One single continuous run through the system's ordinary execution path, same
originating goal throughout: unfamiliar table task → capability-gap detection →
durable external research → bounded synthesis → protected holdout evaluation →
exact-digest approval → original-goal resumption → verified XLSX artifact →
no-LLM reuse on unseen inputs.

[Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic task, Live HTTPS research]

## Result: YES — completed end-to-end in one run (672 ms, 0 LLM calls, 0 tokens)

Evidence: `var/audit-evolution/continuous-run-2026-12-09.json` (disposable run DB:
`var/continuous-run-2026-12-09/controller.db`), artifact:
`var/audit-evolution/continuous-run-2026-12-09.xlsx`. Spec:
`docs/reports/continuous-run-spec-2026-12-09.json`.

## Provenance chain (all linked, one originating goal)

| Link | Value |
|---|---|
| Originating goal ID | `goal-f7e494a61ac2e695` |
| Task ID | `task-f5a867901f3c2631` |
| Spec SHA-256 | `e90908f4086a4b0a19c21b074c011d4a933b813cd565e4637733d67698ccd7dc` |
| Capability gap ID | `gap-100e22c651f06a45` (`table_to_xlsx_extractor`, skill, research-eligible) |
| Research grant digest | `bf1b741f677272284068c80261c921daf4623e8f73cad47c0c0d82ecc18ce30a` |
| Research evidence | `https://raw.githubusercontent.com/BurntSushi/rust-csv/master/README.md`, revision SHA-256 `d9b838c5fc5d0519bac4dc4d7d2ed433d1baa73812f6e4eba080f4395407a1aa`, 2,632 bytes, 1 attempt, passage `with support for Serde.`, retrieved 2026-12-09 (ms `1796881227168`) |
| Synthesized candidate ID | `synth-expense-normalizer-v1` (`expense_table_normalize_to_xlsx`, `synth-v1`) |
| Candidate / program digest (SHA-256) | `8d4b984cad416972d8201d3f6f267616ffa1a5242e4bc4899071fc47e821af1c` — identical to the 1b55358 bounded-synthesis experiment |
| Approval digest | same `8d4b984c…` (exact-digest; wrong digest denied) |
| Artifact ID | `xlsx-task-task-f5a867901f3c2631` |
| Artifact SHA-256 | `baaf37bfd22a14b16573b637f3ae54c52b7d119f59ad916a2a8417a7354a94bd` |
| Artifact bytes / verified cells | 4,470 bytes / 26 cells (independent Python stdlib OOXML parse) |

## Per-stage measurements

| Stage | ms | Notes |
|---|---|---|
| submit (ordinary `submit-note`) | 193 | goal + task created |
| gap detection (real `cognitive-worker --no-llm`) | 45 | task `blocked` / `acquisition_pending`, gap recorded |
| research authorize | 15 | digest-bound grant; wrong-digest authorize denied |
| research (pinned-IP HTTPS fetch) | 75 | 1 attempt, evidence delivered |
| synthesis + holdout + promotion | 112 | search itself 93 ms; 160 candidates, 1,042 expansions, 8 single-op refutations, 5 CEGIS refutations; registry revision 1 |
| exact-digest approval | 30 | wrong-digest approve denied; task `queued` |
| resumption (real worker, `--no-llm`) | 141 | task `completed`, workbook published atomically |
| artifact download + independent verify | 53 | SHA-256 == receipt; 26/26 recovered cells == normalized table; 0 formulas |
| no-LLM reuse | 3 | 8 unseen inputs (see below) |
| **Total** | **672** | peak RSS 9,512 → 18,960 KiB (cogctl process); synthesis RSS 18,624 → 18,704 KiB; LLM calls 0, tokens 0 |

Program (7 ops, reproduced exactly from 1b55358):
`SelectColumns[date,merchant,amount,category]` → `NormalizeCurrency[amount]` →
`NormalizeDate[date]` → `NormalizeCategory[category]` → `TrimCells` →
`Deduplicate[date,merchant,amount,category]` → `FillMissing[category=uncategorized]`.

## Holdout evaluation (protected set, search never saw it)

5 passed / 0 failed / 1 abstained of 6; latencies 38, 45, 30, 51, 50, 22 µs.
H6 (ambiguous slash dates) abstained explicitly, never guessed.

## Artifact (originating task's own table, normalized by the promoted program)

| date | merchant | amount | category |
|---|---|---|---|
| 2026-09-14 | Northwind Books | 23.40 | books |
| 2026-09-18 | Café Münchner ☕ | 4.50 | food |
| 2026-09-21 | Taxi Ångström | 31.00 | transport |
| 2026-09-22 | Corner Market | 12.99 | food |
| 2026-09-25 | NoCat Corner | 5.00 | uncategorized |

Duplicate dropped, bad-date row dropped (1/7 invalid < 50%), missing category filled.
Provenance cell in the workbook binds `task:<task>|input:<input-sha>|program:<program-digest>`.

## No-LLM reuse on unseen inputs (fresh datasets, not holdouts)

7 passed / 0 failed / 1 abstained of 8; latencies 23–84 µs per input.

| Case | Variation | Result |
|---|---|---|
| reuse-column-order | different column order | pass |
| reuse-date-formats | `3 Apr 2026`, `2026/05/06`, `19/05/2026` | pass |
| reuse-missing-unicode | missing amount/category + `Bäckerei ☕`, `Librería Ñandú` | pass |
| reuse-duplicates | 3× duplicates | pass |
| reuse-unexpected-types | int/float amounts, `GROCERIES`, invalid rows dropped (2/5 < 50%) | pass |
| reuse-ambiguous-dates | `04/05/2026`, `07/08/2026` | **explicit abstention** |
| reuse-negative-amounts | `-$12.50`, `-€3.25`, `TRANSPORT` | pass |
| reuse-empty-rows | empty row + whitespace cells | pass |

Reuse loads the promoted program from the durable registry by exact digest and
runs it as pure data (`apply_program`); no inference backend exists in that path.

## Glue built (minimal; all through the ordinary dispatch path)

- `crates/contracts`: `SYNTH_TABLE_CAPABILITY` / `SYNTH_TABLE_VERSION` /
  `SYNTH_TABLE_CANDIDATE_ID` constants.
- `crates/cognition/src/skill_acquisition.rs`: `CandidateAssessment.artifact_content_json`
  (optional, `serde(default)` — old checkpoints still load) holds the digest-bound
  program JSON.
- `crates/cognition/src/bounded_synthesis.rs`: `program_from_digest_bound_json`
  (SHA-256 must equal the bound digest; `deny_unknown_fields` parse).
- `crates/worker/src/lib.rs`: `normalize:<capability>` directive routing in the table
  branch (unknown capability fails closed; inactive defers via the ordinary gap path)
  and the `expense_table_normalize_to_xlsx` execution arm (digest-verified program,
  DEF-004-verified XLSX pre-check, full digest in the backend id).
- `crates/memory/src/lib.rs` + `asda_store.rs`: `CompletionWorkbookKind`,
  `synthesized_program_json` loader, `approve_synthesized_acquisition`
  (research-evidence + Verified-state + exact-digest gates, same as builtin approval),
  and registry-active checks in approval revalidation and workbook publication —
  a revoked synthesized skill can no longer dispatch or publish.
- `crates/controller/src/lib.rs`: `build_normalized_completion_workbook` — frozen input
  → extract → apply program (abstention fails the completion, never a partial table)
  → typed XLSX → independent Python verification → atomic publication.
- `crates/cli/src/continuous_run.rs` + `crates/cli/src/main.rs`: `cogctl continuous-run`
  (orchestrates the production entry points in sequence with one provenance record)
  and the standalone `acquisition synthesize` / `acquisition approve-synthesized` arms;
  `acquisition run-research` / `download-workbook` refactored onto the same helpers.

## Incident during this run (found and fixed, not hidden)

The first execution reached resumption (stage 7) and the worker failed with
`storage or IO error: incomplete input` — a SQLite parse error from a malformed
SQL statement introduced by this work: the workbook-publication gate in
`complete_task_with_workbook` was missing one closing paren for the outer
`SELECT EXISTS(` after the new `OR` branch. Fixed (one paren), verified by the
existing R3-01 idempotency test, binaries rebuilt, and the run re-executed from
a fresh disposable DB. The evidence above is from the clean second run; the
first run's partial DB was discarded.

## Verification commands (all on Gypsy)

- `cargo test --offline --jobs 2 --test bounded_synthesis_generalization` — 6 passed
- `python3 scripts/audit-acquisition-research.py` — all guards green, workbook verified
- `python3 scripts/audit-table-acquisition.py` — builtin flow green
- `cargo test --offline --jobs 2 --workspace --no-fail-fast` — **236 passed, 0 failed, 1 ignored (116 binaries), identical to the 5914541 baseline**
- `python3 scripts/validate_closure_matrix.py` — **PASSED, 197 rows, denominator unchanged**
- `cogctl --database <fresh-db> --sandbox-root <dir> continuous-run --spec docs/reports/continuous-run-spec-2026-12-09.json --evidence-out <evidence.json> --artifact-out <artifact.xlsx>` — re-runnable
