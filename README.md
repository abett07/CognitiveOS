# CognitiveOS v3

Sovereign, single-owner, Rust-first distributed personal intelligence across two local devices:
- **Persistent Controller (`cognitive-controller`):** Raspberry Pi 4B (8 GB ARM64) — single-writer SQLite WAL memory, System 0 deterministic policy & approvals, durable lease-fenced task queue, optional System 1 low-bit CPU inference.
- **Executive Worker (`cognitive-worker`):** Ubuntu 26.04.1 LTS Workstation (Ryzen 5 7535HS + RTX 4050 Mobile 6 GB VRAM) — System 2 local inference, sandboxed deterministic tools, browser/ATS automation, and engineering sandboxes.
- **Operator CLI (`cogctl`):** Submit goals, inspect verified artifacts and digests, manage approvals, and trigger emergency `global_pause`.

## Project layout

| Path | Purpose |
|---|---|
| `crates/` | Controller, worker, CLI, policy, memory, inference, API, and the Rust-rendered dashboard |
| `migrations/` | Ordered SQLite migration history |
| `tests/`, `fixtures/`, `evals/`, `examples/` | Integration tests, synthetic fixtures, evaluation data, and benchmark drivers |
| `scripts/`, `justfile` | Local assurance, build, backup, and deployment tooling |
| `extension/` | Chromium extension |
| `configs/`, `deploy/` | Configuration and systemd examples |
| `docs/` | Architecture, design, test contracts, audit reports, and runbooks |
| `var/` | Ignored local data, checkpoints, and test output |

Find the requirements in the [master specification](CognitiveOS_v3_Coding_Agent_Master_Prompt%20%281%29.md), engineering status in the [197-row closure matrix](docs/testing/closure-matrix.json), and independent audit dispositions in the [defect register](docs/testing/defect-register.md). The integrated implementation was tested at `3bdb2e252011b5c8d5fca0ff2df478567a20132e`. The [consolidation inventory](docs/consolidation/README.md) records source revisions, known gaps, and publication status. See the [architecture](docs/architecture.md), [threat model](docs/threat-model.md), [frontend design](docs/design/workspace-layout-study.md), and [assurance runbook](docs/testing/harness-runbook.md).

## Build and test locally

From the checkout, use a Rust toolchain with Cargo, Python 3 and the dependencies described in the [compatibility matrix](docs/compatibility-matrix.md). Use the committed lockfile. The offline commands assume the project dependencies are already cached.

```sh
cargo check --locked --offline --workspace --jobs 2
cargo test --locked --offline --workspace --jobs 2 --no-fail-fast
python3 -m unittest discover -s tests -p 'test_*.py'
python3 scripts/validate_closure_matrix.py
```

For an isolated owner session, keep the controller database and staging directory on local ext4 and bind the development listener to loopback. Use a unique local secret through `COGNITIVE_AUTH_TOKEN` and synthetic inputs. Keep live databases, credentials, resumes, vault files, model weights, and raw QA evidence out of Git. The controller owns authoritative state and approval. Global pause, scope checks and lease fencing apply across worker restarts.

## Local career preparation and interview briefs

[Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]. These owner CLI commands prepare local records with inference unavailable. They do not submit applications or fetch job URLs. The extension and remote career API are unfinished.

```sh
cargo build -p cognitive-cli --offline
./target/debug/cogctl career-profile-import --file fixtures/ats/candidate_profile.synthetic.json
# Copy profile_id from the output:
./target/debug/cogctl career-prepare --profile-id PROFILE_ID --job fixtures/ats/lever_distributed_runtime.json
# Copy snapshot.snapshot_id from the output:
./target/debug/cogctl interview-brief --snapshot-id SNAPSHOT_ID
# Delete a source profile and its derived snapshots/briefs:
./target/debug/cogctl career-delete --profile-id PROFILE_ID
```

The brief JSON includes `editable_markdown`, the exact résumé digest and its saved application ID. Missing experience becomes a preparation question. Confirmed profile updates create new versions and preserve historical applications until their sources are deleted. Unknown or sensitive form answers pause in the returned field plan; the mock workflow below also persists them in Needs Review. Fit is a literal skill-coverage measure, not a hiring probability. Import only profile facts the owner has verified; importing a web or model claim does not establish its truth. Use synthetic data for development, keep real résumés out of Git, and keep the database on local ext4 storage.

