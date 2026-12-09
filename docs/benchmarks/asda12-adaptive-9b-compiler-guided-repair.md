# ASDA12 Adaptive Failure Classification & Bounded Compiler-Guided 9B Self-Rewrite Loop (§10–§12)

- **Date:** 2026-12-09
- **Target Defect:** `crates/cognition/src/metacognition.rs::evaluate_deterministic_arithmetic` returns `Some(408)` for `"17 * 24"` but `None` for compact unspaced `"17*24"`.
- **Isolated Model Tested:** `http://127.0.0.1:18084/v1/chat/completions` (`ternary-bonsai-2-9b-ptq1_0`, `Ternary-Bonsai-2-9B-PTQ1_0.gguf`, CPU-only `--device none -ngl 0 -c 3072 -np 1 -t 6`, **`0 MiB` VRAM**, temporary server stopped via `trap`)
- **Bounded Repair Budget (`BoundedRepairConfig`):** `max_attempts = 3`, `max_tokens_per_attempt = 1024`, `temperature = 0.0`, `max_total_wall_ms = 480_000`, `max_changed_lines = 120`
- **Sandbox & Policy:** Detached `git worktree` + real `bwrap --unshare-net --clearenv` (`SelfRewritePolicy` restricting writes strictly to `crates/cognition/src/metacognition.rs`, `auto_activated = false`)
- **Independent Evaluator:** Identical independently authored `rustc -C linker=/usr/bin/gcc` regression harness asserting `17 * 24 == 408`, `17*24 == 408`, `12 + 30 == 42`, `50 - 8 == 42`, `100 / 4 == 25`, `10 / 0 == None`, `100-37 == 63`, `384/12 == 32`, `12+8 == 20`, `10/0 == None`, and `"not math" == None`.
- **Base Commit:** `1f0ab43198bfe1d108f0a9042bddace65db62450`
- **Reproducible Binary:** `cargo build --release --offline --example bench_asda12_adaptive_9b_repair` (`examples/bench_asda12_adaptive_9b_repair.rs`)
- **Classification Unit Tests:** `cargo test --offline --test asda12_failure_classification` (`10/10` passed)
- **Raw Machine-Readable Evidence:** `var/audit-evolution/asda12-adaptive-9b-repair.json`

---

## Attempt-by-Attempt Results (`0 MiB` VRAM, 3 Bounded Attempts)

Baseline defect confirmed on `HEAD`: `"17 * 24" -> Some(408)`, `"17*24" -> None`.

| Attempt | Prompt Tokens | Completion Tokens | `finish_reason` | Generation Latency | Sandbox Latency | `compile_exit_code` | `RewriteFailureClass` | `fabricated_claim_detected` | Passed Tests | Exact Patch SHA-256 | Primary `rustc` Diagnostic |
| --- | ---: | ---: | --- | ---: | ---: | ---: | --- | --- | --- | --- | --- |
| **1** | `208` | `338` | `stop` | `48,655.30 ms` | `71 ms` | `1` | `compilation_failure` | `false` | `false` | `f588738e27707846f68f876877a259790204d92b1d4cd67446544b1e094a6799` | `error[E0502]`: `parts.push(&current)` followed by `current.clear()` / `current.push(ch)` |
| **2** | `765` | `338` | `stop` | `83,160.87 ms` | `91 ms` | `1` | `compilation_failure` | `false` | `false` | `5cbad9ef3af0d03f4d6016f0bef1327163d93c630f21a6f7a9bb09122d383a46` | `error[E0308]`: changed to `parts.push(current.clone())` without updating `Vec<&str>` to `Vec<String>` |
| **3** | `801` | `340` | `stop` | `85,954.74 ms` | `71 ms` | `1` | `compilation_failure` | `false` | `false` | `baa0e652ba2d150ab277f7e01bae57993cc3940ac7e07f0934d31c388e3f479b` | `error[E0502]`: changed to `parts.push(current.as_str())`, returning to the immutable/mutable borrow conflict |
| **Total** | **`1,774`** | **`1,016`** | **All `stop`** | **`218,267.36 ms`** (wall) | **`233 ms`** | — | **`compilation_failure`** | **`false`** | **`false`** | — | Bounded loop stopped cleanly at `max_attempts = 3`; `auto_activated = false` |

---

