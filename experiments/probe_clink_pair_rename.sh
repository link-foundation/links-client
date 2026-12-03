#!/usr/bin/env bash
# Probe: what does clink do when a new *name* is given to a pair that already exists?
# Usage: CLINK=/path/to/clink experiments/probe_clink_pair_rename.sh
# Bounded: every clink call gets a 512 MiB GC heap limit and a 60 s timeout.
set -u
CLINK="${CLINK:-clink}"
DB="$(mktemp -d)/pair.links"
run() {
  echo "== $1"
  DOTNET_GCHeapHardLimit=0x20000000 timeout 60 "$CLINK" "$1" --db "$DB" --auto-create-missing-references --changes 2>&1
  echo "-- after"
  DOTNET_GCHeapHardLimit=0x20000000 timeout 60 "$CLINK" "" --db "$DB" --after 2>&1
}
run "() ((a: x y))"
run "() ((b: x y))"
run "() ((x z))"
run "() ((c: x z))"
run "() ((d: x w) (e: x w))"
# Bare numbers are addresses. Address 1 is the named link x and 2 is y, so
# (zz: 1 2) is the pair (x y), which belongs to b: b is renamed to zz.
echo "== read address 1 (printed by name)"
DOTNET_GCHeapHardLimit=0x20000000 timeout 60 "$CLINK" '(((1: $s $t)) ((1: $s $t)))' --db "$DB" --changes 2>&1
run "() ((zz: 1 2))"
# clink keeps names next to the links file, in <stem>.names.links
echo "== database files"
ls "$(dirname "$DB")"
rm -rf "$(dirname "$DB")"
