#!/usr/bin/env bash
# Show that clink 5.x reads an unquoted `*` as "any link" (address 4294967292)
# and a quoted `'*'` as a name, which it prints back unquoted. links-client
# therefore always quotes the name `*`.
# Usage: experiments/probe_clink_star.sh /path/to/clink
set -u
CLINK="$1"; shift
export DOTNET_ROLL_FORWARD="${DOTNET_ROLL_FORWARD:-Major}"
export DOTNET_GCHeapHardLimit="${DOTNET_GCHeapHardLimit:-0x20000000}"
DIR=$(mktemp -d)
trap 'rm -rf "$DIR"' EXIT
DB="$DIR/probe.links"
run() { echo "\$ clink $*"; timeout 60 "$CLINK" "$@" --db "$DB" 2>&1 | grep -v '^   at ' | sed 's/^/    /'; echo "    [exit ${PIPESTATUS[0]}]"; }
echo "clink $("$CLINK" --version)"
run '() ((type: type type) (user: type user) (alice: user alice))' --changes
echo "## create a link named * without quotes"
run '() ((*: user *))' --changes
echo "## create a link named * with quotes"
run "() (('*': user '*'))" --changes
echo "## read * with quotes"
run "((('*': \$s \$t)) (('*': \$s \$t)))" --changes
echo "## read * without quotes"
run '(((*: $s $t)) ((*: $s $t)))' --changes
echo "## delete * with quotes"
run "((('*': \$s \$t)) ())" --changes
echo "## what is left"
run '((($i: $s $t)) (($i: $s $t)))' --after
echo "## delete * without quotes"
run '(((*: $s $t)) ())' --changes
echo "## what is left"
run '((($i: $s $t)) (($i: $s $t)))' --after
