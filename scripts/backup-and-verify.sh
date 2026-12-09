#!/bin/sh
# CognitiveOS v3 — Online SQLite WAL Backup, SHA-256 Verification, Restore Drill & Retention Prune
set -eu
umask 077

SOURCE=""
BACKUP_DIR=""
KEEP=7
LABEL=""

while [ "$#" -gt 0 ]; do
    case "$1" in
        --source) SOURCE=$2; shift 2 ;;
        --backup-dir) BACKUP_DIR=$2; shift 2 ;;
        --keep) KEEP=$2; shift 2 ;;
        --label) LABEL=$2; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

if [ -z "$SOURCE" ] || [ -z "$BACKUP_DIR" ]; then
    echo "usage: $0 --source <sqlite.db> --backup-dir <dir> [--keep N] [--label tag]" >&2
    exit 2
fi

case "$KEEP" in
    ''|*[!0-9]*) echo "--keep must be a positive integer" >&2; exit 2 ;;
esac
[ "$KEEP" -ge 1 ] || { echo "--keep must be >= 1" >&2; exit 2; }
[ -f "$SOURCE" ] || { echo "source database not found: $SOURCE" >&2; exit 1; }

mkdir -p "$BACKUP_DIR"

# Enforce local POSIX ext4 (never NTFS/FAT for SQLite WAL backups).
SRC_FS=$(findmnt -T "$SOURCE" -no FSTYPE 2>/dev/null || echo unknown)
DST_FS=$(findmnt -T "$BACKUP_DIR" -no FSTYPE 2>/dev/null || echo unknown)
if [ "$SRC_FS" != "ext4" ] || [ "$DST_FS" != "ext4" ]; then
    echo "refusing backup outside ext4 (source=$SRC_FS dest=$DST_FS)" >&2
    exit 1
fi

STAMP=$(date -u +%Y%m%dT%H%M%SZ)
if [ -n "$LABEL" ]; then
    BASENAME="cognitive-backup-${STAMP}-${LABEL}.db"
else
    BASENAME="cognitive-backup-${STAMP}-$$.db"
fi

TARGET="$BACKUP_DIR/$BASENAME"
TMP_TARGET="$BACKUP_DIR/.${BASENAME}.tmp"

python3 - "$SOURCE" "$TMP_TARGET" <<'PY'
import sqlite3
import sys

src_path, dst_path = sys.argv[1], sys.argv[2]
with sqlite3.connect(f"file:{src_path}?mode=ro", uri=True) as src:
    with sqlite3.connect(dst_path) as dst:
        src.backup(dst)
        check = dst.execute("PRAGMA integrity_check").fetchone()
        if check != ("ok",):
            raise SystemExit(f"backup integrity_check failed: {check!r}")
PY

mv "$TMP_TARGET" "$TARGET"
(
    cd "$BACKUP_DIR"
    sha256sum "$BASENAME" > "${BASENAME}.sha256"
    sha256sum -c --status "${BASENAME}.sha256"
)

# Disposable restore drill in a private temp directory.
DRILL_DIR=$(mktemp -d "$BACKUP_DIR/.restore-drill-XXXXXXXX")
trap 'rm -rf "$DRILL_DIR"' EXIT
cp "$TARGET" "$DRILL_DIR/restored.db"
python3 - "$DRILL_DIR/restored.db" <<'PY'
import sqlite3
import sys

with sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True) as conn:
    check = conn.execute("PRAGMA integrity_check").fetchone()
    if check != ("ok",):
        raise SystemExit(f"restore drill integrity_check failed: {check!r}")
PY
rm -rf "$DRILL_DIR"
trap - EXIT

# Prune backups beyond KEEP newest verified snapshots (sorted lexicographically by UTC timestamp).
python3 - "$BACKUP_DIR" "$KEEP" <<'PY'
from pathlib import Path
import sys

backup_dir = Path(sys.argv[1])
keep = int(sys.argv[2])
backups = sorted(
    [p for p in backup_dir.iterdir() if p.is_file() and p.name.startswith("cognitive-backup-") and p.name.endswith(".db")],
    key=lambda p: p.name,
)
to_prune = backups[:-keep] if len(backups) > keep else []
for old in to_prune:
    old.unlink(missing_ok=True)
    Path(str(old) + ".sha256").unlink(missing_ok=True)
PY

echo "Verified online backup: $TARGET"
