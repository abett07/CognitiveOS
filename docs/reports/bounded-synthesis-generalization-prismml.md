# Bounded novel skill synthesis, real generalization, PrismML standing research

Mandate B Phases 3–5. [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic],
except the PrismML comparison, which is [Fixture: Live HTTPS].

## What was built

- `crates/cognition/src/bounded_synthesis.rs` — bounded synthesis engine:
  restricted, data-only transformation language (`TrimCells`,
  `SelectColumns`, `RenameHeaders`, `NormalizeDate`, `NormalizeCurrency`,
  `NormalizeCategory`, `FillMissing`, `DropEmptyRows`, `Deduplicate`,
  `AggregateSum`, `ValidateSchema`); best-first beam search (depth ≤ 8,
  beam 48, candidate budget 16,384) with CEGIS refutation logging;
  explicit abstention when invalid drops exceed 50% of input rows or a
  date is ambiguous; pure evaluator that cannot be modified by candidates
  (programs are `serde(deny_unknown_fields)` data — no shell, no code
  generation, no unrestricted generated scripts).
- `tests/bounded_synthesis_generalization.rs` — Phase 3 + 4 acceptance.
- `tests/prismml_baseline_release.rs` — Phase 5 acceptance (live check,
  `#[ignore]`d so the offline suite stays hermetic).
- Evidence: `var/audit-evolution/bounded-synthesis-2026-12-09.json`,
  `var/audit-evolution/bounded-generalization-2026-12-09.json`,
  `var/audit-evolution/prismml-baseline-2026-12-09.json`.

No files owned by other workstreams were edited. `crates/memory/src/asda_store.rs`
and `crates/tools/src/asda_vertical_slice.rs` were already dirty from the
acquisition/workbook workstream and were only read, never modified. `HANDOFF.md`
is also dirty from another worker and was not edited; this report is the
milestone record instead. The 197-ID closure matrix was not touched.

## Phase 3 — Bounded novel skill synthesis

Task: a table transformation no existing recipe satisfies. The builtin
`table_to_xlsx/v1` recipe only extracts a pipe/CSV table and encodes it; it
cannot normalize dates, currencies, or categories, dedupe, or reorder by
header name. Gap proof: all 8 grounded single operations were refuted on
the train set (`single_op_refutations: 8`).

Search result (measured, `cargo test --test bounded_synthesis_generalization`):

| Measure | Value |
|---|---|
| Kind | **synthesized** (genuinely new procedure) |
| Program (7 ops) | `SelectColumns[date,merchant,amount,category]` → `NormalizeCurrency[amount]` → `NormalizeDate[date]` → `NormalizeCategory[category]` → `TrimCells` → `Deduplicate[date,merchant,amount,category]` → `FillMissing[category=uncategorized]` |
| Program digest (SHA-256) | `8d4b984cad416972d8201d3f6f267616ffa1a5242e4bc4899071fc47e821af1c` |
| Candidates evaluated | 160 |
| Expansions attempted | 1,042 |
| Composition refutations (CEGIS) | 5 (e.g. `row 1 col 2: got '$12.50', expected '12.50'`; `row 4 col 3: got '', expected 'uncategorized'`) |
| Synthesis time | 124 ms |
| Train examples | 2/2 passed |
| Peak RSS (test process VmHWM) | 4,676 → 6,596 KiB across the synthesis run |
| LLM calls / tokens | 0 / 0 (pure function; `cognitive-cognition` has no inference dependency) |

The found program differs in op order from any hand-written composition
(normalization before trimming, fill-missing last), which is the search's
own result, not a restatement of an authored recipe. Evaluator isolation is
asserted in-test: train examples are serialized before search and compared
afterwards, and hostile program JSON (unknown op, extra field) is rejected
by deserialization.

### Outcomes recorded separately

| Kind | Case | Result |
|---|---|---|
| `ExistingCapability` | trim-only task | single op satisfies it |
| `PredefinedRecipe` | identity task | builtin `table_to_xlsx/v1` route applies; program is empty |
| `Composition` | select + rename task | first composition candidate tried, zero refutations |
| `Synthesized` | expense normalization above | 5 refuted composition candidates before success |
| `ModelProposalUnqualified` | model-suggested JSON, untested | recorded only; activation always denied |

Acquisition of the one predefined recipe is **not** claimed as autonomous
discovery or novel procedural learning anywhere in this report.

## Phase 4 — Real generalization

Protected holdout set (6 unseen datasets; the search never received them):

| Holdout | Variation | Result |
|---|---|---|
| H1 | different column order | pass |
| H2 | alternative date formats (`12 Mar 2026`, `2026/04/01`, `28/02/2026`) | pass |
| H3 | missing optional values + Unicode (`Café Münchner ☕ 日本語`) | pass |
| H4 | duplicate records (3×) | pass (deduped to 1) |
| H5 | unexpected types (integer/float amounts, `GROCERIES` alias) + invalid rows (bad date, bad amount; 2/5 dropped, < 50%) | pass |
| H6 | ambiguous slash dates (`05/06/2026`, `06/07/2026`) | **explicit abstention** (2/2 rows invalid > 50%; no guessed output) |

Totals: **5 passed / 0 failed / 1 abstained out of 6**; holdout latency
66, 69, 44, 81, 82, 36 µs per example (378 µs total).

After authorized promotion (real ASDA registry path in-test: quarantine →
independent holdout verification → exact-digest activation; wrong-digest
and global-pause activation both denied), the promoted program was re-run
on all holdouts with **all LLM inference disabled**: 5/6 passed, 1
abstained, identical digests, **0 LLM calls, 0 tokens**. The promoted
program is data executed by the pure `apply_program` function, so an LLM
call is structurally impossible in that path, not merely avoided.

