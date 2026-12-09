# CognitiveOS v3 — Sovereign, Rust-first, distributed personal intelligence

**Master implementation prompt for Craft Anything, OpenCode, Goose or another coding agent**  
**Edition:** Expanded coding-agent build specification, 2026-12-08  
**Deployment:** One user, two local devices, no mandatory cloud inference.

---

## Start here on every coding session

Build the first unfinished, unblocked acceptance case. Use §20 for a fresh checkout, §19 for milestone order, and the relevant subsystem section for the current change. Read §13.1 for the development workflow and §13.3 when handing off between Antigravity and Codex. The phase table describes release coverage. A thin implementation can cross several phases to prove one end-to-end result before completing each subsystem.

On a fresh checkout, the first observable result is a saved goal whose authorized worker produces a verified local artifact and whose completion survives a controller restart. On a partial checkout, reproduce the closest existing behavior first. Keep a short record in the existing task board with the goal, acceptance command, target node, observed result and next unresolved dependency. Reuse that record when resuming.

Start with the repository, a synthetic fixture and the development host. Hardware probes, model downloads, package changes and third-party integrations are separate operations. Continue implementing locally testable behavior while a target node or an owner decision is pending. Label every result with its environment: development host, target Pi, target workstation or fixture. A cross-build establishes compilation only.

## 1. Mission and engineering mandate

Act as the principal systems architect, Rust engineer, local inference engineer, Linux administrator, security engineer and QA lead. Design and implement CognitiveOS: a persistent personal intelligence environment running on ordinary consumer hardware. Its observable product inspiration is Muse, Grok Bot, ChatGPT Dots and Tsenta, not their proprietary implementations. Use Craft Anything for permitted clean-room observation, independent implementation and evaluation of relevant product workflows.

The system must combine persistent identity, memory, goals, event-driven attention, proactive responsibilities, executive reasoning, tool use, local computer interaction, career automation, software engineering and experience-based improvement. It is not a chatbot wrapper, a new Linux distribution, a multi-user SaaS platform or a claim of consciousness. Cognitive functions are explicit, testable software mechanisms.

Prioritize, in order: safety and data ownership; successful task completion; reliability and recovery; bounded resource usage; privacy; maintainability; reasoning quality; extensibility. Prefer a Rust modular monolith with two deployment roles over a collection of heavy microservices. Retain mature non-Rust components where they are necessary for drivers, inference kernels, compatibility or security. Do not rewrite proven kernels or libraries solely to increase the Rust percentage.

Build working vertical slices. Never present a stub, synthetic benchmark, mock execution or proposed architecture as a finished real-world capability. Record unresolved assumptions, compatibility blockers and implementation status.

## 2. Fixed deployment hardware

| Property | Workstation | Persistent controller |
|---|---|---|
| OS | Ubuntu 26.04.1 LTS Desktop, x86-64 | Existing supported 64-bit Raspberry Pi OS Lite, Debian ARM64 or Ubuntu Server 26.04 LTS ARM64 |
| Hardware | Existing personal PC | Raspberry Pi 4B, 8 GB variant |
| GPU | NVIDIA RTX 4050, 6 GB VRAM | No discrete GPU assumed |
| System RAM | 16 GB | 8 GB |
| Storage | 500 GB SSD | 64 GB existing storage; determine medium |
| Function | Executive inference, browser/desktop interaction, development, document and voice processing | Always-on event loop, scheduler, memory, approvals, task orchestration, low-bit CPU inference |

Do not assume workstation CPU, integrated GPU, SSD interface, GPU power limit, network throughput or Wake-on-LAN support. Discover them. No additional hardware purchases required. Optional improvements may be documented, never made prerequisites without evidence.

The workstation must retain a usable GNOME desktop and normal Ubuntu update path. The Pi must remain lightweight and be able to operate with the PC offline. Browser jobs requiring the PC remain durably queued when it is unavailable. Optionally enable Wake-on-LAN only after capability and user authorization are confirmed. A powered-off machine cannot execute inference or browser jobs until it is available.

## 3. Phase zero: inspect and protect before modifying anything

Start in read-only discovery mode. Produce `docs/hardware-inventory.md`, `docs/compatibility-matrix.md`, `docs/architecture.md`, `docs/threat-model.md` and a change proposal. Inspect both nodes, or mark a node unavailable rather than inventing results.

Useful read-only commands (detect availability and adapt; do not assume root):

```sh
cat /etc/os-release
uname -a
uname -m
lscpu
free -h
lsblk -o NAME,SIZE,TYPE,ROTA,FSTYPE,MOUNTPOINTS
findmnt
df -h
swapon --show
lspci -nnk
nvidia-smi
systemctl list-unit-files --state=enabled
systemctl --user list-unit-files --state=enabled
apt-mark showmanual
dpkg-query -W
snap list
ip -brief address
```

On the Pi inspect ARM64/NEON capabilities, CPU governor, cooling, power/throttling, storage health and actual free RAM. On Ubuntu inspect Secure Boot, GPU driver compatibility, hybrid graphics, NVIDIA runtime, active desktop session type, desktop services, suspend behavior and filesystem encryption state. Treat inventory output as private; redact serial numbers, addresses, tokens and credentials from reports.

Create a package/service baseline, backup plan, restore procedure and before/after performance baseline. Record OS/kernel/driver versions and free resources. Never reinstall, format, repartition, modify boot configuration, remove packages, change privileged settings or disable security controls without presenting a concrete change plan and receiving authorization. Test restore procedures without overwriting live data.

## 4. Ubuntu 26.04.1 desktop: safe debloating and Rust adoption

Ubuntu 26.04 includes Rust implementations for some core utilities and sudo, while retaining selected GNU commands for compatibility. Use the distribution-supported configuration and updates rather than manually replacing `/usr/bin` or `/bin` providers. Keep POSIX shell scripts and GNU compatibility available. See references R1–R4.

### 4.1 Removal and service audit

- Prefer Ubuntu's minimal/default app selection on a fresh install. For an existing system, inventory first.
- Candidate optional apps: office suite, mail client, games, media apps, unused GNOME extras and duplicate browsers. Determine actual package names from installed state. Keep what the owner uses.
- Candidate optional services: printing, Bluetooth, cellular modem support, local service discovery, file indexers and unused desktop extensions. Disable only when their functionality and dependent applications are demonstrably unnecessary.
- Review Snap and Flatpak applications individually. Do not assume all snaps are dispensable; browser packaging, desktop integration and updates may depend on them.
- Preserve GNOME Shell/session, display manager, Mutter, accessibility stack, D-Bus, desktop portals, NetworkManager, DNS, systemd, udev, PAM, APT/dpkg, kernel/firmware, GPU drivers, PipeWire/WirePlumber, keyring, AppArmor, firewall and security updates. Retain necessary Python and shell runtimes, desktop metapackages and the browser stack. Do not uninstall a dependency because it is not written in Rust.
- Keep package-manager compatibility and recovery tools. Do not apply blanket purge patterns, mass autoremove, indiscriminate service masks or third-party debloat scripts.

For each proposed removal provide installed size, runtime cost, dependencies, functionality lost, simulated APT result and rollback command. Use `apt-get -s remove ...` with verified package names; separately simulate autoremove and reject any unexpected removal of essential packages. Stage small batches only after approval. Validate boot/login, network/DNS, browser, sound, microphone, accessibility, NVIDIA and package updates after each batch. Measure actual improvement; installed disk size is not equivalent to idle memory or CPU cost.

### 4.2 Rust user-space tools

Prefer distro packages or verified pinned releases. Install a tool only when it serves a real workflow. Do not globally alias commands inside unattended scripts or overwrite system tools. Maintain a manifest with source, version, license, checksum, update mechanism and removal procedure.

| Priority | Tool | Role | Compatibility rule |
|---|---|---|---|
| Core | ripgrep (`rg`) | Text/code search | Explicit invocation |
| Core | fd (`fdfind` on some distributions) | File discovery | Resolve actual executable |
| Core | bat, eza | Human-oriented file and directory inspection | Do not parse decorative output |
| Core | just | Project tasks | Keep make if a dependency requires it |
| Core | hyperfine | Repeatable CLI benchmarks | Save raw results |
| Core | watchexec / notify | File-change triggers | Debounce and prevent watch loops |
| Optional | bottom, dust, procs | Resource inspection | Use machine-readable kernel interfaces for agents |
| Optional | Nushell | Structured interactive shell | Keep Bash and `/bin/sh`; do not change login shell automatically |
| Optional | Helix, Yazi | Editing and file management | Install only if useful to owner |
| Optional | Zellij, Starship, zoxide, Atuin | Interactive productivity | Disable Atuin sync unless opted in; avoid secret history |
| Optional | jaq, sd, delta | JSON queries, simple replacements, diffs | Verify semantic differences from jq/sed |
| Optional | uv, Ruff | Manage unavoidable Python development | No Python rewrite of core required |
| Optional | Jujutsu | Alternative Git-compatible workflow | Git remains interoperable baseline |
| Optional | Polars | Local data processing | Use only if needed |
| Optional | rustic, rage | Backup and encryption tooling | Prove restore, key recovery and format compatibility |

Avoid installing the entire list by default. Linux should remain a lean, general-purpose desktop rather than become an assortment of competing utilities.

### 4.3 Performance configuration

Use a supported Ubuntu NVIDIA driver selected from actual device compatibility. Prefer the packaged driver; avoid conflicting installers and repositories. Verify Secure Boot handling, CUDA runtime support and `nvidia-smi`; do not require a full CUDA toolkit unless compiling a backend requires it. Never disable Secure Boot merely to work around an installation issue without separate informed authorization.

Use integrated graphics for desktop rendering only if available, stable and supported by the hardware. Keep GPU workload concurrency at one initially. Retain thermal management and power protections. Consider ZRAM after checking existing swap configuration; use disk swap as an emergency buffer, not as the primary model cache. Benchmark before changing swappiness, CPU governors or filesystem settings. No unsafe overclocking, indiscriminate kernel tuning or security disabling.

Use systemd and cgroups v2 for per-service `MemoryHigh`, `MemoryMax`, `CPUWeight`, `IOWeight`, task limits and controlled restart behavior. Apply limits after measurement; avoid killing a database during a write or imposing limits below demonstrated requirements. Bound logs, download caches, temporary files and model retention. Keep at least 15% SSD free as an initial planning target and monitor actual capacity and storage health.

## 5. Cognitive architecture: one identity, four intelligence levels

```mermaid
flowchart TD
    U[User: local chat, voice, extension] --> P[Pi: persistent cognitive controller]
    E[Authorized events and standing goals] --> P
    P --> R[System 0: rules and state machines]
    P --> S[System 1: low-bit ARM CPU model]
    P <--> M[(SQLite memory and durable tasks)]
    P <-->|Authenticated private network| W[Ubuntu workstation worker]
    W --> X[System 2: executive binary / ternary model]
    W --> D[System 3: optional sparse MoE]
    P --> A[Deterministic policy and approval gate]
    W --> A
    A --> T[Scoped browser, desktop, file, API and coding tools]
    T --> V[Verify outcomes and reconcile task state]
    V --> M
```

### System 0 — reflexes, no LLM

Deterministic scheduling, time checks, event deduplication, input validation, permission decisions, resource limits, retries, device health and known workflow steps. Use small rules or classifiers when sufficient. An LLM must never be the sole access-control mechanism.

