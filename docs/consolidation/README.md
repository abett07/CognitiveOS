# CognitiveOS consolidation

## Canonical lineage

The integration base is GitHub `main`, `15fe101da4cd2c82560b37c13ba997391fdd8e98`, with the published General AI head `37c96f5464bea413d09da3353269f93d9fdac92c` as a fast-forward ancestor of the candidate. The following pairs were checked with stable patch IDs and tree diffs.

| Original commit | GitHub commit | Difference |
|---|---|---|
| `1b55358` | `cccae68` | Private endpoint redacted in the handoff |
| `5914541` | `47d4788` | Same patch |
| `e4ff83a` | `eee6ef4` | Same patch |
| `8be4b44` | `851f245` | Same patch |
| `0ffc280` | `15fe101` | Same patch |

The tip trees are `f6f6e68d79894b56d92f08dbfaef6b01d8c67ec9` and `1ba189f4498e06c58d3a028e75f77642acfd4e8d` respectively. The only tip difference is the redaction in `HANDOFF.md`. This ancestry preserves the P0 fixes and the P2 synthesis and continuous-run CLI.

## Source dispositions

| Source | Observed revision | Disposition |
|---|---|---|
| Canonical workstation checkout | `0ffc280` | Original local history and unredacted records preserved privately. |
| General AI linked checkout | `b1e4557` / GitHub `37c96f5` | Published series preserves thread send, worker reply and cancellation, task APIs, commitments, and approvals. The schema-17 FTS patch and notifications were integrated with project indexing and workbook payload exclusion. Newer routines source and an untracked schema-18 draft are preserved privately for separate review. |
| Dot refactor checkout | `f101ab6` / GitHub `70b18d2` | Selective Prism workspace integration. The tip differences affect the handoff. The dashboard retains Rust HTML, local CSS, and the project optical SVG. |
| Dot release checkout | `1807d72` / GitHub `ee56993` | Preserved historical release branch and evidence. The canonical branch already contains the P0 series, so the release repair was compared and skipped. |
| Prism interface | `fb4a039` / GitHub `8a842dd` | Earlier Prism state in layout ancestry. |
| Rune interface | `46903c4` / GitHub `b6f58e3` | Rune decisions and compatible workflow improvements carried through Prism. |
| Quiet Intelligence | Local `eb259f4` / GitHub `6aafb08` | Local branch reverts the milestone. GitHub preserves the earlier interface and separate schema 17 approach. Copied the product and design contracts with provenance. Preserved the alternative implementation on its existing branch. |
| Detached time authority checkout | `1b55358`, dirty | Preserved tracked edits and the independent patch. Compared against server-time auth/RPC changes in `47d4788`. |
| Detached completion replay checkout | `1b55358`, dirty | Preserved tracked edits and the independent patch. Compared against R3-01 completion idempotency in `47d4788`. |
| Detached gated lease checkout | `1b55358`, dirty | Preserved tracked edits and the independent patch. Compared against H-01 gated claims and registered-worker fixtures in `47d4788`. |
| Detached mutex checkout | `1b55358`, dirty | Preserved tracked edits and the independent patch. Compared against H-04 fail-closed locking in `47d4788`. Added Prism entry points use that same lock helper. |

The Prism integration keeps the General AI cancellation and reply APIs and adds scoped recent workbook tasks in the dashboard. The browser composer still uses the configured controller-local reply path. The separate worker-backed JSON thread path has its own acceptance tests. The [Quiet Intelligence contract](../design/quiet-intelligence.md) records the remaining browser-to-worker journey.

## Evidence and release gates

- The [engineering matrix](../testing/closure-matrix.json) retains all 197 requirements and its existing verdicts. The [defect register](../testing/defect-register.md) records independent Dot and Muse dispositions separately from engineering claims.
- Dot's original 197-row audit, screenshots, reproduction logs, and historical binary manifests remain private. The workstation Muse P3 material is a partial record. The original separate-VM audit was unavailable to this session.
- Candidate results apply to the workstation and the exact source tested. Historical Pi or Chromium receipts retain their original source revisions. Independent candidate retest and release approval remain open.
- The canonical Git index was aligned with the reconstructed candidate after verifying the source manifest. The previous main and reflog-only commits remain in private references and bundles. The private checkpoints stay outside publication.
- Previously reported vault and showcase locations were outside the visible workspace. Their contents remain outside this consolidation.

## Canonical layout

Rust code and shared tests live in `crates/` and `tests/`. SQLite revisions live in `migrations/`. Synthetic test data lives in `fixtures/`. The browser extension lives in `extension/`, and operator tooling lives in `scripts/`, `configs/`, and `deploy/`. See the [architecture overview](../architecture.md), [design contract](../design/quiet-intelligence.md), [testing runbook](../testing/harness-runbook.md), and [threat model](../threat-model.md). Workstation evidence, bundles, and build outputs stay under ignored `var/` and `target/`.