Deleting a source removes derived database records and search entries. Older backups require retained tombstone replay before retrieval; this does not promise secure physical erasure of SQLite pages or backup media. No standalone brief file is exported automatically.

### Run the synthetic ATS workflow

Start with a snapshot prepared from one of the three bundled ATS fixture jobs. All interactions run through the local CLI.

```sh
./target/debug/cogctl career-mock start --profile-id PROFILE_ID --snapshot-id SNAPSHOT_ID
./target/debug/cogctl needs-review
./target/debug/cogctl career-mock inspect MOCK_ID
./target/debug/cogctl career-mock revise MOCK_ID VERSION answers.json
./target/debug/cogctl career-mock approve MOCK_ID VERSION PREVIEW_SHA256
./target/debug/cogctl career-mock submit MOCK_ID VERSION --lose-receipt
./target/debug/cogctl career-mock reconcile MOCK_ID VERSION
```

Use the most recent `draft.version` after each successful change. The answers file is a JSON map of fixture field IDs to strings. For the Lever fixture and bundled synthetic profile, use `{"sponsorship_needed":"no"}`. Revision replaces the full map of owner overrides. Approval expires after 15 minutes. The lost-receipt option simulates an accepted submission whose acknowledgment never reached the caller. Reconcile checks the existing fixture receipt. Dashboard rows point to the local CLI for decisions.

### Standing note classification

Use `cogctl standing-note register --schedule schedule.json --note PATH` on the controller host. The registration freezes the note contents. The schedule file takes `first_due_ms` and `expires_ms` as Unix timestamps in milliseconds, plus an `interval_minutes` and a lifetime `max_runs`. Set `quiet_utc` to null or provide `start_minute` and `end_minute` measured from UTC midnight. A window can cross midnight.

Start the authenticated controller with `--standing-tick-seconds 30` to queue eligible occurrences automatically, or run `cogctl standing-note tick` locally. Use `standing-note status ID` to see the last queued goal and `standing-note stop ID` to stop future occurrences. Already queued tasks retain their state.

After downtime, the next allowed tick queues the latest due occurrence. Global pause and quiet hours defer dispatch, and a pending or suspended task keeps its schedule from queueing another occurrence. The existing worker handles inference, authorization and artifact verification.

For event-driven review, add `--on-review-request` at registration. Submit a local observation with `cogctl standing-note observe event.json`. Use the returned registration ID in `standing_id` and a Unix timestamp in milliseconds in `observed_ms`.

```json
{"kind":"review_requested","event_id":"review-001","standing_id":"REPLACE-WITH-REGISTRATION-ID","correlation_id":"owner-session-1","observed_ms":1796688000000}
```

Replaying an identical event returns `accepted: false`. Reusing its ID with different content is an error. A tick can dispatch five seconds after the latest event or thirty seconds after the first event in a continuous burst. Quiet hours, pause, run caps and an unfinished previous run can defer dispatch further. The interval sets the minimum time between dispatches. Use `standing-note status ID` to inspect pending review. Each run classifies the note frozen at registration.

### Owner memory commands

On the controller host, use `cogctl --database PATH memory record fact.json` with a fact such as the following.

```json
{"scope":"notes.local","subject":"workshop","relation":"opening day","statement":"Monday","source_ref":"owner-note-12","expires_at_ms":null}
```

Use `memory lookup notes.local workshop "opening day"` to see the current answer and its sources. Active sources must agree on the exact statement. Conflicting claims are returned for review with a null answer. Use `memory record corrected.json --replaces ID` to correct a source and `memory forget ID` to delete it. Use `memory search notes.local Monday --max-bytes 2048` for a bounded JSON export of ranked matches. Idle consolidation refreshes cached contexts in batches. Run `memory consolidate` to process one eligible batch manually.

Older backups can retain deleted text. Keep retained deletions available separately, restore in isolation, and replay them successfully before serving a restored database. Reconcile any reported existing artifact with the archive before retrying. Offline archives require separate handling. Automatic backup expiry and a retention schedule are still pending.
