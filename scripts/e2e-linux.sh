#!/usr/bin/env bash
# End-to-end check of a REAL clean, meant to run inside docker/Dockerfile's container.
# It builds a synthetic home directory and verifies what Tidy removes and what it leaves.
# Refuses to run outside a container so it can never touch a real home directory.
set -euo pipefail

if [ ! -f /.dockerenv ] && [ "${TIDY_E2E_ALLOW_HOST:-}" != "yes-i-know" ]; then
  echo "refusing to run outside a container (this performs real deletions)" >&2
  exit 2
fi

TIDY="${TIDY:-/build/target/release/tidy}"
export HOME="$(mktemp -d /home/tester/e2e-home.XXXXXX)"
unset XDG_CACHE_HOME XDG_DATA_HOME XDG_CONFIG_HOME
WORK="$(mktemp -d)"
fail() { echo "FAIL: $*" >&2; exit 1; }
exists() { [ -e "$1" ] || fail "expected to exist: $1"; }
gone()   { [ ! -e "$1" ] || fail "expected to be removed: $1"; }
old() { touch -d "30 days ago" "$@"; }

# --- fixture -----------------------------------------------------------------------------
mkdir -p "$HOME/.cache/myapp" "$HOME/.cache/fresh" "$HOME/.cache/pip/http" \
         "$HOME/.ssh" "$HOME/Documents" "$HOME/dupes/a" "$HOME/dupes/b"
head -c 200000 /dev/urandom > "$HOME/.cache/myapp/stale.bin"
head -c 100000 /dev/urandom > "$HOME/.cache/fresh/new.bin"            # too new to qualify
head -c 100000 /dev/urandom > "$HOME/.cache/pip/http/wheel.bin"       # Review risk: not pre-selected
echo "private key" > "$HOME/.ssh/id_test"                             # protected
echo "my thesis" > "$HOME/Documents/thesis.txt"                       # never in scope
head -c 300000 /dev/urandom > "$HOME/dupes/a/video.bin"
cp "$HOME/dupes/a/video.bin" "$HOME/dupes/b/video-copy.bin"
head -c 300000 /dev/urandom > "$HOME/dupes/unique.bin"
old "$HOME/.cache/myapp/stale.bin" "$HOME/.cache/myapp" "$HOME/.cache/pip/http/wheel.bin" \
    "$HOME/.cache/pip/http" "$HOME/.cache/pip"

# --- scan, plan, dry run -------------------------------------------------------------------
"$TIDY" scan --save-plan "$WORK/plan.json" > "$WORK/scan.txt"
grep -q "myapp" "$WORK/plan.json" || fail "stale cache missing from plan"
! grep -q "wheel.bin" "$WORK/plan.json" || fail "Review item was pre-selected"

"$TIDY" clean --plan "$WORK/plan.json" > "$WORK/dry.txt"
grep -q "DRY RUN" "$WORK/dry.txt" || fail "dry run not labelled"
exists "$HOME/.cache/myapp/stale.bin"

# --- tampered plan: a protected file smuggled in must be refused ---------------------------
python3 - "$WORK/plan.json" "$HOME/.ssh/id_test" "$WORK/evil.json" <<'PY'
import json, sys
plan = json.load(open(sys.argv[1]))
plan["items"].append({"target_id": "linux.cache", "path": sys.argv[2], "bytes": 12})
json.dump(plan, open(sys.argv[3], "w"))
PY
"$TIDY" clean --plan "$WORK/evil.json" --yes > "$WORK/evil.txt" 2>&1 || true
exists "$HOME/.ssh/id_test"
grep -qi "refused" "$WORK/evil.txt" || fail "tampered item was not reported as refused"

# --- the real clean ------------------------------------------------------------------------
"$TIDY" clean --plan "$WORK/plan.json" --yes > "$WORK/real.txt"
gone   "$HOME/.cache/myapp/stale.bin"
exists "$HOME/.cache/fresh/new.bin"
exists "$HOME/.cache/pip/http/wheel.bin"
exists "$HOME/.ssh/id_test"
exists "$HOME/Documents/thesis.txt"
AUDIT="$HOME/.local/share/Tidy/audit.jsonl"
exists "$AUDIT"
grep -q '"outcome":"done"' "$AUDIT" || grep -qi 'done' "$AUDIT" || fail "no 'done' record in audit log"

