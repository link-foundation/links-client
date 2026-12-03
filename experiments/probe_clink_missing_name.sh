#!/usr/bin/env bash
# Show that clink 5.x resolves an unknown name in a restriction like a
# variable: reading, updating or deleting a missing name touches every link.
# links-client therefore checks that a reference exists before it sends a
# restriction by name.
# Usage: experiments/probe_clink_missing_name.sh /path/to/clink
set -u
CLINK="$1"; shift
export DOTNET_ROLL_FORWARD="${DOTNET_ROLL_FORWARD:-Major}"
export DOTNET_GCHeapHardLimit="${DOTNET_GCHeapHardLimit:-0x20000000}"
DIR=$(mktemp -d)
trap 'rm -rf "$DIR"' EXIT
DB="$DIR/probe.links"
run() { echo "\$ clink $*"; timeout 60 "$CLINK" "$@" --db "$DB" 2>&1 | grep -v '^   at ' | sed 's/^/    /'; echo "    [exit ${PIPESTATUS[0]}]"; }
echo "clink $("$CLINK" --version)"
run '() ((type: type type) (menu-item: type menu-item) (home: menu-item home))' --changes
echo "## read a missing name"
run '(((missing: $s $t)) ((missing: $s $t)))' --changes
echo "## a missing name in the source position"
run '((($i: missing $t)) (($i: missing $t)))' --changes
echo "## delete a missing name"
run '(((missing: $s $t)) ())' --changes
echo "## what is left"
run '((($i: $s $t)) (($i: $s $t)))' --after