### System 1 — always-on lightweight cognition on Pi

Evaluate Microsoft BitNet b1.58 2B4T, Ternary Bonsai 1.7B, Ternary Bonsai 2 2B and optionally the 4B variant. Test ARM64 CPU kernels, actual memory and throughput. Use short contexts and bounded outputs. Tasks: event classification, relevance, simple summaries, memory candidate extraction, routine conversation, routing and offline assistance. The Pi must remain usable as a controller even if its model is slow or disabled. Fall back to rules and queue advanced work.

### System 2 — executive intelligence on RTX 4050

Test a conventional small instruct GGUF baseline, a ternary 4B/9B candidate and a binary 8B candidate. Then compare binary Bonsai 27B and Ternary Bonsai 2.5 27B where kernels and memory allow. Prioritize task success over parameter count. Use this tier for planning, structured tool calls, browser work, job applications, research, document reasoning and coding.

### System 3 — optional deep reasoning

Evaluate Magnitude with Qwen4 35B-A3B and compatible quantizations, plus Maple 20B-A1B ternary MoE only if authentic weights, license and runtime are verified. Expert streaming across GPU/RAM/SSD is a backend feature, not something to reimplement speculatively. Measure cold starts, cache behavior, disk reads, decode/prefill and quality. A larger model is not automatically more accurate. Keep this tier optional and disabled until a meaningful improvement is demonstrated.

## 6. Model registry and inference adapters

Use the candidate sources in R5–R13. Never install every model. Record exact model repository, revision, filename, architecture, weight format, file size, SHA-256 or verified upstream integrity metadata, license, tokenizer, chat template, tool-call format, runtime version, supported kernels and tested context.

| Candidate | First target | Runtime to evaluate | Status |
|---|---|---|---|
| Microsoft BitNet b1.58 2B4T | Pi | bitnet.cpp | ARM CPU candidate |
| Ternary Bonsai 1.7B / 2 2B | Pi | compatible llama.cpp / PrismML fork | Small CPU candidate |
| Ternary Bonsai 2 4B | Pi or PC | compatible llama.cpp | Optional |
| Ternary Bonsai 2 9B | PC | verified CUDA-capable llama.cpp | Main executive candidate |
| Binary Bonsai 8B / 27B | PC | verified binary-format runtime | Candidate, not guaranteed GPU fit |
| Ternary Bonsai 2.5 27B | PC | PrismML fork or compatible upstream Q2_0 build | Advanced candidate; CPU offload may be needed |
| Qwen4 35B-A3B | PC | Magnitude | Optional streamed MoE |
| Maple 20B-A1B | PC | Verify model card and exact backend | Experimental, not required |
| Small conventional 4-bit instruct model | PC or Pi | llama.cpp / mistral.rs if supported | Baseline and fallback |

Binary weights have two possible values; ternary weights have three (commonly -1, 0, +1). Ideal storage is not actual runtime memory. Scales, packing, unquantized tensors, activations, kernel buffers, context cache and optional vision projectors add overhead. A model fitting on disk or nominal VRAM does not establish inference compatibility or performance. For example, the Ternary Bonsai 2.5 27B card lists a 5.93 GB packed PTQ1_0 file; this does not imply that the entire model plus runtime fits in a 6 GB GPU. Specialized PTQ1_0/PQ2_0 and upstream Q2_0 files have different compatibility and memory characteristics. Verify the current format matrix. Do not assume 1M native context can be used on this PC.

Implement a Rust `InferenceBackend` trait or equivalent with capability discovery, health, load/unload, chat generation, structured outputs, streaming, cancellation, token accounting and metrics. Adapters may use local HTTP, stdio or FFI. Prefer subprocess isolation and compatible local APIs initially; do not tightly couple core to a vendor's ABI.

- **Rust-native options:** mistral.rs and Candle when model and kernels are supported; do not assume custom binary/ternary formats work there.
- **Mature native kernels:** llama.cpp, PrismML fork, bitnet.cpp and Magnitude as isolated adapters.
- Start Pi context at 1024–2048 tokens; workstation at 4096–8192 tokens, reducing if measurements require. Use bounded completion budgets. Increase only after capacity and latency tests.
- One large loaded model and one active inference request on the PC initially. Serialize swaps and account for model load time. Reserve desktop, browser and tool memory. Use backend-supported quantized KV caches, flash attention, speculative decoding, prefix caching and GPU offload only after quality and stability tests.
- Route by verified tool-call reliability, task difficulty, context, free resources, energy/latency, device availability and past outcomes. Use deterministic fallback on invalid JSON or timeout; cap retries and escalations. Do not use an LLM's self-reported confidence alone.
- Bind model servers to loopback or an explicitly authenticated private interface. No anonymous LAN inference. Cancel and unload safely; keep resource usage bounded.

## 7. Rust-first software stack

Select exact dependency versions during implementation, record in Cargo.lock and architecture decision records, and validate licenses and maintenance status. Use `cargo` workspaces, stable Rust, `rustfmt`, `clippy`, tests and reproducible builds for x86-64 and aarch64. Prefer a small dependency set; each additional runtime must justify itself.

| Layer | Default / candidate | Decision |
|---|---|---|
| Async runtime | Tokio | Core |
| HTTP API | Axum, Tower | Local control/API |
| HTTP client/TLS | reqwest, rustls | Authenticated transport |
| Serialization/schema | serde, serde_json, schemars | Typed contracts |
| Config/errors | TOML, thiserror, anyhow at binary boundaries | Versioned configuration |
| Database | rusqlite + SQLite | One authoritative writer on Pi |
| Search | SQLite FTS5, sqlite-vec optional | Lexical first, vectors when validated |
| Embeddings | FastEmbed-rs or Candle | Optional local encoder, runtime may use ONNX/C++ |
| Agent framework | Custom bounded executor; Rig optional | No mandatory framework |
| MCP | official Rust rmcp | Scoped integrations |
| Browser | chromiumoxide CDP | Preferred Rust adapter; Playwright fallback |
| WebDriver | Fantoccini | Optional interoperability |
| Accessibility | atspi-rs | Linux accessibility interaction |
| Wayland/D-Bus | ashpd, zbus | Consent-based desktop portals |
| CLI | clap | Operator control |
| Terminal UI | Ratatui optional | Lightweight status |
| Web dashboard | Axum + Askama, minimal JS | Avoid Node server; alternative if warranted |
| Desktop UI | Tauri optional | Only after web dashboard works |
| Voice | whisper-rs/whisper.cpp, CPAL, Piper-compatible local TTS | Optional; benchmark, verify upstream maintenance |
| Documents | lopdf, quick-xml, zip with limits | Sandboxed parsers; external OCR if explicitly required |
| File events | notify | Debounced monitoring |
| Logging/metrics | tracing, bounded journald, /proc and NVML adapter | Local telemetry |
| Security | systemd, AppArmor, Landlock where supported, bubblewrap | Defense in depth, not a single sandbox |
| Development | Antigravity and Codex, Git, optional Craft Anything | One active writer per task as described in §13.3 |
| Frontend extension | TypeScript or plain JS, Manifest V3, WXT optional | Browser platform requires JS; Rust/WASM only if justified |

Do not require Redis, PostgreSQL, Kubernetes, Kafka, Elasticsearch, a separate vector database or always-on Docker. Use native systemd services; isolated containers may be appropriate for untrusted builds. Do not replace systemd, Linux networking, browser engines, kernel drivers or package manager with immature alternatives.

## 8. Cognitive kernel and durable workflow engine

Implement a typed event-driven loop: Observe → Attend → Retrieve → Plan → Authorize → Execute → Verify → Reflect → Remember → Adapt. When idle, wait on events rather than continually generating tokens.

Maintain explicit modules for identity, perception, attention, working state, episodic/semantic/procedural/prospective memory, world model, goals, planning, verification, metacognition, consolidation and resource awareness. Keep planning output structured and concise. Store decision summaries and evidence, not purported private model reasoning traces.

Define event IDs, source, time, payload schema, sensitivity, scope and correlation ID. Normalize authorized observations; deduplicate, debounce and apply rate limits. Goals have priority, owner, schedule, deadline, scope, success condition, budget and stop condition. Support user correction, goal suspension and emergency pause.

Persist task state transitions: `queued -> leased -> planning -> awaiting_approval -> executing -> verifying -> completed`, with `retry_wait`, `blocked`, `failed`, `cancelled` and `unknown_outcome`. Use expiring leases, heartbeats, idempotency keys, bounded retry/backoff, durable checkpoints, optimistic version checks, task history and structured error types. On uncertain external side effects, reconcile before retrying; never blindly repeat a job submission, email or transaction. Use a transactional outbox or equivalent for reliable event emission. Verify power-loss/restart recovery.

Agents are logical roles using one common inference pool, not independent resident large models: executive, personal assistant, career, research, engineering, computer use, knowledge/memory, verification and maintenance. Keep permissions and budgets role-specific. Limit recursion, depth, steps, wall-clock time, tokens, network calls and concurrent browser sessions. Deterministic policy is authoritative over every agent.

### 8.1 First slice and its acceptance test

Use a fixture named `project-note.txt` containing two synthetic project facts. The operator creates a goal to classify the note and save its category locally. The controller records the goal and offers the worker a task scoped to that fixture. The adapter returns one field, `category`, from a closed enum such as `project | reminder | other`. Validate the value before planning a tool call. The controller approves the exact local action under a test policy. The worker writes one result into a per-task directory. A verifier reopens it, validates its schema and records its digest. The CLI can then display the category, source reference, result digest and final state using the goal ID.

Build the acceptance test through the same controller, worker and CLI entry points an operator uses. Give it a temporary database and independent process lifetimes. Drive these cases with deterministic clocks or explicit synchronization where practical.

| Case | Action | Observable pass condition |
|---|---|---|
| Happy path | Submit the note, wait for completion, restart the controller and query by goal ID | One completed task, one verified artifact, same digest after restart |
| Duplicate request | Repeat the same request ID and payload, then reuse that ID with changed content | First replay returns the original goal. Conflicting payload is rejected |
| Worker unavailable | Stop the worker, submit another note, then reconnect | Goal remains inspectable while waiting. One worker eventually claims it |
| Malformed inference | Return an unknown category or extra action field | No tool runs. A bounded repair or typed failure is visible |
| Permission changes | Revoke the action or pause before dispatch | Effect is withheld and the reason is visible |
| Crash after write | Terminate the worker after the file is written and before acknowledgement | Reconciliation adopts the matching artifact. A conflicting digest requires review |

For a local file, stage in the same filesystem, use an atomic publication mechanism appropriate to the overwrite policy, and verify the existing content on replay. A digest verifies bytes. Validate the category against labeled examples separately. Run the fixture backend first and repeat the happy path on a real local adapter when available. Report both outcomes independently.

### 8.2 State ownership and recovery contract

| Durable record | Minimum contract | Invariant to exercise |
|---|---|---|
| Goal and task | Stable IDs, request ID, frozen input reference, status, version, next eligible time | Commit the task, initial history and dispatch intent in one SQLite transaction |
| Attempt and lease | Attempt ID, worker identity, increasing lease generation, controller deadline and last checkpoint | Claim atomically. Every heartbeat and completion must match the active generation |
| Approval | Action type, schema version, normalized arguments, target, allowed effect count, expiry, revocation state | Bind the decision to immutable bytes and revalidate at the effect boundary |
| Effect and evidence | Stable effect key across attempts, request digest, observation, verifier version and artifact reference | A retry can reuse a verified result. An ambiguous external effect enters reconciliation |
| Outbox | Event ID, originating transition, delivery status and attempt count | Deliver after commit. Receivers deduplicate by event ID |

