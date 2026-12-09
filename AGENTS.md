# CognitiveOS v3 — Agent Operating Rules (`AGENTS.md`)

Shared durable operating contract for **Google Antigravity** and **OpenAI Codex** (§13.3). Both agents MUST read this file, [`HANDOFF.md`](HANDOFF.md), and [`docs/task-board.md`](docs/task-board.md) at the start of every session.

1. **Single-Writer & Handoff Protocol (§13.3):**
   - Run **one active writer** per Git worktree at a time.
   - Before editing any file, inspect `git status --short --branch`, staged/unstaged diffs, untracked files, and [`HANDOFF.md`](HANDOFF.md); preserve existing work in progress and check for any surviving child processes.
   - Complete one vertical slice at a time. Refresh [`HANDOFF.md`](HANDOFF.md) after every verified test milestone and before any long or external operation so the other agent can take over cleanly on abrupt quota cutoff.
2. **Environment Labeling & Honesty (§0, §1, §18):**
   - Pick the first unfinished, unblocked acceptance case from [`docs/task-board.md`](docs/task-board.md) and review [`.claude/napkin.md`](.claude/napkin.md).
   - Label every result with its actual execution environment (`[Host: Ubuntu 26.04.1 Workstation]`, `[Target: Pi 4B Debian 13.6]`, `[Fixture: Synthetic]`, or `[Fixture: Loopback HTTP Wire Test]`). Never present a cross-build, mock, or wire stub as a real hardware/model benchmark.
3. **Approval Gates on System State & Downloads (§3, §4, §6):**
   - Never install/remove system packages, modify boot/systemd/kernel settings, or download multi-hundred-MB model/runtime binaries without presenting exact sizes, SHA-256 digests, and rollback steps and receiving owner approval. Continue unblocked local slices while waiting.
4. **Strict Authority & Security Invariants (§15):**
   - No LLM output can grant permissions, construct shell command strings, read outside authorized scopes, or bypass `global_pause`.
   - All structured inference responses driving actions must validate against closed schemas (`#[serde(deny_unknown_fields)]`) with at most 1 repair attempt.
   - Test fakes must implement `is_test_fake() -> true`, carry a `test_fake:` backend prefix, and remain rejected by default production policy (`allow_labeled_test_fake = false`).
5. **Filesystem & Privacy Rules:**
   - Keep SQLite WAL databases and atomic file staging strictly on local POSIX `ext4` storage (never on `/run/media/gypsy/Data` `ntfs` or network mounts).
   - Never commit secrets, personal resumes, unredacted hardware serials/MACs/IPs, or model weights (`*.gguf`, `*.safetensors`).
