#!/usr/bin/env bash
# Verify how clink treats the number 0 (wildcard or NULL) and whether
# self-referential / cyclic links are accepted.
# Usage: experiments/probe_clink_zero_and_cycles.sh /path/to/clink
set -u
CLINK="$1"; shift
export DOTNET_ROLL_FORWARD="${DOTNET_ROLL_FORWARD:-Major}"
DIR=$(mktemp -d)
trap 'rm -rf "$DIR"' EXIT
DB="$DIR/probe.links"
run() { echo "\$ clink $*"; "$CLINK" "$@" --db "$DB" 2>&1 | grep -v '^   at ' | sed 's/^/    /'; echo "    [exit ${PIPESTATUS[0]}]"; }
echo "clink $("$CLINK" --version)"
echo "## seed: point (1: 1 1), (2: 2 2) and (3: 1 2)"
run '() ((1 2))' --auto-create-missing-references --changes
echo "## 0 in the source position of a restriction"
run '((($i: 0 $t)) (($i: 0 $t)))' --changes
echo "## 0 in the index position of a restriction"
run '(((0: $s $t)) ((0: $s $t)))' --changes
echo "## 0 in a substitution without auto-create"
run '() ((1 0))' --changes
echo "## 0 in a substitution with auto-create"
run '() ((1 0))' --auto-create-missing-references --changes
echo "## self-loop by name and a two-cycle"
run '() ((loop: loop loop))' --changes
run '() ((a: b a) (b: a b))' --changes
echo "## structure view stops on revisits"
run '((($i: $s $t)) (($i: $s $t)))' --after
