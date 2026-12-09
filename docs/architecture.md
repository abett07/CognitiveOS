# CognitiveOS v3 Architecture

CognitiveOS is a two-node, single-owner, Rust-first modular monolith:
1. **`cognitive-controller` (Raspberry Pi 4B, 8 GB ARM64):** Authoritative single-writer SQLite WAL store, event-driven cognitive loop, System 0 deterministic policy/approvals/scheduler, optional System 1 low-bit CPU cognition, operator CLI/dashboard API, and durable task outbox.
2. **`cognitive-worker` (Ubuntu 26.04.1 Workstation, Ryzen 5 7535HS + RTX 4050 Mobile 6 GB):** Authenticated lease consumer executing System 2 (and optional System 3) local inference, sandboxed deterministic tools, browser/CDP workflows, ATS preparation, and engineering sandboxes.

---

## 1. End-to-End Event & Task Lifecycle

```mermaid
sequenceDiagram
    participant Op as Operator (CLI / Dashboard / Extension)
    participant Ctl as cognitive-controller (Pi / SQLite WAL)
    participant Pol as System 0 Policy & Approval Gate
    participant Wrk as cognitive-worker (Workstation)
    participant Inf as Isolated Inference Adapter
    participant Sbx as Sandboxed Tool & Verifier

    Op->>Ctl: Submit Goal (request_id, scoped input)
    Ctl->>Ctl: Single TX: deduplicate request_id, write Goal + Task(queued) + History + Outbox
    Wrk->>Ctl: Claim Lease (worker_id, capabilities)
    Ctl->>Wrk: Atomic Lease (attempt_id, generation N, deadline)
    Wrk->>Inf: Structured prompt / closed schema request
    Inf-->>Wrk: Typed JSON output (validated; max 1 repair on schema error)
    Wrk->>Ctl: Propose exact Action Payload (normalized args + target)
    Ctl->>Pol: Evaluate pause, scope, expiry, allowed_effects, action_digest
    Pol-->>Ctl: Immutable ApprovalRecord bound to SHA-256(action)
    Ctl-->>Wrk: Authorized Dispatch (approval_id, action_digest, effect_key)
    Wrk->>Ctl: Revalidate lease generation N & approval not revoked/paused
    Wrk->>Sbx: Reconcile prior effect_key OR execute atomic staged tool write
    Sbx->>Sbx: Reopen output, verify schema + source digest, compute artifact SHA-256
    Sbx-->>Wrk: Verified EffectEvidence
    Wrk->>Ctl: Complete Task (generation N, effect_key, artifact_sha256)
    Ctl->>Ctl: Commit Task(completed) + EffectEvidence + Episodic Memory
```

---

## 2. Durable State & Recovery Contract (§8.2)

All authoritative state lives in one SQLite WAL database owned exclusively by `cognitive-controller` on local ext4 storage:

- **Transactional Goal Ingestion:** `goals`, initial `tasks` (`queued`), `task_history`, and `outbox_events` commit together. Replaying the same `request_id` with an identical input SHA-256 returns the existing goal idempotently; reusing `request_id` with modified bytes returns `ConflictingRequestId`.
- **Fencing Leases:** Each claim increments `lease_generation` atomically. Every heartbeat, checkpoint, approval request, and completion carries `(attempt_id, lease_generation)`. Stale generations are rejected without discarding attached `EffectEvidence` needed for reconciliation.
- **Immutable Approval Binding:** Approvals bind to `SHA-256(action_type || schema_version || canonical_json(args) || target)` with explicit `allowed_effects`, `expires_at_ms`, and `revoked_at_ms`. Revalidation occurs immediately prior to side-effect execution; global pause or revocation blocks execution with an operator-visible reason.
- **Idempotent & Reconciled Effects:** Every side effect has a deterministic `effect_key` shared across retries of the same logical step. If a worker crashes after writing an artifact but before acknowledging completion, the next attempt inspects the target artifact path before executing:
  - Matching schema + expected input digest -> adopts existing artifact and transitions to `completed`.
  - Conflicting bytes or unverified partial state -> transitions task to `unknown_outcome` for explicit operator review rather than overwriting or double-submitting.

---

## 3. Memory Architecture (§9)

- **Classes:** `working`, `episodic`, `semantic`, `procedural`, `prospective`, `archival`.
- **Provenance & Supersession:** Every `memory_records` row records `source_kind` (`owner_confirmed`, `tool_verified`, `model_inferred`, `untrusted_external`), `source_ref`, `scope`, `sensitivity`, `valid_from_ms`, `expires_at_ms`, and optional `superseded_by_id`. Conflicting records remain inspectable in history while active queries filter out expired, out-of-scope, deleted, and superseded rows **before** FTS5 ranking.
- **Cascading Deletion & Backup Tombstones:** `memory_derivations` tracks parent-to-derived edges (summaries, chunks, artifacts, FTS rows). Deleting a record purges the record, its FTS5 entries, and all transitive derived artifacts, while recording an opaque cryptographic digest + ID in `deletion_tombstones` so restoring an older SQLite backup replays tombstones before opening retrieval.

---

## 4. Two-Node Transport & Deployment (§10)

- **Transport:** Private WireGuard / Tailscale network interface (`tailscale0` already present on workstation) **plus** application-layer authenticated RPC (short-lived HMAC/Bearer capability tokens or mTLS over `rustls`; LAN/Tailnet membership alone never grants unauthenticated API access).
- **Offline Autonomy:** When the workstation is powered off or unreachable, `cognitive-controller` continues System 0 scheduling, event ingestion, local health monitoring, and System 1 lightweight triage, holding System 2 / browser tasks in `queued` with operator-visible reason `workstation_offline`.
