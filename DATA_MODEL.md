# Data model

This document describes how links-client stores data in a
[link-cli](https://github.com/link-foundation/link-cli) (`clink`) database.
JavaScript, Python and Rust use the same model, so a database written by one
client can be read by the others. It replaces the numeric model of
links-client 1.x (issue
[#28](https://github.com/link-foundation/links-client/issues/28)).

## References are names first

A link is a doublet `(id: source target)`. Each of `id`, `source` and `target`
is a **reference**:

- a **name** (a string such as `home`, `user_42` or `Главное`), or
- an **address** (a positive integer that clink assigned to an anonymous link).

Names are how the clients identify data. Addresses are used only for links
that have no name, such as the relation `(about home)`. The name `"1"` and the
address `1` are different references: clink prints a name made only of digits
in quotes (`'1'`), and the clients keep the two apart in every language.
The clients also quote the name `*`, because clink reads an unquoted `*` as
"any link": a delete of the link named `*` would otherwise delete every link
(`experiments/evidence/probe-star-560.txt`).

clink output is parsed with [links-notation](https://github.com/link-foundation/links-notation),
so names with digits, spaces, punctuation or non-Latin letters read back
unchanged. Names that start with `$` are rejected, because clink reads them
back as variables.

## Type markers are data

The markers that give links a meaning are defined in a links-notation file,
not in code. The default file ships with every client
(`js/src/types.lino`, `python/links_client/types.lino`, `rust/src/types.lino`):

```lino
type: type type
menu-item: type menu-item
user: type user
token: type token
password: type password
sequence: type sequence
```

The seed follows the meta-ontology kernel bootstrap
(`networks/kernel/bootstrap.lino`): `type` is the type of types, and every
other marker is an instance of `type`. Instances of a marker are written the
same way, for example `(home: menu-item home)`.

The services load the file into the database before they write (`ensureTypes`
/ `ensure_types`; loading is idempotent) and look markers up by name. Pass
another file with the `typesPath` option (JS), the `types_path` option
(Python) or `LinkDBService::with_types_file` (Rust) to rename or add markers. A file whose entries are not `name: source target`
doublets, or that lacks a marker a service needs, is rejected with an error.

## What the services store

| Data | Links |
| --- | --- |
| Menu item | `(menu-item-<hash>: menu-item menu-item-<hash>)`; the item fields are stored in `<data dir>/<name>.json` |
| Menu placement | `(child parent)`; an item without a parent is a root item |
| User | `(user_<n>: user user_<n>)` |
| Token, password | `(token_<n>: token token_<n>)` and `(token_<n> user_<n>)`; the same with `password` and `pwd_<n>` |
| Sequence of n elements | `(S: sequence S)`, `(S.1: S e1)`, `(S.2: S.1 e2)`, …, `(S.n: S.(n-1) en)` |

`<hash>` is the first 12 hex digits of the SHA-256 of the item's JSON, written
as JavaScript's `JSON.stringify` writes it: no spaces, keys that are array
indices (`"1"`, `"10"`) first in ascending order and the other keys in
insertion order, and numbers as JavaScript prints them (`1` for `1.0`, `1e-7`,
`1e+21`). The Python and Rust clients write the same text, so the same item gets
the same name in every client. A parent of `null` / `None` (or
`0`, the NULL address) stores a root item, without a placement link. Menu reads
add `_itemId` (the item name), `_linkId` (the placement link, or the item name
for a root item), `_parentId` (in the flat list) and `_ref` (see below) to the
stored fields.

`clearAllMenus` / `clear_all_menus` and `clearAllAuthData` /
`clear_all_auth_data` delete every link in the database, type markers
included; the markers are loaded again before the next write. Lists with two elements become a
plain doublet `(source target)`; longer lists become an explicit sequence
instead of a chain of anonymous links.

## Cycles are legal data

A link may refer to itself (`(loop: loop loop)`), two links may refer to each
other, and a menu item may have several parents or be its own ancestor. Every
traversal (reading a menu, deleting a menu item, reading a link as a nested
value, reading a sequence) uses a work list and a visited set, so each link is
followed once:

- `getMenuStructure` / `get_menu_structure` lists an item again under each of
  its parents, but marks the repeat with `_ref: true` and does not expand it.
  Items that are only reachable through a cycle are listed at the top level.
- `deleteMenuItem` / `delete_menu_item` removes the item and every item below
  it, following each item once. It deletes nothing and returns false for a
  name that is not a menu item, such as a type marker, because deleting a
  marker would cascade to all of its instances. For the same reason
  `deleteUser` / `delete_user`, `deleteToken` / `delete_token` and
  `deletePassword` / `delete_password` delete only users, tokens and passwords
  and return false for any other name.
- `readAsNested` / `read_as_nested` expands each link once. A link that occurs
  inside its own expansion is returned as the plain reference, and any other
  repeat is the same value as its first expansion, so
  `(n1: a b) (n2: n1 n1) … (n40: n39 n39)` is read in 40 steps, not 2^39.
- Converting a host value that contains itself (for example a Python list that
  contains itself) to links is refused with an error.

## ILinks constants

- `Null` (`NULL`) is the address `0`. clink treats `0` as "no link": it matches
  nothing and cannot be stored.
- `Any` (`ANY`) is the variable `$any`. It matches every reference.
- Reads use the universal form `((($i: $s $t)) (($i: $s $t)))`; creates,
  updates and deletes are restriction/substitution pairs.
- `update` and `delete` act on the first link that matches the restriction, as
  in 1.x; `count` and `each` see every match.

## clink behaviour the clients depend on

The clients need clink 5.x (CI installs 5.6.0, which runs on .NET 10). The
probe scripts and their outputs are in [`experiments/`](experiments/) and
[`experiments/evidence/`](experiments/evidence/README.md).

- **0 is NULL, not a wildcard.** As a source it is a non-existent link, as an
  index it matches nothing, and it cannot be created.
- **clink 2.x corrupts names with digits.** clink 2.2.2 prints `token_1` back as
  `token_type`; 5.6.0 keeps names intact. The test suites refuse clink older
  than 5.0, and CI sets `LINKS_CLIENT_REQUIRE_CLINK=1` so a missing or older
  clink fails instead of skipping.
- **A missing name matches everything.** A name that does not exist, used as the
  index of a restriction, matches every link. The clients filter reads by id
  and check that a link exists before they update or delete it.
- **Missing references are created as points.** With
  `--auto-create-missing-references`, a missing name `r` becomes `(r: r r)`. A
  missing address is created too, so `() ((1 2))` with `2` missing stores
  `(2: 1 2)`. The clients refuse addresses that do not exist and refuse
  requests where a new point would collide with a link being defined, such as
  `(b: a a)` with `a` missing.
- **Doublets are unique.** Giving a new name to a pair that already exists
  renames the existing link, so the clients refuse a name for a pair that
  already belongs to another link, and a name that is in use with another pair.
- **Updates can merge links.** Updating a link to a pair that another link
  already has merges the two, and links that referred to the updated link now
  refer to the survivor. The clients report the surviving link.
- **Deletes cascade.** Deleting a link deletes every link that refers to it,
  transitively; deleting one end of a cycle deletes the whole cycle.
- **Names live in a side file.** A database `db.links` has its names in
  `db.names.links` and a lock in `db.links.lock`; removing a database removes
  all three (`databaseFiles` / `database_files`).
- **Large addresses exhaust memory.** Addresses such as `999999999` make clink
  5.6.0 run out of memory, so the clients never derive addresses from hashes.
