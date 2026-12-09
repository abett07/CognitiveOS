# ADR 0002: Deterministic System 0 Policy Gate and Crash-Reconciled Side Effects

- **Date:** 2026-12-08
- **Status:** Accepted

## Context
LLMs are susceptible to prompt injection, malformed structured generation, and hallucinated confidence. Separately, distributed worker crashes or network drops between effect execution and completion acknowledgement can cause duplicate real-world side effects (e.g., double job submissions or overwritten artifacts).

## Decision
1. **Closed Schema Validation First:** Every model output driving an action parses through strict typed structs (`#[serde(deny_unknown_fields)]`) and closed enums. Invalid output allows at most **one** bounded repair attempt (§18.1) before failing closed without invoking any tool.
2. **Immutable Approval Binding:** `crates/policy` evaluates global pause, scope, sandbox confinement, budget, and expiry deterministically. Issued approvals bind to `SHA-256(action_type || schema_version || canonical_args || target)` and are revalidated immediately before execution.
3. **Fencing Generations & Pre-Execution Reconciliation:** Every worker lease increments `lease_generation`. Before executing an authorized side effect identified by `effect_key`, the executor checks read-only evidence at the target boundary:
   - Matching verified artifact -> adopt result without re-running.
   - Conflicting or ambiguous state -> suspend task in `unknown_outcome` for human review.

## Consequences
- No LLM can self-authorize, widen permissions, or bypass `global_pause`.
- Crash-after-write recovery is deterministic and testable via fault injection (§8.1 Case 6).
