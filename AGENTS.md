# CognitiveOS v3 — Agent Operating Rules (`AGENTS.md`)

1. **Start Every Session at `docs/task-board.md` and `.claude/napkin.md`:**
   - Pick the first unfinished, unblocked acceptance case.
   - Label every claim with its actual execution environment (`development host / workstation`, `target Pi`, or `synthetic fixture`). Never equate cross-compilation or synthetic fixture passes with live hardware verification.
2. **Read-Only First on System State:**
   - Never install/remove system packages, modify boot/systemd/kernel settings, download multi-gigabyte models, or touch `/usr/bin` utility symlinks without a simulated change proposal and explicit owner approval.
3. **Strict Authority & Security Invariants (§15):**
   - No LLM output can grant permissions, construct shell command strings, read outside authorized scopes, or bypass `global_pause`.
   - All structured inference responses driving actions must validate against closed schemas (`#[serde(deny_unknown_fields)]`) with at most 1 repair attempt.
   - Test fakes must implement `is_test_fake() -> true`, carry a `test_fake:` backend prefix, and remain gated out of default production execution.
4. **Filesystem & Privacy Rules:**
   - Keep SQLite WAL databases and atomic file staging strictly on local POSIX `ext4` storage (never on `/run/media/gypsy/Data` `ntfs` or network mounts).
   - Never commit secrets, personal resumes, unredacted hardware serials/MACs/IPs, or model weights (`*.gguf`, `*.safetensors`).