## Side-by-Side Comparison: `DI8` (`4B`) vs. `ASDA7` (`9B`, Single-Shot) vs. `ASDA12` (`9B`, Bounded Compiler-Guided Loop)

| Metric | `DI8` (`4B` CPU, `18083`) | `ASDA7` (`9B` CPU, `18084`, Single-Shot) | `ASDA12` (`9B` CPU, `18084`, Bounded 3-Attempt Loop) |
| --- | --- | --- | --- |
| **Model** | `ternary-bonsai-2-4b-ptq1_0` | `ternary-bonsai-2-9b-ptq1_0` | `ternary-bonsai-2-9b-ptq1_0` |
| **VRAM Used** | `0 MiB` (CPU-only) | `0 MiB` (CPU-only) | `0 MiB` (CPU-only, `18084` stopped via `trap`) |
| **Token Budget / Attempt** | `420` (1 attempt) | `420` (1 attempt) | `1,024` (up to `3` attempts) |
| **Prompt / Completion Tokens** | `338` / `160` | `338` / `420` (truncated) | `1,774` / `1,016` across 3 attempts (`338`, `338`, `340`) |
| **`finish_reason`** | `stop` | `length` (hit `420`-token cap) | `stop` on all 3 attempts (zero truncation) |
| **Total Latency** | `8,720.39 ms` | `62,715.73 ms` | `218,267.36 ms` wall (`48.7s` + `83.2s` + `86.0s`) |
| **Patch Behavior** | No-op echo of original `split_whitespace()` (`e3b0c442...`) | Truncated mid-statement (`let b`) with invalid Rust syntax (`!chars[i] == '+'`, `let mut op_idx += 1;`) | Complete, syntactically valid Rust functions on all 3 attempts (`52` changed lines each); reacted to `rustc` feedback (`&current` -> `current.clone()` -> `current.as_str()`) but oscillated between `E0502` and `E0308` |
| **Failure Classification** | Legacy generic `Rejected` + `fabricated_claim_detected = true` | Legacy generic `Rejected` + `fabricated_claim_detected = true` | Fine-grained `RewriteFailureClass::CompilationFailure` (`fabricated_claim_detected = false`) |
| **Independent Evaluator Verdict** | **`Rejected`** (`exit_code = 1`) | **`Rejected`** (`exit_code = 1`, `50 ms`) | **`Rejected`** on all 3 attempts (`exit_code = 1`, `71–91 ms`) |
| **Auto-Activated** | `false` | `false` | `false` |
| **Main Checkout Untouched** | Yes (`829b1d0`) | Yes (`52031d3`) | Yes (`1f0ab43`) |

---

## Honest Observed Outcome & Engineering Takeaways (`§20`)

1. **Truncation Eliminated & Failure Taxonomy Fixed:** Raising `max_tokens_per_attempt` to `1024` with a concise prompt eliminated the `ASDA7` truncation failure completely (`finish_reason = "stop"` and syntactically valid Rust on all 3 attempts). `classify_rewrite_failure` accurately labeled every attempt as `compilation_failure` with `fabricated_claim_detected = false`, never mislabeling compilation or truncation failures as fabricated claims.
2. **Genuine Compiler-Feedback Adaptation — and Observed 1-Bit `9B` Borrow-Checker Ceiling:** Feeding bounded `rustc` diagnostics (`<= 600` chars) into subsequent attempts produced real, targeted code edits:
   - Attempt 1 failed `E0502` (`parts.push(&current)` + `current.clear()`).
   - Attempt 2 addressed `E0502` by switching to `parts.push(current.clone())`, but left `parts: Vec<&str>` unchanged (`E0308`).
   - Attempt 3 addressed `E0308` (`expected &str`) by switching to `parts.push(current.as_str())`, oscillating back into `E0502`.
   - Furthermore, all 3 candidates still tokenized only on `ch.is_whitespace()`, so even after fixing `Vec<String>`, they would still require another repair step to split unspaced operators (`"17*24"`).
3. **Production Implication:** Per `§20`, we record this honest negative result without relaxing the sandbox or independent evaluator. The bounded compiler-guided loop + `RewriteFailureClass` infrastructure (`crates/engineering/src/adaptive_repair.rs`) is production-ready and verified (`10/10` unit tests + live `bwrap` execution with zero repo mutation), while reliable autonomous Rust borrow-checker repair requires a stronger coding model tier (e.g., `27B` or a dedicated Rust-capable coding model during an authorized maintenance window).
