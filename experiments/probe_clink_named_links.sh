#!/usr/bin/env bash
# Probe how a clink binary handles the name-first queries used by links-client.
# Usage: experiments/probe_clink_named_links.sh /path/to/clink [extra clink flags]
# Each step runs against a fresh temporary database unless stated otherwise.
set -u
CLINK="$1"; shift
EXTRA=("$@")
export DOTNET_ROLL_FORWARD="${DOTNET_ROLL_FORWARD:-Major}"
DIR=$(mktemp -d)
trap 'rm -rf "$DIR"' EXIT
DB="$DIR/probe.links"
run() { echo "\$ clink $1"; "$CLINK" "$1" --db "$DB" "${EXTRA[@]}" --changes --after 2>&1 | sed 's/^/    /'; echo "    [exit ${PIPESTATUS[0]}]"; }
echo "clink $("$CLINK" --version)"
echo "## 1. self-referential type seed and a type marker (strict-mode friendly)"
run '() ((type: type type))'
run '() ((menu-item: type menu-item))'
echo "## 2. create the same named link twice"
run '() ((menu-item: type menu-item))'
echo "## 3. instance + anonymous relation between names"
run '() ((user_1: user_1 user_1))'
run '() ((token_1: type token_1))'
run '() ((token_1 user_1))'
echo "## 4. read by name with variables"
run '(((token_1: $s $t)) ((token_1: $s $t)))'
echo "## 5. update by name"
run '(((token_1: $s $t)) ((token_1: menu-item token_1)))'
echo "## 6. delete a named link that other links still reference"
run '(((user_1: $s $t)) ())'
echo "## 7. quoted names (spaces, Cyrillic, numeric-looking, dots)"
run "() (('Главное меню': type 'Главное меню'))"
run "() (('1': '1' '1'))"
run '() ((menu-item.abc: menu-item menu-item.abc))'
echo "## 8. zero as a reference"
run '() ((type 0))'
echo "## 9. self-loop and two-cycle by address"
run '() ((a: b a) (b: a b))'
echo "## 10. read everything"
run '((($i: $s $t)) (($i: $s $t)))'
