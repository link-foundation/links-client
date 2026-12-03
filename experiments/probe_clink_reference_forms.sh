#!/usr/bin/env bash
# Probe the reference forms links-client sends to clink: quoted names that
# look like numbers or variables, names with quote characters, restrictions
# by name, missing names and large addresses.
# Usage: experiments/probe_clink_reference_forms.sh /path/to/clink
# Every call is bounded: a 512 MiB managed-heap limit and a 60 s timeout.
set -u
CLINK="$1"; shift
export DOTNET_ROLL_FORWARD="${DOTNET_ROLL_FORWARD:-Major}"
export DOTNET_GCHeapHardLimit="${DOTNET_GCHeapHardLimit:-0x20000000}"
DIR=$(mktemp -d)
trap 'rm -rf "$DIR"' EXIT
DB="$DIR/probe.links"
run() { echo "\$ clink $*"; timeout 60 "$CLINK" "$@" --db "$DB" 2>&1 | grep -v '^   at ' | sed 's/^/    /'; echo "    [exit ${PIPESTATUS[0]}]"; }
echo "clink $("$CLINK" --version)"
echo "## small addresses with auto-create, then update and delete by address"
run '() ((10 20))' --auto-create-missing-references --changes
run '(((19: $s $t)) ((19: 30 40)))' --auto-create-missing-references --changes
run '(((19: $s $t)) ())' --changes
echo "## quoted names that look like variables or contain quotes"
run "() (('\$x': '\$x' '\$x'))" --changes
run "() ((\"a'b\": \"a'b\" \"a'b\"))" --changes
echo "## reading a name that does not exist (strict and auto-create)"
run "(((missing: \$s \$t)) ((missing: \$s \$t)))" --changes
run "(((missing: \$s \$t)) ((missing: \$s \$t)))" --auto-create-missing-references --changes
echo "## restriction by name in the source position"
run '() ((type: type type) (menu-item: type menu-item) (home: menu-item home) (about: menu-item about))' --changes
run '((($i: menu-item $t)) (($i: menu-item $t)))' --changes
echo "## create many links in one substitution, defined in any order"
run '() ((child: menu-item child) (child home) (home child))' --changes
echo "## deleting a named link that a relation references"
run '(((home: $s $t)) ())' --changes
echo "## final state"
run '((($i: $s $t)) (($i: $s $t)))' --after
echo "## a large address in a fresh database (the old hash-derived ids were up to 10^9)"
DB="$DIR/large.links"
run '() ((999999999 888888888))' --auto-create-missing-references --changes
