# WM0 Audit — 4B Classification Failure & Trusted Telemetry Grounding (`727d02a`)

- **Date:** 2026-12-09
- **Audited Commit:** `727d02a` (`main`)

---

## 1. Root-Cause Diagnosis of the `4B` Classification Collapse (`bench_real_cognitive_e2e`)

In `T-107`, `Ternary-Bonsai-2-4B-PTQ1_0` (`127.0.0.1:18083`, CPU-only, `temperature=0.0`, `enable_thinking=false`) predicted `"reminder"` on all 5 unseen natural-language notes (`2/5` = `40%` accuracy). Inspection of the prompt and inference path reveals four candidate causes to test experimentally in `WM1`:

1. **Underspecified System Prompt:** The baseline prompt (`"Classify the note into exactly one word: project, reminder, or other. Output only that word."`) gave zero operational definitions of `project` vs. `reminder` vs. `other`.
2. **Zero Few-Shot Calibration:** Small ternary (`PTQ1_0`) 4B models have strong prior bias toward high-frequency action labels (`reminder`) without calibrated in-context boundary examples (especially for misleading keywords like *"The reminder service project needs a refactor"*).
3. **Unconstrained Output Format:** Free-text 1-word output lacked a structured JSON schema (`{"category":"project|reminder|other|abstain"}`) and explicit `abstain` outlet for ambiguous/underspecified notes.
4. **Genuine Capacity Ceiling vs. Prompting:** `WM1` tests Configs A (baseline), B (explicit definitions + JSON), C (bounded few-shot + JSON), and F (metacognitive hybrid abstention + C) on an independent held-out partition with real backend token counters to separate prompt defects from true `4B` semantic limits.

---

## 2. Trusted Telemetry Gap Identified (`DEF-010`, §4)

- `DEF-009` (`record_metacognitive_outcome_checked`) verified only `tasks.status = 'completed'`.
- **Remaining Gap:** A caller holding a genuinely completed `task_id` could still submit manipulated `model_id`, cross-scope `scope`, stale `lease_generation`, forged `artifact_sha256`, or duplicate verified outcomes for that same completed task.
- **Closure (`WM2`):** `record_verified_telemetry_bound` binds every verified metacognitive record against SQLite `tasks` + `verified_effects` (`status = 'completed'`, exact `scope`, exact `backend_id`, exact `lease_generation`, exact `result_digest_sha256`, and uniqueness per `(task_id, scope)`), rejecting any mismatch fail-closed with `PolicyDenied`.
