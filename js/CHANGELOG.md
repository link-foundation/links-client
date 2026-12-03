# @link-foundation/links-client

## 2.0.0

### Major Changes

- 3740dc4: Name-first link identity, type markers as data and cycle-safe traversals (issue #28).

  - References are names or clink-assigned addresses; clink output is parsed with links-notation instead of a `(\d+): (\d+) (\d+)` regex, and the name `'1'` is kept apart from the address `1`.
  - Type markers (`type`, `menu-item`, `user`, `token`, `password`, `sequence`) are loaded from `src/types.lino` (or the `typesPath` option) instead of the constants 1000/2000/3000/4000; items are stored as `(name: type name)`.
  - Menu items are `(menu-item-<hash>: menu-item menu-item-<hash>)` placed with `(child parent)`; an item may have several parents or be part of a cycle, and `getMenuStructure` / `deleteMenuItem` use work lists with visited sets (repeats are marked `_ref: true`). `deleteMenuItem` deletes only menu items and returns false for other names, such as type markers, and `DELETE /menu/item/:itemId` answers 404 for them.
  - Users, tokens and passwords are named links with `(token user)` and `(password user)` ownership links instead of hash-derived numeric ids. `deleteUser`, `deleteToken` and `deletePassword` delete only users, tokens and passwords and return false for other names, and `DELETE /api/auth-data/users/:userId` and `/tokens/:tokenId` answer 404 for them.
  - The name `*` is always quoted: clink reads an unquoted `*` as "any link", so updating or deleting the link named `*` would have changed every link.
  - `updateLink` and `deleteLink` make the next `ensureTypes` check the type markers again when they change a marker or delete more than one link (clink lists deleted links by address, so a marker removed by a cascade cannot be recognised by name), instead of reusing a stale result.
  - RecursiveLinks stores lists longer than two as explicit sequences `(S: sequence S)`, `(S.1: S e1)`, ... and reads cyclic links without looping. `readAsNested` expands each link once, so shared structure such as `(n2: n1 n1)` repeated 40 levels deep is read in linear time.
  - ILinks `Any` is the variable `$any`; `Null` is address 0, which clink treats as no link. Requests that clink would turn into silent renames or merges are refused.
  - Requires clink 5.x (5.6.0 in CI, on .NET 10); clink 2.x corrupts names with digits. Tests run against an in-memory emulator of clink and, when clink is installed, against a real clink in temporary databases.

  See DATA_MODEL.md for the full model and the clink behaviour it relies on.

## 1.2.0

### Minor Changes

- 69f0901: Add TypeScript declarations for the JavaScript package's public API.

## 1.1.0

### Minor Changes

- bb1b02f: Add per-language CI/CD workflows and Rust translation

  **New Features:**

  - Added Rust translation of the links-client library with full API parity
  - Per-language versioning: JavaScript uses .changeset, Python/Rust use changelog.d

  **CI/CD Improvements:**

  - Moved JavaScript .changeset to js/.changeset folder
  - Added rust.yml workflow for Rust CI/CD
  - Added changelog.d support to Python and Rust workflows
  - Added path filtering to all workflows for better efficiency
  - Each language can now release independently