# --- duplicates ------------------------------------------------------------------------------
"$TIDY" dupes "$HOME/dupes" --min-size 1k --keep shortest --save-plan "$WORK/dup.json" > "$WORK/dup.txt"
grep -q "1 groups" "$WORK/dup.txt" || fail "duplicate group not found"
"$TIDY" dupes-clean --plan "$WORK/dup.json" > "$WORK/dupdry.txt"
exists "$HOME/dupes/b/video-copy.bin"
"$TIDY" dupes-clean --plan "$WORK/dup.json" --yes > "$WORK/dupreal.txt"
exists "$HOME/dupes/a/video.bin"
gone   "$HOME/dupes/b/video-copy.bin"
exists "$HOME/dupes/unique.bin"
# Moved to the Trash, not destroyed.
find "$HOME/.local/share/Trash/files" -name 'video-copy*' | grep -q . || fail "duplicate not in Trash"

# --- startup entries: disable/enable only ---------------------------------------------------
mkdir -p "$HOME/.config/autostart"
printf '[Desktop Entry]\nType=Application\nName=Demo\nExec=/bin/true\n' > "$HOME/.config/autostart/demo.desktop"
"$TIDY" startup list | grep -q "autostart:demo.desktop" || fail "startup entry not listed"
"$TIDY" startup disable autostart:demo.desktop > "$WORK/dry-disable.txt"
grep -q "DRY RUN" "$WORK/dry-disable.txt" || fail "startup disable without --yes was not a dry run"
grep -q "Hidden=true" "$HOME/.config/autostart/demo.desktop" && fail "dry run changed the entry"
"$TIDY" startup disable autostart:demo.desktop --yes > /dev/null
grep -q "Hidden=true" "$HOME/.config/autostart/demo.desktop" || fail "entry not disabled"
exists "$HOME/.config/autostart/demo.desktop"   # disabled, never deleted
# undo from the journal puts it back, and refuses if something changed it meanwhile
CHANGE="$("$TIDY" history | grep "can undo" | head -1 | cut -d' ' -f1)"
[ -n "$CHANGE" ] || fail "no change recorded in history"
"$TIDY" undo "$CHANGE" > "$WORK/undo-dry.txt"
grep -q "DRY RUN" "$WORK/undo-dry.txt" || fail "undo without --yes was not a dry run"
grep -q "Hidden=true" "$HOME/.config/autostart/demo.desktop" || fail "undo dry run changed the entry"
"$TIDY" undo "$CHANGE" --yes > /dev/null
grep -q "Hidden=false" "$HOME/.config/autostart/demo.desktop" || fail "undo did not re-enable the entry"
if "$TIDY" undo "$CHANGE" --yes 2>/dev/null; then fail "undo ran twice"; fi
# changed in the meantime: disable, someone re-enables by hand, undo must leave it alone
"$TIDY" startup disable autostart:demo.desktop --yes > /dev/null
CHANGE2="$("$TIDY" history | grep "can undo" | head -1 | cut -d' ' -f1)"
sed -i 's/Hidden=true/Hidden=false/' "$HOME/.config/autostart/demo.desktop"
if "$TIDY" undo "$CHANGE2" --yes 2>/dev/null; then fail "undo overrode a later change"; fi
"$TIDY" startup disable autostart:demo.desktop --yes > /dev/null
"$TIDY" startup enable autostart:demo.desktop --yes > /dev/null
grep -q "Hidden=false" "$HOME/.config/autostart/demo.desktop" || fail "entry not re-enabled"
if "$TIDY" startup disable "autostart:../../Documents/thesis.txt" --yes 2>/dev/null; then fail "path-escaping id accepted"; fi
exists "$HOME/Documents/thesis.txt"

echo "E2E OK: real clean removed only what it should; protected, new, Review and unique files were left alone."
