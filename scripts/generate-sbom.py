#!/usr/bin/env python3
"""Generate docs/sbom-dependencies.md from offline Cargo metadata (§19 Phase 12)."""

import json
import subprocess
from pathlib import Path


def main() -> int:
    root = Path(__file__).resolve().parent.parent
    raw = subprocess.check_output(
        [
            "cargo",
            "metadata",
            "--offline",
            "--filter-platform",
            "x86_64-unknown-linux-gnu",
            "--format-version",
            "1",
        ],
        cwd=str(root),
        text=True,
    )
    meta = json.loads(raw)
    workspace_ids = set(meta.get("workspace_members", []))

    workspace_pkgs = []
    third_party = []
    for pkg in sorted(meta["packages"], key=lambda p: (p["name"], p["version"])):
        entry = (
            pkg["name"],
            pkg["version"],
            pkg.get("license") or "UNSPECIFIED",
        )
        if pkg["id"] in workspace_ids:
            workspace_pkgs.append(entry)
        else:
            third_party.append(entry)

    lines = [
        "# CognitiveOS v3 — Software Bill of Materials (SBOM)",
        "",
        "- **Source:** Generated offline from `Cargo.lock` via `cargo metadata --offline --format-version 1`.",
        f"- **Workspace crates:** {len(workspace_pkgs)}",
        f"- **Pinned third-party packages:** {len(third_party)}",
        "",
        "## Workspace Crates",
        "",
        "| Crate | Version | License |",
        "|---|---|---|",
    ]
    for name, ver, lic in workspace_pkgs:
        lines.append(f"| `{name}` | `{ver}` | `{lic}` |")

    lines.extend(
        [
            "",
            "## Third-Party Resolved Dependencies",
            "",
            "| Crate | Version | License |",
            "|---|---|---|",
        ]
    )
    for name, ver, lic in third_party:
        lines.append(f"| `{name}` | `{ver}` | `{lic}` |")

    out_path = root / "docs" / "sbom-dependencies.md"
    out_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"Wrote {out_path} ({len(workspace_pkgs)} workspace, {len(third_party)} third-party)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