Spreadsheet artifact: H3's synthesized output was fed through the existing
verified `build_typed_xlsx_from_rows` + DEF-004 path: workbook SHA-256
`954785318c9460cea00439a3e7ea40c630e23361c5ecac7411d3dee97dcdd1e0`,
3,596 bytes, 13 recovered cells, Unicode merchant and canonical values
verified. Ragged input and >50%-invalid input abstain (unit-tested).

## Phase 5 — PrismML standing research

**There is no standing PrismML release watcher configured in this repo.**
No watcher config, timer, or job exists (repo-wide grep for `watcher` /
`prism` finds only docs and the T-007 pin). This phase therefore ran the
bounded manual comparison the handoff calls for, through the qualified
Rust-controlled HTTPS boundary (`fetch_public_https_pinned`: pinned IP,
`--connect-to`, TLS verification, 512 KiB / 30 s caps, no redirects).

| Item | Value |
|---|---|
| Official channel | `https://github.com/PrismML-Eng/llama.cpp/releases` |
| Fetch | `https://api.github.com/repos/PrismML-Eng/llama.cpp/releases?per_page=5`, HTTP 200, body SHA-256 `f81d6d6a3143ce13c1c9fdd3e12d6ee1d534e56f14ba62f642cb7b7c90cce093`, 26 assets on latest, 0.62 s, content tagged untrusted |
| Baseline (T-007 pin) | `prism-b12335-2a9effa`, published 2026-12-08T04:18:11Z |
| Latest release | `prism-b12335-2a9effa`, published 2026-12-08T04:18:11Z |
| Newer release? | **No — baseline IS the latest release** |
| Capability delta | None identified in this comparison |
| Hardware applicability | Current 4B PTQ1_0 fits the RTX 4050 (1,181–1,235 MiB resident per T-007); no change indicated. 27B PTQ1_0 (5.58 GiB) still cannot fit fully on the 6,141 MiB RTX 4050 (upstream-verification R9); Pi 4B has no Vulkan/CUDA path for PrismML kernels and is unaffected. |
| Recommendation | **No action**: remain pinned to `prism-b12335-2a9effa`. Nothing downloaded, replaced, or activated. |

Bounded evaluation proposal for a future newer release: read its notes for
PTQ1_0/PQ2_0 kernel, Vulkan, or Bonsai-format changes (no download); if a
change is claimed, re-run the isolated T-007 smoke script against the new
pin in a scratch directory and compare cold/warm latency, tok/s, and VRAM
against the T-007 baseline; owner approval required before any download
over the approval bound, pin change, or production replacement. Large
model-weight downloads, production inference replacement, and experimental
runtime activation remain out of scope without separate approval.

## Verification commands (all on Gypsy, `[Host: Ubuntu 26.04.1 Workstation]`)

- `cargo test --offline --jobs 2 -p cognitive-cognition --lib bounded_synthesis` — **5 passed**
- `cargo test --offline --jobs 2 --test bounded_synthesis_generalization` — **6 passed**
- `COGNITIVEOS_LIVE_PRISMML_CHECK=1 cargo test --offline --jobs 2 --test prismml_baseline_release -- --ignored` — **1 passed** (live HTTPS)
- Per-crate suites not depending on the broken crate, re-run after the
  incident below: `cargo test --offline --jobs 2 -p cognitive-cognition
  -p cognitive-tools -p cognitive-contracts -p cognitive-policy` —
  **cognition 5 passed, tools 9 passed, contracts/policy 0 tests, 0 failed**
- Full workspace suite: **BLOCKED by another worker's in-progress edit,
  not by this work.** `cargo test --offline --jobs 2 --workspace --locked
  --no-fail-fast` exits 101: `crates/inference/src/lib.rs` (modified
  2026-12-09 19:43:16 CST, after this worker's passing runs at 19:37–19:38)
  adds a `pub fn complete_chat` inside a trait impl (`E0449` visibility
  qualifier not permitted; `E0407` not a member of trait
  `InferenceBackend`). That file is owned by another workstream and was
  **not** edited here per the conflict rule. The coordinator should have
  the inference worker repair it, then re-run the two integration test
  files above (they need the root package, which depends on
  `cognitive-inference`). The 197-ID matrix validator still passes (see
  below).
- `python3 scripts/validate_closure_matrix.py` — **PASSED: 197 rows
  (§21: 136, Extended: 61), denominator unchanged**
- `git diff --check` — clean. `rustfmt`/`clippy` are not installed on the
  host (per HANDOFF), so formatting could not be machine-checked.

## Blocked / open

- **Workspace suite blocked by another worker's inference edit** (see
  Verification above): `crates/inference/src/lib.rs` does not compile
  (`E0407`/`E0449` on `complete_chat`). Not touched here; needs the owning
  worker's repair, then a re-run of the two integration test files.
- No standing PrismML watcher exists; standing monitoring is still an open
  item (this phase delivered the one-shot comparison + the bounded proposal,
  not a watcher — creating a watcher/scheduler is a separate approval).
- Holdout authorship independence is structural (search never receives
  holdouts; evaluator inputs are clone-compared) but the same worker
  authored both the engine and the holdout tables; a second-party holdout
  set would strengthen the claim.
- `HANDOFF.md` was not updated because another worker's edits are
  in progress there; the coordinator should fold this milestone in.
