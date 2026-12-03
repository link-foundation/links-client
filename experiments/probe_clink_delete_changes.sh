#!/usr/bin/env bash
# Show how clink 5.x lists the links a delete removes: an update prints links
# by name, but a delete prints them by address, the cascade included. So the
# clients cannot tell by name that a delete removed a type marker along with
# the link that was asked for, and check the markers again after any delete
# that removed more than one link.
# Usage: experiments/probe_clink_delete_changes.sh /path/to/clink
set -u
CLINK="$1"; shift
export DOTNET_ROLL_FORWARD="${DOTNET_ROLL_FORWARD:-Major}"
export DOTNET_GCHeapHardLimit="${DOTNET_GCHeapHardLimit:-0x20000000}"
DIR=$(mktemp -d)
trap 'rm -rf "$DIR"' EXIT
DB="$DIR/probe.links"
run() { echo "\$ clink $*"; timeout 60 "$CLINK" "$@" --db "$DB" 2>&1 | grep -v '^   at ' | sed 's/^/    /'; echo "    [exit ${PIPESTATUS[0]}]"; }
echo "clink $("$CLINK" --version)"
run '() ((type: type type) (menu-item: type menu-item) (user: type user) (home: menu-item home))' --changes
echo "## an update of the user marker is printed by name"
run '(((user: $s $t)) ((user: home user)))' --changes
echo "## deleting home removes user too; both are printed by address"
run '(((home: $s $t)) ())' --changes
echo "## what is left"
run '((($i: $s $t)) (($i: $s $t)))' --after
echo "## deleting a link nothing refers to prints one change"
run '(((menu-item: $s $t)) ())' --changes
