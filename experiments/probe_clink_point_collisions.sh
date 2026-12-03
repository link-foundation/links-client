#!/usr/bin/env bash
# Probe: links of the form (n: r r) where r is not stored yet, cycles that
# clink can store, and addresses that do not exist.
#
# A missing reference is auto-created as the point (r: r r), and a name defined
# later in the same batch starts as such a point, so the pair (r r) already
# belongs to r: clink renames or merges instead of storing (n: r r).
# Usage: CLINK=/path/to/clink experiments/probe_clink_point_collisions.sh
# Bounded: every clink call gets a 512 MiB GC heap limit and a 60 s timeout.
set -u
CLINK="${CLINK:-clink}"
ROOT="$(mktemp -d)"
DB="$ROOT/points.links"
clink_bounded() {
  DOTNET_GCHeapHardLimit=0x20000000 timeout 60 "$CLINK" "$@" 2>&1
}
run() {
  echo "== $1"
  clink_bounded "$1" --db "$DB" --auto-create-missing-references --changes
  echo "-- after"
  clink_bounded "" --db "$DB" --after
}
fresh() {
  echo
  echo "## $1"
  rm -f "$ROOT"/*
}
clink_bounded --version

fresh "(b: a a) with a missing: a is created as a point, then renamed to b"
run "() ((b: a a))"

fresh "(a: b b) before b is defined in the same batch: b starts as a point"
run "() ((a: b b) (b: a a))"
fresh "the same with (b: c d): a ends up as a point"
run "() ((a: b b) (b: c d))"

fresh "(p: q q) after q is defined earlier in the batch works"
run "() ((q: r s) (p: q q))"

fresh "update to (m m) with m missing: a is merged into the new point m"
run "() ((a: x y) (a w))"
run "(((a: \$s \$t)) ((a: m m)))"

fresh "a two-cycle created in one batch, deleted from one end"
run "() ((a: b x) (b: a x) (loop: loop x) (loop a))"
run "(((a: \$s \$t)) ())"

fresh "a two-cycle made by updates, deleted from one end"
run "() ((a: x y) (b: x z))"
run "(((a: \$s \$t)) ((a: b b)))"
run "(((b: \$s \$t)) ((b: a a)))"
run "(((b: \$s \$t)) ())"

fresh "missing addresses are auto-created as points, or become the new link's address"
run "() ((5 6))"
run "() ((1 2))"
run "() ((x: 1 9))"

rm -rf "$ROOT"