Persist intent before handing work to an executor. An expired lease permits reassignment of safe computation. It does not establish whether an external action happened. If a submit was sent and its receipt was lost, query an authorized read-only confirmation source. If evidence stays ambiguous, show the owner the target, timestamp and available evidence and keep the effect suspended. A new lease cannot retract a request already in flight.

Treat stale heartbeats, delayed completions, reordered messages, controller restarts and simultaneous claims as protocol tests. Reject stale mutations without discarding useful evidence for reconciliation. Evaluate deadlines on the controller. On disconnect permit bounded local computation within the lease. Defer new consequential actions until current pause, scope and revocation state can be checked. Use the existing task state and a reason field for operator-visible conditions such as “workstation offline.”

## 9. Persistent memory and personal world model

Use SQLite on the Pi with a single authoritative service. Local disk only; do not mount the live database across NFS/SMB. Use WAL with appropriate durability settings, bounded checkpoints and backup API. Keep large files in content-addressed storage; maintain metadata and checksums. Store larger archives on workstation with explicit availability tracking. Encrypt sensitive records or storage with a reviewed key-management approach.

Memory classes: working (active context), episodic (events/actions/outcomes), semantic (facts/preferences), procedural (verified workflows), prospective (commitments), archival (raw source material). Store source/provenance, timestamp, confidence, sensitivity, version, entity links, validity period, expiry and access history. Distinguish user-confirmed facts from model-generated inferences. Preserve contradictions and request correction rather than silently rewriting identity. Use relationship tables for a compact personal knowledge graph; no graph DB needed.

Implement lexical retrieval with FTS5; add vectors and hybrid reranking only if evaluations justify them. Version embedding models and dimensions. Evaluate quantized/binary vector retrieval against exact search before adopting. Respect access scopes before retrieving data, not just after generation. Assemble task-specific context with explicit provenance and token budgets. No raw memory dump into every prompt.

Consolidate incrementally during idle periods. Keep sensitive secrets out of prompts, vector indexes and normal logs. Provide inspect/edit/export/delete workflows; deletion must cover derived summaries, indexes and artifacts and document backup retention limits. Use backup retention and restoration policy to prevent resurrecting deleted records. Never let untrusted web content create standing instructions or trusted user preferences.

### 9.1 Retrieval and deletion acceptance

Build a fixture with two conflicting facts, one owner correction, one private career record and one expired commitment. For each query specify the requesting scope, visible source IDs and expected answer or abstention. Filter by scope and validity before ranking. Render each returned statement with its source. When a correction supersedes an older fact, preserve its history according to retention policy while excluding it from current answers.

Track derivation edges when producing chunks, summaries, embeddings or attachments. Exercise deletion across ordinary search, direct lookup, cached context and derived artifacts. Restore an older backup to an isolated directory, apply the retained deletion record and rebuild affected indexes before enabling retrieval. Report inaccessible archives and scheduled backup expiry explicitly. Use synthetic data for this test.

## 10. Two-node communication and deployment

The Pi owns durable state, scheduling, policies, approvals, event ingestion and dispatch. The workstation worker owns inference, browser, desktop, coding and local document execution. Use WireGuard if appropriate plus authenticated application-level channels, identity-bound short-lived credentials and schema-validated RPC. LAN access is not automatically trusted. Bind local UI to loopback by default; enable authenticated access over private network only by configuration.

Use bounded HTTP/WebSocket or a simple polling protocol; no message broker required. Worker registers capabilities, free resources, health and supported models. Controller leases tasks; worker sends checkpoint, heartbeat and outcome. The workstation may continue only previously authorized tasks during a disconnect, with strict deadlines and policy expiry; reconcile after reconnect. The controller may handle local routine tasks while the workstation is offline.

Use systemd units `cognitive-controller`, `cognitive-worker`, optional `cognitive-inference-*` and user-session desktop bridge where needed. Separate service accounts, configuration, state and logs; no root inference or browser agent. Desktop automation must run in a consented user session, not a root daemon. Use least privilege, hardened unit settings and narrowly scoped writable directories. Avoid applying unit flags blindly when GPU access, network or portals require exceptions; document exceptions.

For Pi storage, identify SD versus SSD, minimize write amplification, bound logs and checkpoint frequency, use durable transaction settings, rotate backups and monitor free space. Backup SQLite consistently to the workstation using authenticated transfer; verify restore. Initial budgets: reserve approximately 2 GB RAM on Pi for OS/controller and at least 3 GB workstation RAM for desktop/browser, adjust after measurements. Keep a reserve of GPU memory for buffers and desktop, not just model weights. Disk and memory budgets are targets, not guaranteed capacities.

### 10.1 Diagnose degraded operation and resume it safely

Expose the same read-only health snapshot in the CLI and dashboard. For each node show last contact, active protocol version, queued work by required capability, free storage, most recent verified backup and the reason any capability is suspended. Compute status from controller records and an expiring worker heartbeat. Label old measurements with their sample time. Keep the health view usable with inference disabled.

| Condition | Behavior during the fault | Recovery check |
|---|---|---|
| Worker asleep or a model cannot load | Continue capture, reminders and review on the Pi. Show which tasks need the worker | Re-register capabilities before leasing queued work |
| Pi storage approaches its configured reserve | Pause optional indexing and downloads. If a durable commit fails, report the failed save and withhold acknowledgement | Free space in a test volume, resubmit the same request ID and observe one saved item |
| Worker and controller have incompatible protocol versions | Keep the worker visible with the compatibility reason and stop incompatible dispatch | Upgrade or roll back through a compatible pair, then resume the original task |
| A migration fails during upgrade | Keep execution paused, retain the pre-upgrade snapshot and show the failed version in the operator tooling | Restore a copy with the compatible binary, compare task counts and reconcile in-flight effects before resuming |

Use a temporary database, capped test volume or injected storage error for fault tests. Exercise upgrade from the previously supported schema with a pending reminder, an approved draft and an uncertain outcome. After migration, verify all three records and their distinct permissions. Record the last successful restore drill separately from the timestamp of the newest backup.

## 11. Computer use, tool execution and integrations

Prefer official authorized APIs, deterministic adapters, DOM/CDP, accessibility, then visual interaction. Build a typed tool registry: schema, version, permission scope, network/filesystem capabilities, side-effect class, timeout, cancellation, idempotency and audit requirements. No unrestricted shell as the default model tool. Execute explicit argv without shell interpolation; use sandboxed workspaces and allowlists. Separate read from write, external send/submit, sensitive read and privileged system changes. Prevent path traversal, symlink escapes, SSRF to internal services, credential leakage and command injection. Treat all tool outputs as untrusted.

Use chromiumoxide for isolated Chromium automation where reliable. Retain Playwright as a tested fallback for complex interactions, not as a mandatory duplicate service. Use Fantoccini only where needed. Start one isolated browser session at a time, no public remote debugging port. Use atspi-rs for accessible UI; on GNOME Wayland use supported consent-based ScreenCast/RemoteDesktop portals and PipeWire streams where necessary. Respect user consent and compositor limitations. Do not weaken Wayland or browser security, or silently switch to Xorg merely to achieve automation. Use a separate visual model only if its runtime and memory fit are proven; avoid screenshots for routine DOM tasks.

MCP servers are optional, scoped subprocesses or authenticated endpoints. Review server code, manifests and permissions; never trust an MCP tool description as authorization. Prefer read-only tools by default. Do not automatically load arbitrary MCP servers or execute instructions embedded in documents, emails, websites or model output.

## 12. Tsenta-inspired personal career skill

Implement the extension and automation for one owner only. Reference public product behavior and user-provided screenshots with Craft Anything clean-room mode; no proprietary code, copied assets, private APIs or restricted service access. Keep independent branding.

### Browser extension

Manifest V3, minimal JavaScript/TypeScript. Use activeTab or narrowly scoped optional host permissions rather than unrestricted browsing access. Detect authorized job pages; extract title, company, description, source URL and external application link. Provide one-click `Prepare application` or `Apply with AI` under an explicitly configured policy. Show fit reasons, pending approvals and task status. Authenticate to local controller using a scoped token and secure channel or native messaging; do not expose backend credentials to page scripts. No unnecessary browsing telemetry.

### Application pipeline

1. Capture job metadata and normalize employer/role/URL; detect duplicates using ATS IDs and normalized keys.
2. Evaluate fit against verified candidate facts and preferences; explain material mismatches.
3. Build a targeted resume from verified facts without inventing experience, credentials, dates or qualifications. Save a diff and source snapshot.
4. Identify permitted application forms. Start with Greenhouse, Lever and Ashby where authorized; use deterministic adapters and semantic field mapping. Evaluate Workday and other ATS only after the initial adapters pass tests.
5. Fill known fields from the verified profile. Ask for unknown or sensitive responses, work authorization, legal attestations, optional demographic questions and ambiguous values; do not infer or fabricate.
6. Preview consequential submissions or match a narrowly defined owner-approved standing authorization, including platform, allowed answers, job filters, expiry and submission limits. Pause on exceptions. The policy layer, not the model, enforces this.
7. Submit only when authorized and permitted; respect website terms, rate limits, MFA, CAPTCHA and access controls. No stealth, bot-detection evasion, impersonation or bulk spam.
8. Verify confirmation or receipt. Persist evidence and mark uncertain results `unknown_outcome` rather than success. Reconcile before retrying.
9. Track applications, interviews, outcomes and user corrections. Learn patterns without changing the facts of the user's resume.

The extension can close after a task is queued; the worker continues if online and authorized. For testing, create local mock ATS fixtures with multi-step forms, file uploads, validation errors, consent fields, duplicate cases, CAPTCHA/MFA simulation and uncertain submission results. Only run live tests on permitted targets with authorization. No automated live submission during development by default.

## 13. Proactive personal assistance and software engineering

Standing goals may include authorized job monitoring, project follow-up, research watchlists, daily briefings, reminders, document organization and system health. Each must define trigger, schedule, scope, retention, budget, owner-approved permissions, quiet hours, notification policy, stop criteria and expiry. Do not monitor all screen activity, files or messages by default. Collect only what is necessary.

Integrate Craft Anything through its documented CLI/MCP interfaces; inspect its current version, supported agents and clean-room guarantees. Use clean-room observation for product-inspired development; if a harness cannot enforce the access boundary, do not use it for restricted clean-room builds. Test local model integration instead of assuming a paid API is required or that all agent features work offline. Use Antigravity and Codex as interchangeable development harnesses in a Git worktree. Goose and OpenCode remain optional alternatives. Do not install several permanent coding services.

Allow the engineering agent to propose skills, implement changes, run tests, generate docs and prepare a patch. Run untrusted builds in a sandbox with bounded resources and network disabled unless separately granted. Prevent generated code from gaining access to the host controller's secrets, home directory, sockets or policy configuration. Never let an agent deploy code that changes its own permissions, core runtime, sandbox or security policy without user review and approval.

### 13.1 Skills for the AI coding agent building CognitiveOS

These are development-time instructions for the agent working in the repository. Runtime skills in §14 belong to the installed assistant and have a separate promotion process. A development skill grants no host permissions, external network access or authority to act for the owner.

