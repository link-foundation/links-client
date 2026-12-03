# clink probe evidence

Outputs of the probe scripts in `experiments/`, captured locally while working on
issue #28. Each file starts with the `clink --version` line it was produced with.

| File | Script | clink |
| --- | --- | --- |
| `probe-222.txt`, `probe-260.txt`, `probe-560.txt` | `probe_clink_named_links.sh` | 2.2.2, 2.6.0, 5.6.0 |
| `probe-zero-222.txt`, `probe-zero-560.txt` | `probe_clink_zero_and_cycles.sh` | 2.2.2, 5.6.0 |
| `probe-refs-560.txt` | `probe_clink_reference_forms.sh` | 5.6.0 |
| `probe-missing-560.txt` | `probe_clink_missing_name.sh` | 5.6.0 |
| `probe-pair-rename-560.txt` | `probe_clink_pair_rename.sh` | 5.6.0 |
| `probe-points-560.txt` | `probe_clink_point_collisions.sh` | 5.6.0 |
| `probe-star-560.txt` | `probe_clink_star.sh` | 5.6.0 |
| `probe-delete-changes-560.txt` | `probe_clink_delete_changes.sh` | 5.6.0 |
| `compare-fake-clink-560.txt` | `compare_fake_clink.mjs` (clink vs `js/tests/support/fake-clink.js`) | 5.6.0 |

Findings the clients rely on:

- `0` is never a wildcard: as a source it is "non-existent link '0'", as an index it
  matches nothing, and it cannot be created (`probe-zero-560.txt`). The clients treat
  `0` as NULL ("no link").
- Self-loops `(loop: loop loop)` and two-cycles `(a: b a) (b: a b)` are accepted
  (`probe-zero-560.txt`), so traversals must stop on revisits.
- clink 2.2.2 rewrites names that contain digits (`token_1` is printed back as
  `token_type`, `probe-222.txt`); 5.6.0 keeps them (`probe-560.txt`). CI pins 5.6.0.
- A name that does not exist, used in the index position of a restriction, matches
  every link (`probe-missing-560.txt`), so reads are filtered by id and updates and
  deletes check that the link exists first.
- Names starting with `$` are stored but printed unquoted and read back as variables
  (`probe-refs-560.txt`), so the clients reject them.
- An unquoted `*` is "any link" (address 4294967292): it cannot be created, and as
  an index it matches every link, so `(((*: $s $t)) ())` deletes the whole database.
  A quoted `'*'` is a name, which clink prints back unquoted (`probe-star-560.txt`).
  The clients always quote the name `*`.
- Large addresses such as `999999999` exhaust memory in 5.6.0 (`probe-refs-560.txt`);
  the probes run with `DOTNET_GCHeapHardLimit` and `timeout`, and the clients no
  longer derive addresses from hashes.
- Doublets are unique, and giving a new name to a pair that already exists renames
  the existing link: after `(a: x y)`, the query `() ((b: x y))` leaves only `b`
  (`probe-pair-rename-560.txt`). Bare numbers are addresses, and a named link is
  printed by name, so `(zz: 1 2)` can rename a link that is never written as `1 2`.
  The clients resolve such addresses to names and refuse both a name that is in use
  with another pair and a pair that belongs to another link.
- Updating a link to a pair that already exists, or redefining a name to such a
  pair, merges the two: links that referred to the updated link now refer to the
  link that has the pair, and a link that thereby duplicates another pair is merged
  in turn (`compare-fake-clink-560.txt`: `(settings: menu-item settings)` updated to
  `(menu-item home)` also removes `(settings home)`, which became `(home home)`).
  Batch creates register the new names first, so `(S.1: S a) (S: sequence S)` works
  in any order.
- A missing reference is auto-created as the point `(r: r r)`, and a name defined
  later in a batch is still such a point, so `(b: a a)` with `a` missing stores
  `(b: b b)` (the point `a` renamed to `b`), `(a: b b) (b: c d)` leaves `a` a point,
  and updating a link to `(m m)` with `m` missing merges it into the new point `m`
  (`probe-points-560.txt`). The clients refuse these. `(q: r s) (p: q q)` and
  two-cycles such as `(a: b x) (b: a x)` are stored as written, and deleting one
  end removes the whole cycle. A missing *address* is auto-created too: `() ((5 6))`
  creates the points `(5: 5 5)` and `(6: 6 6)`, and `() ((1 2))` with `2` missing stores
  `(2: 1 2)`, a link that refers to itself. The clients refuse addresses that do not
  exist and refer to links that do not exist yet by name.
  The JS unit tests run against an emulator of these rules, and
  `compare_fake_clink.mjs` checks the emulator against clink.
- With `--changes`, an update prints the links it changed by name, but a delete
  prints the links it removed by address, the links removed by the cascade included
  (`probe-delete-changes-560.txt`). The clients check the type markers again after
  an update that changed one, or after a delete that removed more than one link.
- Names live next to the links file, in `<stem>.names.links`, with a `<db>.lock`
  file; removing a database means removing all three (`databaseFiles` in JS).