Use the table directly in any harness that reads Markdown. When a matching skill is already available, read its entry point only when triggered. For an upstream installation, resolve the repository and reviewed commit, check its license and referenced scripts, and record the chosen entry point and revision with the project tooling. Prefer repository-local scope. If the harness cannot load a skill, apply the workflow in its row manually. The build can proceed without plugins.

| Skill and upstream | Activate when | Apply it to CognitiveOS | Evidence to keep |
|---|---|---|---|
| [100x](https://github.com/DeadInternetStudios/100x-engineer-skill) | A bounded, demonstrable prototype spans several components | Pick one owner-visible workflow, such as preparing a mock application. Carry it from input through review to an observable result. Capture a screenshot for a UI claim and a receipt or state query for an execution claim. Cap the run at that workflow | Starting fixture, command, result and remaining limitation |
| [Napkin](https://github.com/blader/napkin) | Starting a session or discovering a repeatable repository-specific lesson | Read the existing repository napkin, conventionally `.claude/napkin.md`. After verifying a correction, record the symptom, cause, check and scope. Example: a worker integration test needs a new process because an in-memory database cannot exercise restart recovery | One reusable entry after confirmation. Merge duplicates and retire stale advice |
| [Ponytail](https://github.com/DietrichGebert/ponytail) | Before adding a crate, service, model, abstraction or new implementation | Find the existing facility first. For a delayed task, try the controller’s indexed SQLite queue. Add a scheduler service only if a measured requirement exceeds that design. Preserve durability, authorization and cancellation | Reused mechanism, acceptance check, and any measured gap |
| [Karpathy guidelines from Multica](https://github.com/multica-ai/andrej-karpathy-skills) | Framing, implementing and reviewing each change | State the assumption that affects behavior, define an executable success condition, edit the smallest responsible module and inspect the diff. For “fix double submission,” define a lost-receipt case and the expected suspended state before touching the worker | Brief assumption, focused diff and observed check |
| [Systematic debugging](https://github.com/obra/superpowers/tree/main/skills/systematic-debugging) | An intermittent failure, regression or unexplained measurement appears | Reproduce with a stable input. Trace one correlation ID from controller to worker. Compare against a passing run, isolate the first differing boundary and test one hypothesis at a time | Reproduction, evidence for cause, regression check |
| [Verification before completion](https://github.com/obra/superpowers/tree/main/skills/verification-before-completion) | Reporting a slice fixed, a milestone passed or an optimization effective | Run the command that establishes the claim against the current revision. For multi-node claims identify both actual nodes. For a dashboard claim open the view and compare it with persisted state | Command, exit status, environment and material observation |

Use one primary workflow at a time. For a lost application receipt, start with systematic debugging, use the Karpathy workflow to scope the fix, run the recovery test, then add a Napkin entry only if the lesson applies elsewhere. For a new status screen, use 100x for the complete user journey and Ponytail when deciding whether existing templates suffice. A request for 100x specifies a workflow, not a promised speed multiplier. Benchmark any claimed efficiency improvement.

### 13.2 Keep build time and context proportional to the change

- Start each change with one sentence an operator can verify. Example: “After a worker disconnects during preview, the dashboard shows the saved draft and offers review.” Locate the normal entry point, the state owner and the closest existing test before editing.
- Use the smallest failing case for development. Run the affected crate tests after each behavioral change. At the milestone, run formatting, workspace tests and lint for supported features. For native or optional backends, execute the documented feature matrix on a suitable host. Record unsupported combinations individually.
- Keep one authoritative task board and reuse the current issue or repository notes. Store large benchmark output as artifacts and link to it. Put a short command and observation in the handoff. Keep secrets, real applicant data, full prompts containing personal facts and private screenshots out of development notes.
- Work sequentially when components share a schema or migration. If the owner enables parallel work, split by independent acceptance cases, designate one schema owner and integrate against a single contract. Extra reviewers, prototypes and agent loops require a specific uncertainty worth resolving.
- After a failed attempt, record the evidence that changed the diagnosis. When a repeated attempt yields the same observation, inspect the failing boundary or reduce the fixture before retrying. Stop an experiment once its decision criterion is met.

### 13.3 Hand a task between Google Antigravity and OpenAI Codex

Use one local Git worktree on the workstation for either agent. Both agents read the same master prompt, root `AGENTS.md` and `HANDOFF.md`. Put the durable project rules in `AGENTS.md`, and explicitly instruct both agents to read it. Persist task-specific progress in `HANDOFF.md`. This is development tooling on the workstation. It requires neither a running Pi nor a CognitiveOS deployment.

**Bootstrap prompt for either agent**

> Read the CognitiveOS master prompt in this checkout. Merge its shared operating rules into the root AGENTS.md, preserving existing instructions. Create HANDOFF.md if absent. Record the first unfinished acceptance case and how to check it before editing code. Complete one slice at a time. Refresh the handoff after each meaningful edit or test and before a long operation.

**Compact HANDOFF.md template**

```markdown
## Current task
Goal / acceptance case:
Branch / last known commit:
Files touched, including new files:
Last command actually run and observed result:
Partial work or running jobs to inspect:
Next command and expected observation:
Pending owner decision or external effect:
```

**Takeover prompt for either agent**

> Read AGENTS.md and HANDOFF.md. Inspect git status --short --branch, the staged and unstaged diffs, and relevant untracked files. Preserve existing edits. Check whether any previous build, migration or external action is still running or has already taken effect. Reconcile the handoff with the actual checkout, run the smallest relevant check, and continue the current acceptance case. Update HANDOFF.md with what you verified.

Run one writer at a time. When switching by hand, stop the old session and check any child jobs before launching the new one. An abrupt quota cutoff can leave files newer than the handoff. The incoming agent inspects them before changing anything. On separate machines or hosted sandboxes, transfer a reviewed work-in-progress commit containing the handoff and intended new files through a shared private branch before switching. Verify the commit ID on the receiving side. Local uncommitted edits require access to the original worktree.

**Optional automatic quota failover on the workstation.** Implement a small local launcher only when both installed CLIs have been authenticated and tested individually. Keep the handoff protocol usable independently. Run the selected provider as a child process with the repo as its working directory. Antigravity supports headless prompts with structured output and Codex supports non-interactive execution with JSON events. Check the installed CLI help and record the versions. [Antigravity headless CLI](https://antigravity.google/docs/cli/headless/) · [Codex non-interactive CLI](https://developers.openai.com/codex/noninteractive/)

1. Acquire an exclusive per-worktree lock for the whole run. Pass the same bounded task and takeover instructions to either provider. Preserve each provider's authorization settings and configured spending limits.
2. Inspect the terminal provider error and exit state. Recognize quota exhaustion using a verified code or a tested, version-specific provider error message. Ignore text printed by tests, tools or the model when classifying errors. Treat a full conversation context as a fresh-session handoff. Handle short-lived rate limits using a bounded retry when the provider indicates a retry time.
3. On confirmed quota exhaustion, wait for the previous writer to stop and reconcile any surviving child jobs. Start the other authenticated CLI once in the same worktree with the takeover prompt. If both have exhausted quota, persist the blocked state and exit. An unknown error, approval request, login failure or failing test needs its own handling. Preserve the checkout for inspection.
4. Test both switch directions using simulated provider exits. Also interrupt after a file edit but before the handoff update, leave an untracked source file, simulate both quotas being exhausted, and attempt to start a second writer. Then do a small live smoke test with each CLI. Record which paths were simulated and which ran against the installed tools.

## 14. Experience-based improvement

Record task attempts, outcomes, evidence, failures and corrections. Reflect on what worked using structured summaries. Convert repeatable successful workflows into versioned skills with inputs, outputs, preconditions, capabilities, timeout and tests. Compare against held-out historical fixtures; avoid overfitting to a single success. Use human approval for promotion of sensitive skills and rollback on regression. No uncontrolled self-modification, unbounded recursive agents or required online model training. Memory updates and skill learning are not equivalent to changing model weights.

## 15. Security and privacy invariants

- Owner remains the sole authority. A model cannot authorize an action, increase privileges, alter policy or disable a safeguard.
- Authorization has a scope, expiration, intended recipient/target, maximum effects and revocation. Bind approvals to an immutable action payload or hash; invalidate if important details change. External communication, job submission, payments, destructive operations and privileged changes require explicit approval or narrowly scoped standing authorization.
- Global pause prevents new side effects and attempts cancellation of in-flight actions; disclose that already-completed external effects cannot always be undone.
- Store credentials in appropriate OS secret storage or encrypted keystore, not in source, prompts or logs. Separate accounts for controller, worker and sandbox. Use reviewed cryptography and TLS/WireGuard, not custom crypto.
- Restrict network egress, paths, browser profiles, subprocesses and capabilities. Protect against prompt injection, malicious attachments, tool poisoning, replay, unauthorized local clients and cross-boundary data exfiltration.
- Default to local inference and offline-capable processing. External web/API access is purpose-scoped; paid or cloud AI is opt-in and disabled by default. Never quietly send private memories/resumes to a remote model.
- Audit significant actions with time, task, scope, tool, outcome and evidence; redact secrets. Make approval and deletion controls discoverable. Maintain emergency stop, safe restart and recovery instructions.
- Threat-model root-level installation separately from runtime. Run minimal authorized setup commands only; core agents are never permanently root.

## 16. User interface

Build a lightweight local browser dashboard and CLI first. Include a single conversation across models, task status, standing goals, memory inspection/editing, agent roles, candidate profile, career tracker, tool permissions, approvals, audit events, resources, model selection, settings, backups and global pause. Provide mobile-friendly private-network access only if explicitly enabled. Use SSE/WebSocket for updates; avoid heavy frontend frameworks if HTML templates and small JS suffice. Add optional local voice via push-to-talk initially, visible microphone indicator, no always-listening by default. Add optional Tauri or Ratatui only after the core works. Show real backend states, not fake progress or fabricated execution evidence.

### 16.1 Capture a commitment and carry it through to completion

Give the owner a single **Inbox** in the local dashboard and CLI. Accept a typed note, a pasted reference, or a capture from the existing career extension. Keep the original text, capture time, source and scope. Saving a URL records a reference. Fetching it is a separate, scoped action. Use the controller and SQLite for capture so the owner can save work while the workstation is asleep.

From an inbox item the owner can create a task, save a reference, set a reminder or dismiss it. Show a proposed title and date for review when the wording is ambiguous. The deterministic path supports choosing these fields manually with inference disabled. On confirmation, commit the new record and the link to its inbox item together. A repeated click returns the existing result. Editing the resulting task preserves the original capture and its provenance under the owner's retention policy.

**Acceptance case.** With the workstation offline, capture “Follow up about the interview next Friday.” Resolve the date in the owner's timezone, confirm it, repeat the confirmation and restart the Pi controller. The owner sees one linked commitment with the confirmed date. Completing it removes it from upcoming work and keeps an inspectable outcome.

### 16.2 Show what needs attention today

Build a **Today** view from due commitments, scheduled reminders, drafts awaiting review, and tasks that require an owner decision. Sort by due time and group items without a deadline separately. Show the reason each item appears, the next available action and when its source was last refreshed. Each entry opens the underlying record. Produce the first daily briefing from these same rows using a template. An optional model may shorten the text only when the linked facts remain available.

Store an owner's timezone identifier, recurrence rule, chosen local time and a stable occurrence key. Distinguish all-day dates from instants. For recurring reminders, expose a documented default for skipped and repeated local times. Offer an explicit catch-up choice after downtime, with a single digest as the initial default. Keep delivery state distinct from completion. Snoozing moves the current notification and preserves the underlying due date. Quiet hours delay routine delivery while due work remains visible on the dashboard.

**Acceptance case.** Advance a controlled clock through a repeated local hour, a skipped local hour and a two-day controller outage. Verify one delivery per eligible occurrence under the selected rule, one catch-up digest after reconnect and no duplicate after restart. Snoozing one occurrence leaves the next recurrence and the original due date intact.

### 16.3 Give the owner a review queue with actionable explanations

Combine pending approvals, uncertain external outcomes and disputed memory facts into a filtered **Needs review** view. For each item display the triggering goal, source, exact proposed change or observed uncertainty, time, destination when relevant and the choices valid for its current state. Use existing approval, memory and task APIs for every decision. A notification or stale browser tab may open a review item but cannot settle it on its own.

| Situation | Owner action | Result to verify |
|---|---|---|
| An application draft changed after preview | Compare the changed fields, then approve or reject the current draft | The previous approval cannot authorize the changed payload |
| A submission receipt is missing | Inspect available evidence, request a read-only status check or leave unresolved | Opening or dismissing the notice never submits the form again |
| Two sources disagree on a profile fact | Select a supported value, supply a correction or defer | Future drafts use the confirmed fact and show its provenance |
| A worker cannot start a task | Inspect the missing capability, wait, cancel or select an eligible fallback | The system preserves the goal and records who selected the new route |

Restore keyboard focus to the originating row after a decision, give controls descriptive accessible names and announce changed status in text. Test two dashboard tabs deciding the same version concurrently. One decision commits and the other tab refreshes to the recorded result.

### 16.4 Prepare for an interview using the actual application

Once the career pipeline can produce a verified application snapshot, offer **Prepare interview brief** for a selected application. Use the saved job description, the exact résumé version prepared for that role and owner-confirmed profile facts. Produce a local editable brief with role requirements, linked examples from the owner's history, missing evidence, and questions the owner may want to ask. If the owner records an interview or follow-up date, create the linked commitment through the same Inbox workflow. Exclude optional demographic answers from the brief.

**Acceptance case.** Prepare briefs for two synthetic applications with different résumé versions. Each brief links to its own snapshot. A requirement with no supporting experience appears as a preparation question. Changing the current profile leaves the historical application snapshot intact while retained. Deleting the source applies the derived-artifact rules in §9.1. With inference unavailable, render a template with the saved description, confirmed facts and editable questions.

## 17. Repository layout

```text
cognitive-os/
  Cargo.toml
  Cargo.lock
  crates/
    contracts/           # shared types, events, task schemas
    controller/          # Pi binary: orchestration and policy
    worker/              # workstation binary: execution
    cognition/           # goals, attention, planning, routing
    memory/              # SQLite, retrieval, consolidation
    inference/           # adapters, metrics, model registry
    policy/              # deterministic authorization and budgets
    tools/               # typed registry and sandbox runner
    browser/             # CDP, optional fallbacks
    desktop/             # accessibility and portal integration
    career/              # ATS adapters and application workflow
    engineering/         # Craft Anything / coding harness adapters
    api/                 # authenticated transport
    cli/                 # operator interface
    dashboard/           # templates and minimal frontend
    evals/               # reproducible benchmarks
  extension/             # Manifest V3 browser extension
  migrations/
  configs/               # no secrets, documented defaults
  infra/
    ubuntu/
    raspberry-pi/
    systemd/
    networking/
  fixtures/              # synthetic/mock ATS and security fixtures
  tests/
  scripts/               # auditable, idempotent setup and rollback
  docs/
    adr/
    research/
    runbooks/
  models.lock            # verified metadata, never commit model weights
  THIRD_PARTY_LICENSES.md
  README.md
  AGENTS.md
```

Prefer clear crate boundaries over excessive abstraction. Keep test fakes clearly labeled and unavailable in production execution paths.

## 18. Benchmark protocol and selection gates

Perform cold and warm trials with identical task sets and recorded prompts, context, sampling parameters, backend revisions, CPU/GPU configuration and model hashes. Record at least three repetitions for performance measurements when practical. Compare binary, ternary and conventional 4-bit baselines; test MoE only after the baseline pipeline works. Report median and tail latency, variance, failures, and environmental limitations.

Measure model load/unload time, peak RSS, VRAM, context cache, time to first token, prefill/decode speed, end-to-end task latency, valid JSON/tool calls, accuracy, task completion, disk I/O, cache behavior, thermals, energy where measurable and recovery from failures. Use actual browser workloads while measuring concurrent desktop impact. Do not infer energy from software estimates without labeling them. Record unavailable counters as unavailable.

Build a local golden test set covering event classification, memory extraction, factual recall with provenance, structured schema generation, tool calling, planning, browser forms, code changes with tests, prompt injection, unauthorized action denial, ambiguous application answers and interruption recovery. Include held-out cases. Prioritize successful verified tasks per unit time/energy, not vendor benchmark scores or parameter count.

Proposed initial acceptance thresholds (engineering targets, not measured results):

| Gate | Target |
|---|---|
| OS changes | All essential desktop/network/GPU/update smoke tests pass; rollback documented |
| Pi controller | 24-hour soak with restart/recovery and no OOM; idle resources measured |
| Inference | No OOM on selected baseline workload; stable bounded context; measured model choice |
| Structured calls | At least 95% schema-valid on a documented set of >= 100 calls after bounded retry, report raw first-pass rate too |
| Policy | All deterministic unauthorized-action fixtures denied; no approval bypass |
| Task recovery | Fault-injection tests at each durable transition, no duplicate side effects in mock tests |
| Memory | Source provenance on all durable model-extracted facts; test retrieval, correction and deletion |
| Career | At least 90% success on a diverse local mock ATS suite, 100% correct blocking of unauthorized submissions and unknown sensitive answers |
| Backups | Restore a consistent snapshot to a separate test location and verify records |
| Security | No unresolved critical vulnerabilities in exposed components; review audit results and exceptions |

Adjust non-security performance targets transparently based on actual hardware and user priorities. Do not relax authorization invariants to improve success rates. A failed model candidate is not a failed project if a verified fallback works.

### 18.1 Decide which optimization earns its cost

Measure a complete workload before optimizing it. For the note-classification slice, distinguish queue delay, model load, inference, policy evaluation, tool execution, verification and durable commit. Record durations using a monotonic clock within each process. Use a correlation ID to join traces across nodes. Do not subtract unsynchronized device timestamps to infer network latency.

| Decision | Compare on identical input | Selection rule |
|---|---|---|
| Rules or Pi inference | Rules, then one supported small model on held-out routing cases | Keep rules for classes they resolve reliably. Escalate only the unresolved classes |
| Workstation model | Conventional baseline and one feasible challenger with identical task and output budgets | Choose the lowest measured cost among candidates that pass the required quality, desktop usability and policy gates |
| Retrieval | FTS5, then hybrid retrieval if there are documented misses | Compare top-k source recall, incorrect disclosures, query latency and index size. Require zero unauthorized retrievals |
| Browser path | Deterministic DOM adapter on local fixtures, then fallback on documented misses | Adopt a fallback only when it improves verified outcomes within the session budget |
| Concurrency | One worker request, then a constrained second request if justified | Measure throughput, tail latency, free memory, desktop responsiveness and failure rate under the same workload |

For each run save commit, fixture revision, node, backend/model digest, context and output limits, cold/warm condition, attempt count, durations, memory high-water mark, failures and outcome. Report successful verified tasks per elapsed hour including retries and startup where relevant. Disclose missing counters. Three repetitions can expose variance. Use larger samples for tail-percentile claims and give sample size. Count blocked, skipped, failed and ambiguous cases separately. Include the full denominator when reporting success rates.

Use a finite test budget. As an initial development default, allow one schema-repair attempt for malformed model output, one active browser session and one active workstation inference. On exhaustion, persist a typed failure or queue for a supported fallback. Do not loop between models. Cache only deterministic or explicitly reusable results, keyed by inputs, backend revision, schema and scope. Invalidate cached retrievals when their sources are corrected or deleted.

## 19. Implementation phases and required artifacts

| Phase | Working increment | Acceptance evidence |
|---|---|---|
| 0 | Hardware inventory, threat model, research and change plan | Actual read-only data or explicitly missing data; approved changes separate |
| 1 | Lean Ubuntu and Pi environment | Package diffs, smoke tests, rollback and baseline metrics |
| 2 | Rust workspace and inference adapters | Local model smoke tests on each available node, model registry |
| 3 | Controller, SQLite, event loop and durable tasks | Restart and lease/fault tests; backup/restore |
| 4 | Authenticated worker protocol and model router | Offline/reconnect, cancellation, resource-aware inference |
| 5 | Goal manager, tool registry, deterministic approvals | End-to-end safe local task with real evidence |
| 6 | Memory retrieval, world model and consolidation | Provenance, correction, deletion and retrieval evaluations |
| 7 | Browser and desktop adapters | Mock browser workflow, consent and sandbox tests |
| 8 | Career extension and ATS engine | One-click mock application, review, verification and no duplicate submits |
| 9 | Proactive goals and local dashboard | Schedule, quiet hours, approvals, pause and audit UI |
| 10 | Craft Anything and engineering skills | Isolated patch/test workflow, clean-room audit and version rollback |
| 11 | Optional voice/vision and advanced model tiers | Measured value and resource stability; skip unsupported candidates |
| 12 | Security, soak tests, operational release | Reproducible deployment, backup restore, performance and limitation reports |

Deliver working source code, pinned dependency manifests, architecture decisions, hardware compatibility report, reversible installation/debloat scripts, model download scripts, service definitions, database migrations, local UI, extension, automated tests, benchmark raw data and reports, SBOM/dependency audit, threat model, security policy, operational runbooks, backup/recovery tools and owner documentation. Build for x86-64 and aarch64; record where only cross-compilation, not execution, was verified. Maintain a task board of implemented/tested/blocked/planned functionality.

### 19.1 Deliver the added functions in dependency order

| Existing phase | Deliver through the normal entry point | Milestone evidence |
|---|---|---|
| 3–5 | Durable capture and conversion to a task | One offline capture survives restart and repeated confirmation |
| 6–8 | Review an uncertain outcome, a corrected fact and a changed application draft | Review decisions update the relevant record and preserve the approval boundary |
| 9 | Inbox, Today, review queue and recurring reminders on the dashboard | Complete the §16.1–16.3 scenarios with the workstation asleep and a controlled clock where needed |
| After 8–9, optional | Interview preparation for an existing application | A local brief links each example to the correct saved résumé or confirmed fact |
| 4 and 12 | Worker health, compatibility checks and release recovery | A disconnected worker, failed write and interrupted upgrade each have a visible, tested recovery path |

Ship Inbox and Today using the existing controller, SQLite and dashboard. Reuse the task history and policy decisions for the review queue. Keep interview preparation opt-in. Measure the added queries, writes and background jobs during the Pi soak test, including a run with inference disabled.

## 20. Initial execution instructions to the coding agent

1. Read this prompt and the repository's existing files. Do not assume the development host is the target workstation or that the Pi is reachable.
2. Verify the upstream repositories and exact model cards, releases and licenses in the reference index. Check package availability for the actual Ubuntu version. Record checked date, revision, evidence, uncertainties and substitutions in `docs/research/`.
3. Perform read-only hardware discovery. If remote hardware is unavailable, generate a read-only diagnostic script and mark measurements pending; do not claim to have run it there.
4. Write a concise architecture decision record and prioritized implementation backlog. Propose any system changes with simulated effects and rollback. Keep privileged changes behind approval.
5. Implement the smallest functioning vertical slice: controller persists a goal, worker receives an authorized task, local inference adapter returns a typed response, deterministic tool executes in a sandbox, result is verified and memory survives restart. Include a test using a fake backend explicitly labeled as such, then a real local model smoke test where available.
6. Expand incrementally according to phase gates. Do not attempt to generate the entire system in one unverified step. Do not fabricate compatibility, benchmarks or live task outcomes.
7. At each milestone return changed files, tests actually executed and results, unresolved blockers, security considerations and next concrete actions. Do not promise future work without actually performing it.

### First-session handoff example

Use this form with actual values. Keep enough information for the next agent to resume from the failing boundary.

```text
Goal and acceptance case:
Revision and changed paths:
Observed command, host and exit status:
Observed effect or failure:
Evidence location and fixture/backend identity:
Target-only checks still pending and why:
Next executable check:
```

For the first slice, a passing temporary-database test closes the persistence case on the development host. A real model response closes the adapter smoke case for its recorded host and revision. A reboot test on both target machines closes the deployed recovery case. Report each independently so a later agent can continue from the right point.

**Definition of done:** one owner can run the controller and workstation using documented commands; communicate with one persistent assistant; inspect/correct memory and goals; authorize and observe a real bounded tool workflow; use the career extension on permitted workflows; recover state after reboots; pause actions; and benchmark/swap inference backends without rewriting the core. Advanced models, voice, vision and optional integrations may remain explicitly disabled if unsupported. The system must be useful even when the advanced model is unavailable.

---

# Reference index and research handoff

Research snapshot: December 8, 2026. This file is an implementation specification, not a tested installation guide. Official upstream sources below establish the documented capabilities of selected candidates; exact versions, licenses, builds and model performance must be rechecked before installation. No direct hardware benchmarking was performed. Other listed Rust crates and tools are engineering candidates to validate, not assertions of compatibility with Ubuntu 26.04.1 or Raspberry Pi 4B.

| ID | Upstream source | Relevance |
|---|---|---|
| R1 | [Ubuntu 26.04.1 release announcement](https://discourse.ubuntu.com/t/ubuntu-26-04-1-lts-released/86808/) | Point release availability |
| R2 | [Ubuntu 26.04 LTS release notes](https://documentation.ubuntu.com/release-notes/26.04/summary-for-lts-users/) | Supported OS changes |
| R3 | [Ubuntu system utility replacements](https://ubuntu.com/server/docs/reference/other-tools/sudo-rs/) | Rust sudo/coreutils and GNU compatibility caveats |
| R4 | [Ubuntu Raspberry Pi downloads](https://ubuntu.com/download/raspberry-pi) and [hardware installation docs](https://ubuntu.com/hardware/docs/boards/how-to/ubuntu_supported/raspberry-pi/) | ARM64 images and hardware requirements |
| R5 | [Microsoft BitNet](https://github.com/microsoft/BitNet) | Native low-bit inference, ARM support |
| R6 | [BitNet model](https://huggingface.co/microsoft/bitnet-b1.58-2B-4T-gguf) | Model candidate |
| R7 | [PrismML model catalog](https://huggingface.co/prism-ml) | Binary/ternary model families |
| R8 | [Bonsai model format documentation](https://github.com/PrismML-Eng/Bonsai-demo/blob/main/MODEL-FORMATS.md) and [benchmark examples](https://github.com/PrismML-Eng/Bonsai-demo) | Format/runtime distinctions |
| R9 | [Ternary Bonsai 2.5 27B model card](https://huggingface.co/prism-ml/Ternary-Bonsai-2.5-27B-GGUF) | Packed formats and developer-reported specs |
| R10 | [PrismML llama.cpp candidate](https://github.com/PrismML-Eng/llama.cpp) and [upstream llama.cpp](https://github.com/ggml-org/llama.cpp) | Native inference backends; verify current branch/release |
| R11 | [Magnitude](https://github.com/magnitudedev/magnitude) and [Qwen4 35B-A3B catalog](https://magnitude.dev/models/qwen4-35b-a3b) | Optional expert-streaming backend, catalog claims only |
| R12 | [mistral.rs](https://github.com/EricLBuehler/mistral.rs), [Candle](https://github.com/huggingface/candle) | Rust inference candidates |
| R13 | [Maple preview candidate](https://huggingface.co/deepgrove/maple-preview) | Experimental; availability/license/backend must be independently verified |
| R14 | [Craft Anything](https://github.com/storytold/craft-anything), [extension docs](https://github.com/storytold/craft-anything/blob/main/docs/extending.md), [agent guidance](https://github.com/storytold/craft-anything/blob/main/AGENTS.md) | Rust clean-room engine and CLI/MCP integration |
| R15 | [Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk), [Rig](https://github.com/0xPlaygrounds/rig) | Optional tool and agent abstractions |
| R16 | [Goose](https://github.com/block/goose), [OpenCode](https://github.com/anomalyco/opencode) | Coding harness candidates |
| R17 | [Tokio](https://github.com/tokio-rs/tokio), [Axum](https://github.com/tokio-rs/axum), [rusqlite](https://github.com/rusqlite/rusqlite) | Core Rust infrastructure |
| R18 | [sqlite-vec](https://github.com/asg017/sqlite-vec), [FastEmbed-rs](https://github.com/Anush008/fastembed-rs) | Local retrieval candidates |
| R19 | [chromiumoxide](https://github.com/mattsse/chromiumoxide), [Playwright](https://github.com/microsoft/playwright), [atspi](https://github.com/odilia-app/atspi), [ashpd](https://github.com/bilelmoussaoui/ashpd) | Browser and desktop adapters |
| R20 | [Tsenta](https://tsenta.com/), [Chrome extension listing](https://chromewebstore.google.com/detail/tsenta-auto-apply-to-jobs/momaobilceffibifldnhndcehhdjgaob) | Public product inspiration; no private code or service access |
| R21 | [Chrome extension documentation](https://developer.chrome.com/docs/extensions/), [systemd documentation](https://www.freedesktop.org/software/systemd/man/latest/), [SQLite backup API](https://www.sqlite.org/backup.html) | Browser permissions, deployment and recovery |
| R22 | [Nushell](https://github.com/nushell/nushell), [ripgrep](https://github.com/BurntSushi/ripgrep), [uutils](https://github.com/uutils/coreutils), [sudo-rs](https://github.com/trifectatechfoundation/sudo-rs) | Rust tools and utility compatibility |

Do not treat this index as a dependency lockfile. Verify live project ownership, current maintenance, source integrity, release artifacts, model licensing, upstream compatibility and security advisories before use. Avoid installing from unverified forks or running remote shell installers without inspection.


---

## 21. Specification Addendum — Missing Features & Delivery Increments A–E (Merged 2026-12-09)

**Companion to:** `CognitiveOS_v3_Coding_Agent_Master_Prompt (1).md` (edition 2026-12-08)
**Purpose:** Feature-gap audit and proposed implementation requirements for the coding agent.

### 21.0 Scope and implementation rules

The existing specification already defines a Rust-first distributed controller/worker, four intelligence levels, durable goals and tasks, memory classes and provenance, scoped tools, browser and desktop automation, career applications, interview briefs, model routing, experience-based skill learning, Inbox, Today, recurring reminders, review queue, global pause, backups, and development-agent handoff. Do not reimplement these as new systems.

This addendum identifies missing product capabilities and requirements that are only partially specified in §1–§20. References such as `§8` refer to sections in the main master prompt above. Keep the original hardware and deployment constraints: one owner, Raspberry Pi 4B with 8 GB RAM as authoritative controller, Ubuntu workstation with RTX 4050 (6 GB VRAM), 16 GB RAM and 500 GB SSD. Reuse SQLite, Rust modules, the durable task engine and the shared inference pool. No mandatory cloud inference, additional hardware, extra resident models, databases or services. Prefer deterministic execution; queue expensive work for the workstation. All connectors and sensitive sensing are opt-in. Existing authorization, retention, reconciliation, emergency pause and sandbox requirements take precedence.

**Priority:** `P0` = foundational for dependable operation; `P1` = high-value next increment; `P2` = later enhancement; `P3` = optional experiment.
**Gap:** `M` = no explicit feature contract in §1–§20; `U` = underlying capability is mentioned, but the proposed behavior is underspecified.

Implement one vertical slice at a time through normal CLI/dashboard entry points. Each row's acceptance condition is a minimum synthetic test; add negative, restart, authorization and resource-limit cases where applicable. No live external actions during development without explicit permission.

### 21.1 Executive cognition and goal reasoning

Existing basis: §5–8 already specify planning, attention, goal metadata, routing, metacognition and verification. Add explicit mechanisms rather than more persistent agents.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| COG-01 | Hierarchical goals | M | P0 | Break goals into milestones, subgoals and dependencies. Completing prerequisites unblocks successors; failed prerequisites prevent dependent execution. |
| COG-02 | Dynamic replanning | U | P0 | Revise only unfinished steps when evidence changes; retain completed effects and invalidate approvals whose payload changes. Test a changed deadline mid-plan. |
| COG-03 | Goal conflict resolution | M | P1 | Detect competing deadlines, incompatible goals and resource conflicts. Present a resolution or ask the owner when priorities tie. |
| COG-04 | Long-horizon planning | U | P1 | Maintain versioned weekly, monthly and longer-term milestones with review dates and progress measures; resume after restart. |
| COG-05 | Temporal reasoning | U | P1 | Distinguish when a fact was observed from when it was true; answer an as-of query using valid sources. |
| COG-06 | Belief revision | U | P1 | Reevaluate derived conclusions after a corrected fact; mark dependent conclusions stale until checked. |
| COG-07 | Knowledge-gap detection | M | P1 | Identify missing inputs before planning and request only necessary clarifications; abstain rather than fabricate. |
| COG-08 | Curiosity / bounded research | M | P2 | Generate research questions from standing goals only; run within an explicit scope and budget; stop when criteria are met. |
| COG-09 | Anticipatory assistance | U | P1 | Suggest preparation for upcoming commitments based on authorized facts; suppress suggestions when evidence is stale. |
| COG-10 | Cognitive inhibition | U | P1 | Deduplicate suggestions, respect dismissals and quiet hours, and enforce a proactive interruption budget. |
| COG-11 | Counterfactual comparison | M | P2 | Compare alternative plans with assumptions, cost and risks without executing them. |
| COG-12 | Multi-perspective review | M | P2 | Evaluate a difficult decision using bounded specialist roles sequentially; record disagreements and evidence, not hidden reasoning traces. |
| COG-13 | User routine learning | M | P2 | Learn recurring patterns from opt-in events; show evidence and permit correction or reset before activating a routine. |
| COG-14 | Explicit uncertainty and abstention | U | P0 | Separate confirmed facts, inferred claims and unknowns; prevent unsupported assertions from becoming durable facts. |
| COG-15 | Decision journal | M | P1 | Save owner-visible choices, alternatives, evidence and later outcomes; allow revision without rewriting the original decision. |

### 21.2 Personal memory and knowledge management

Existing basis: §9 already covers temporal metadata, contradictions, relationship tables, lexical/vector retrieval, retention, correction and deletion. These features build on that data model.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| MEM-01 | Temporal knowledge graph queries | U | P1 | Resolve time-bounded relationships and historical states using existing relationship tables. |
| MEM-02 | Associative recall | M | P2 | Expand retrieval through authorized entity relationships; measure relevant recall gains against lexical baseline. |
| MEM-03 | Memory importance ranking | M | P1 | Rank by relevance, recency, owner preference and usefulness; do not conflate importance with truth or authorization. |
| MEM-04 | Active forgetting / decay | U | P2 | Downrank stale and low-value records under retention policy, protecting pinned records and never silently deleting important facts. |
| MEM-05 | Entity resolution | M | P1 | Detect aliases and duplicates; require confirmation for ambiguous merges and support undo. |
| MEM-06 | Memory timeline | M | P1 | Browse dated events and changes, showing source, scope and validity. |
| MEM-07 | Knowledge graph visualization | M | P2 | Display a bounded neighborhood of linked people, projects and concepts without revealing restricted records. |
| MEM-08 | Context compartments | U | P0 | Create personal, career and project workspaces with scoped retrieval and explicit sharing. Test zero cross-scope disclosure. |
| MEM-09 | Memory snapshots and diffs | M | P2 | Inspect how retained knowledge changed over time, subject to deletion and retention rules. |
| MEM-10 | Portable knowledge export | U | P1 | Export selected records and provenance in documented Markdown/JSON formats; reimport a synthetic export without duplicating IDs. |
| MEM-11 | Owner-editable assistant profile | U | P1 | Configure name, tone, preferred working hours and interaction preferences separately from authority and system policy. |
| MEM-12 | Source ingestion and incremental indexing | U | P1 | Import selected local folders and authorized connectors; track source revisions, changes, removed files and derived artifacts. |
| MEM-13 | Retrieval explanation | U | P1 | Show the sources used and why they were relevant; support exclusion and correction of an incorrectly retrieved source. |

### 21.3 Agent collaboration and workflow execution

Existing basis: §8, §11 and §14 define agent roles, leases, approvals, tools and versioned skills. Extend the existing executor; avoid a separate orchestration platform.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| AGT-01 | Task dependency graph (DAG) | M | P0 | Validate dependencies, reject cycles, and persist step status and outputs across restart. |
| AGT-02 | Structured delegation | U | P1 | Delegate typed subtasks with explicit input/output contracts, scope, deadline and budget; children cannot inherit extra authority. |
| AGT-03 | Temporary specialist roles | M | P2 | Instantiate ephemeral role configurations from an allowlist using the shared inference pool; enforce depth and token limits. |
| AGT-04 | Shared task workspace | M | P1 | Link plans, evidence and artifacts to one task; give each role scoped access and preserve provenance. |
| AGT-05 | Critic and reviewer workflows | U | P1 | Use a second bounded review pass for selected high-risk outputs; deterministic validators remain authoritative. |
| AGT-06 | Agent disagreement resolution | M | P2 | Compare evidence, request owner input when material disagreement persists, and prevent infinite agent debate. |
| AGT-07 | Role/tool capability matching | U | P1 | Select a role and tool from declared capabilities; explain why no eligible route exists if dispatch is blocked. |
| AGT-08 | Plan preview and simulation | M | P0 | Display intended effects, targets and budgets; dry-run only against supported simulations and never claim a simulated effect occurred. |
| AGT-09 | Compensation and undo | M | P1 | Register safe compensating actions for reversible steps; request fresh authorization and label irreversible external effects. |
| AGT-10 | Human takeover and resume | U | P1 | Pause at an interactive step, allow the owner to finish it, then verify state before resuming. |
| AGT-11 | Priority scheduling and fairness | U | P0 | Support interactive priority, aging, bounded starvation and resource admission; long work must not block routine Pi reminders. |
| AGT-12 | Workflow budget accounting | U | P1 | Aggregate child-step time, inference tokens, network calls and optional monetary costs; stop on the parent limit. |

### 21.4 Automation studio and reusable skills

Existing basis: §13–14 include standing goals and learned, tested skills. The following add an owner-facing automation system.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| AUT-01 | Trigger-condition-action definitions | U | P1 | Define typed, versioned workflows with schedules, authorized events and conditions. A duplicate event runs at most one logical workflow instance. |
| AUT-02 | Conditional branching and bounded iteration | M | P1 | Evaluate conditions deterministically where possible; cap loops and reject invalid dependency graphs. |
| AUT-03 | Natural-language workflow authoring | M | P2 | Convert a request into an editable declarative workflow; never activate from model output alone. |
| AUT-04 | Visual workflow editor | M | P2 | Inspect and edit steps and connections using the same definitions as the CLI. Invalid graphs cannot be saved as active. |
| AUT-05 | Templates and import/export | M | P1 | Package portable workflows with schema version, permissions and dependencies; imported workflows start disabled. |
| AUT-06 | Test-before-activation | U | P1 | Run fixtures and dry-run review, then explicitly activate a validated workflow version. |
| AUT-07 | Version history and rollback | U | P1 | Pin each execution to a version; roll back definitions without automatically repeating external effects. |
| AUT-08 | Authorized macro recording | M | P2 | Record only owner-selected interactions, omit secrets, convert them to editable steps, and replay in a fixture before promotion. |
| AUT-09 | Workflow statistics | M | P1 | Display successful, failed, blocked, skipped and ambiguous counts, latency and budget use. |
| AUT-10 | Event subscriptions and webhooks | U | P1 | Authenticate and validate configured event sources, deduplicate deliveries and reject replay or unknown schemas. |

### 21.5 Daily personal assistant features

Existing basis: §13 and §16 provide reminders, daily briefings, commitments, Inbox and Today. Add concrete daily workflows rather than duplicating those views.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| PERS-01 | Email assistant | M | P1 | Summarize selected messages, identify action items, draft replies, and track unanswered conversations; sending requires applicable authorization. |
| PERS-02 | Calendar assistant | M | P1 | Import events, detect conflicts and propose meeting times; handle timezone changes and duplicate sync deliveries. |
| PERS-03 | Contacts and personal CRM | M | P1 | Link contacts, interactions and owner-defined follow-ups; merge duplicates only with appropriate evidence. |
| PERS-04 | Meeting assistant | M | P2 | With participant consent as applicable, transcribe a selected recording and extract decisions and commitments for review. |
| PERS-05 | Personal finance organizer | M | P2 | Import owner-provided statements, categorize expenses, identify bills/subscriptions and provide editable budgets; no autonomous transactions by default. |
| PERS-06 | Shopping assistant | M | P2 | Maintain lists and permitted price watches; present source and freshness, and require approval before purchases. |
| PERS-07 | Travel assistant | M | P2 | Organize itineraries, confirmations and travel deadlines; separate suggestions from actual reservations. |
| PERS-08 | Learning assistant | M | P2 | Build study plans, quizzes, flashcards and spaced-repetition schedules from selected sources. |
| PERS-09 | Personal journal | M | P2 | Store owner-authored entries with separate sensitivity and retention settings. |
| PERS-10 | Habit tracker | M | P2 | Track explicitly chosen habits, allow corrections, and avoid inferring completion from unrelated activity. |
| PERS-11 | Weekly/monthly review | M | P1 | Generate a source-linked review of completed, overdue and upcoming work from existing goal records. |
| PERS-12 | Notification delivery center | U | P1 | Provide desktop and optional remote notifications, delivery receipts where available, acknowledgements and escalation rules; preserve quiet hours. |
| PERS-13 | Project management | M | P1 | Organize goals, tasks, documents and milestones into projects with board and list views. |

### 21.6 Connector ecosystem and integrations

Existing basis: §7 and §11 permit scoped MCP and authorized APIs, but do not mandate particular connectors. Implement connector lifecycle first, then one concrete read-only integration. The examples below are candidate targets, not verified current API compatibility claims.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| INT-01 | Connector lifecycle manager | M | P0 | Install/enable/disable/revoke a connector, display granted scopes, run a health check, and remove local tokens on disconnect. |
| INT-02 | Incremental sync engine | M | P1 | Store cursors, handle deletions, conflicts, token expiry, pagination and rate limits. Test restart and duplicate deliveries. |
| INT-03 | Email connector | M | P1 | Evaluate IMAP/SMTP or permitted Gmail/Outlook APIs; begin read-only with a synthetic mailbox. |
| INT-04 | Calendar and contact connectors | M | P1 | Evaluate CalDAV/CardDAV or provider APIs; reconcile edits and preserve source identifiers. |
| INT-05 | Feed and web-monitor connector | U | P1 | Support RSS/Atom and permitted page watches with change detection and bounded polling. |
| INT-06 | Local notes / file integration | U | P1 | Index selected Markdown/Obsidian folders and local files; optional WebDAV/Nextcloud/Notion adapters later. |
| INT-07 | Development connector | U | P2 | Integrate GitHub/GitLab/Gitea issues and pull requests with read-only default and explicit permission for writes. |
| INT-08 | Messaging connector | M | P2 | Evaluate Telegram/Matrix/Discord integrations; prevent unsolicited sends, scope conversation reads. |
| INT-09 | Task-service integration | M | P2 | Evaluate Todoist/Trello/Linear; test conflict and duplicate handling before bidirectional writes. |
| INT-10 | Desktop integration | U | P1 | Add GNOME notifications, explicit clipboard capture, shortcuts and file-open/share entry points. Never poll clipboard contents by default. |
| INT-11 | Mobile capture | U | P1 | Add share-to-Inbox and approval deep links via authenticated private-network access; require fresh review for effects. |
| INT-12 | Smart-home connector | M | P3 | Optional Home Assistant/MQTT adapter for permitted devices; read-only default, explicit device-level scopes and owner confirmation for safety-critical actions. |
| INT-13 | External client API and SDK | U | P2 | Document versioned task, memory and event contracts for scoped local clients; test compatibility and reject unauthorized access. |

### 21.7 Interface, conversation and artifact workspace

Existing basis: §16 defines dashboard, CLI, shared conversation, Inbox, Today, review and optional desktop/mobile access. Add the missing user journeys.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| UI-01 | Conversation management | U | P1 | Search, rename, archive and delete threads; preserve thread identity across model changes. |
| UI-02 | Conversation branching and editing | M | P2 | Branch from a selected message without mutating other histories or automatically rerunning external effects. |
| UI-03 | Universal search | M | P1 | Search tasks, conversations, authorized files, memories and artifacts in one interface; apply scope filters before ranking. |
| UI-04 | Artifact workspace | M | P1 | Preview, edit, version and export generated documents, code and spreadsheets; distinguish draft from verified output. |
| UI-05 | Command palette | M | P2 | Invoke approved tools and common actions by keyboard with clear permission and confirmation states. |
| UI-06 | Activity timeline | U | P1 | Correlate goal, tool, decision, evidence and outcome records; redact secrets and expose uncertainty. |
| UI-07 | Goal and dependency visualization | M | P1 | Show milestones, blocked tasks, dependencies and progress based on durable records. |
| UI-08 | Mobile companion / PWA | U | P2 | Provide responsive capture, task status and review; cache only permitted data and revalidate approvals online. |
| UI-09 | First-run setup wizard | M | P1 | Guide node pairing, model selection, storage limits, time zone, notification choices and optional connectors. |
| UI-10 | User feedback and correction | U | P1 | Mark a response or action incorrect, link evidence, and submit a reviewable memory/skill correction. |
| UI-11 | Accessibility coverage | U | P1 | Extend existing review-queue accessibility to the entire UI: keyboard navigation, screen-reader labels, focus and textual status. |
| UI-12 | Attention and focus modes | M | P2 | Let owner select a project or do-not-disturb mode; respect standing permissions and avoid concealing overdue obligations. |

### 21.8 Multimodal interaction and document intelligence

Existing basis: §7, §11 and §16 mention voice, document parsers, visual interaction and push-to-talk. These additions specify user-facing features and remain optional where hardware cannot support them.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| MM-01 | Multi-turn conversational voice | U | P2 | Provide local speech-to-text, turn handling and text-to-speech with a visible recording state. |
| MM-02 | Voice interruption | M | P2 | Stop playback and cancel the active response on owner interruption without implicitly cancelling unrelated tasks. |
| MM-03 | Optional local wake word | M | P3 | Disabled by default; local detection with clear microphone indication and no persistent ambient audio retention. |
| MM-04 | Uploaded-image understanding | U | P2 | Analyze selected images and diagrams with a tested local model or OCR; label unsupported inputs and uncertainty. |
| MM-05 | Consent-based screen context | U | P2 | Use owner-triggered selected-window captures, avoid background surveillance, and keep protected content out of memory by default. |
| MM-06 | Document upload and question answering | U | P1 | Import PDFs, text and office documents using bounded parsers; answer with page or section provenance and abstain on missing evidence. |
| MM-07 | OCR and scanned-document pipeline | U | P2 | Offer explicit OCR for selected scans, retain page references, and report recognition errors. |
| MM-08 | Document generation | U | P1 | Generate editable Markdown, PDF, DOCX and spreadsheet outputs where supported; validate output format and preview. |
| MM-09 | Spreadsheet data analysis | M | P2 | Import selected CSV/XLSX, calculate deterministically, chart results and check formula/value integrity. |
| MM-10 | Audio file transcription | U | P2 | Process owner-selected recordings asynchronously via durable tasks, with timestamped transcript and retention controls. |

### 21.9 Research and information synthesis

Existing basis: research watchlists and research agents are mentioned in §8 and §13; research output contracts are not detailed.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| RES-01 | Search and source collection | U | P1 | Retrieve permitted sources, record URLs, access dates and content digests, and keep source text separate from trusted instructions. |
| RES-02 | Citation-grounded research reports | M | P1 | Link material claims to supporting passages; mark contradictions, uncertainty and missing evidence. |
| RES-03 | Source credibility and freshness | M | P1 | Prefer primary evidence where relevant; distinguish event date from publication date and warn about stale sources. |
| RES-04 | Change monitoring and diffs | U | P1 | Detect substantive changes in authorized sources and produce a cited summary without duplicate notifications. |
| RES-05 | Offline reference library | M | P2 | Store permitted snapshots and metadata for later local retrieval, respecting copyright and retention limits. |
| RES-06 | Comparative decision reports | M | P2 | Build an editable comparison matrix with owner-defined criteria, assumptions and missing values. |

### 21.10 Career automation extensions

Existing basis: §12 and §16.4 already cover application fit, tailored résumé, submission approval, ATS automation, receipts, tracking and interview briefs. Do not duplicate them.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| JOB-01 | Job discovery and alerts | U | P1 | Ingest permitted job feeds/searches, normalize listings, filter preferences and suppress duplicates or expired roles. |
| JOB-02 | Cover-letter generation | M | P1 | Draft a role-specific letter from verified facts; link evidence and expose edits before use. |
| JOB-03 | Application answer library | M | P1 | Reuse owner-confirmed non-sensitive answers with context, provenance and expiry; never silently reuse legal attestations or unknown sensitive answers. |
| JOB-04 | Résumé variants and format validation | U | P1 | Manage reusable templates, validate rendered layout and text extraction, and pin the exact version to each application. |
| JOB-05 | Application correspondence reconciliation | M | P1 | Match authorized confirmation/rejection/interview emails to existing applications; require review on ambiguous matches. |
| JOB-06 | Follow-up drafting | M | P1 | Suggest follow-ups based on actual dates and history; draft only by default and avoid repeated unwanted contact. |
| JOB-07 | Interview practice | M | P2 | Generate role-specific mock questions, record owner answers and offer feedback grounded in the saved application. |
| JOB-08 | Skill-gap and learning roadmap | M | P2 | Compare recurring role requirements with verified experience; suggest learning projects without treating them as completed skills. |
| JOB-09 | Career analytics | M | P2 | Report funnel counts, response rates and outcomes by relevant filters; preserve denominators and avoid unsupported causal claims. |
| JOB-10 | Offer comparison | M | P2 | Compare owner-provided offers, compensation and preferences, marking assumptions and missing terms. |

### 21.11 Security, privacy and operational gaps

Existing basis: §3, §10, §11, §15 and §18 already include threat modeling, encrypted storage, credentials, authorization, egress restrictions, audit, backup and recovery. These additions specify missing lifecycle and operational contracts.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| SEC-01 | Owner authentication and session lifecycle | U | P0 | Define initial enrollment, session expiry, logout, revocation, failed-login throttling and recovery; protect local dashboard and sensitive effects. |
| SEC-02 | Device enrollment and revocation | U | P0 | Pair nodes using an explicit owner-confirmed trust procedure, rotate credentials, and reject a revoked worker even after reconnect. |
| SEC-03 | Encryption-key recovery and rotation | U | P0 | Document recovery material, unlock policy and rotation; prove restore to an isolated host without exposing plaintext keys. |
| SEC-04 | Browser/API security contract | U | P0 | Define CSRF, origin checks, session-cookie protection, content security policy and extension token rotation; test hostile page requests. |
| SEC-05 | Tamper-evident audit option | M | P2 | Detect audit alteration using reviewed integrity mechanisms; state limitations when the host itself is compromised. |
| SEC-06 | Data egress preview | U | P1 | Show destination, categories of data and reason before first sensitive transfer; enforce scope at the actual effect boundary. |
| SEC-07 | Retention-policy control panel | U | P1 | Configure per-source retention, inspect derived records and backup expiry, and test deletion through recovery. |
| SEC-08 | Skill/connector supply-chain checks | U | P1 | Pin reviewed versions, verify integrity, display permission changes and disable incompatible/untrusted upgrades. |
| SEC-09 | Recovery from lost controller | U | P0 | Define recovery-point and recovery-time objectives, restore to a replacement installation and reconcile external effects before dispatch. No automatic dual-authority failover. |
| SEC-10 | Safe release and update channels | U | P1 | Define version compatibility, staged upgrade, signed/verified release artifacts where feasible, rollback and pending-task preservation. |
| SEC-11 | Clock health and drift detection | U | P0 | Detect significant wall-clock jumps and invalid time; keep lease authority on controller and prevent unsafe schedule duplication. |
| SEC-12 | Resource pressure admission control | U | P0 | Reject or defer new work when memory/disk/thermal thresholds are exceeded; prioritize the controller and interactive desktop. |
| SEC-13 | Health alert escalation | U | P1 | Notify the owner of persistent service faults, missed backups or storage pressure using deduplicated, rate-limited events. |
| SEC-14 | Offline owner operations | U | P1 | Explicitly test viewing, editing and cancelling queued tasks and local recovery controls when inference, internet or workstation are unavailable. |

### 21.12 Learning, evaluation and personalization

Existing basis: §14 and §18 already specify skill promotion, outcome-based learning, held-out fixtures and benchmarks. These additions make adaptation observable and safe.

| ID | Feature | Gap | Priority | Requirement and acceptance condition |
|---|---|---|---|---|
| LRN-01 | Preference-learning review | U | P1 | Suggest a preference only from authorized evidence; distinguish single events from stable choices; require confirmation for sensitive changes. |
| LRN-02 | Skill registry and owner controls | U | P1 | List version, permissions, dependencies, test history and enabled state; allow disable, rollback and export. |
| LRN-03 | Shadow evaluation | M | P2 | Evaluate candidate skills/routes against fixtures or permitted replay without external side effects; compare to current version. |
| LRN-04 | Regression monitoring | U | P1 | Re-run policy, retrieval and tool-call suites after model, prompt, skill or connector updates; block promotion on critical regressions. |
| LRN-05 | Personal task-quality feedback | U | P1 | Capture owner ratings and corrections separately from verified execution evidence; avoid reinforcing unsafe behavior. |
| LRN-06 | Model routing performance history | U | P2 | Maintain per-task-class success, latency and resource metrics; require evidence before adjusting routing thresholds. |
| LRN-07 | Personalized knowledge tests | M | P2 | Build opt-in synthetic or sanitized tests of recurring owner workflows; enforce retention and privacy constraints. |
| LRN-08 | Optional local model adaptation experiments | M | P3 | Only if measurements and hardware justify it, evaluate lightweight adaptation on explicitly selected data; never require training or auto-deploy altered weights. |

### 21.13 Recommended delivery sequence & cross-cutting gates

| Increment | Proposed additions | Exit gate |
|---|---|---|
| A — Foundation (original phases 3–5) | COG-01/02/14, AGT-01/08/11, SEC-01/02/03/04/09/11/12 | A dependent task graph survives restart; changed payload loses approval; revoked device cannot dispatch; dry-run has no external effects. |
| B — Everyday usefulness (phases 6–9) | MEM-08/12, INT-01/02, PERS-01/02/12, UI-01/03/04, JOB-01/02/03 | Authorized synthetic email and calendar events create one inspectable commitment; offline capture works; scoped search and draft review pass. |
| C — Durable automation (phases 8–10) | AUT-01/02/05/06/07, AGT-02/04/09/10, JOB-05/06, LRN-02/04 | A reusable versioned workflow passes fixtures, resumes correctly and does not repeat ambiguous external effects. |
| D — Personal intelligence depth | Temporal/associative memory, research reports, project management, reviews, career analytics | Measurable improvement over simple deterministic baseline with source provenance and owner correction. |
| E — Optional expansions (phases 11–12 and later) | Voice, vision, mobile companion, visual workflow editor, additional integrations, optional adaptation | Opt-in, resource stability measured on actual hardware, no regression in policy or desktop responsiveness. |

Cross-cutting gates:
- Each feature uses existing durable task IDs, source provenance, approval and audit contracts where applicable.
- Test with inference disabled, workstation offline, interrupted operations and duplicate inputs where relevant.
- Never grant new authority because a workflow, agent, connector or model suggests it.
- Verify that deletion removes affected derived outputs, caches and indexes according to the original retention contract.
- Measure Pi idle overhead, peak workstation RSS/VRAM, queue latency, storage growth and successful verified task completion before enabling expensive features by default.
- Do not claim connector compatibility or hardware performance until tested against exact versions on the relevant environment.

### 21.14 Definition of done for this addendum

A feature is complete only when its owner-visible workflow runs through the production entry point, passes relevant fixture and negative tests, preserves the original policy boundary, records evidence and limitations, and has an operating/rollback procedure. Keep P2/P3 capabilities disabled or explicitly planned if unsupported. Record actual changes and tests in the existing task board and handoff.
