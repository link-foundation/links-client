### Changed

- References are names or clink-assigned addresses; clink output is parsed with links-notation instead of a `(\d+): (\d+) (\d+)` regex, and the name `"1"` is kept apart from the address `1` (issue #28).
- Type markers (`type`, `menu-item`, `user`, `token`, `password`, `sequence`) are loaded from `links_client/types.lino` (or `types_path=`) instead of numeric constants; entities are stored as `(name: type name)`.
- Menu items are `(menu-item-<hash>: menu-item menu-item-<hash>)` placed with `(child parent)`, with the same names as the JavaScript client; `parent_id=None` means the root.
- Users, tokens and passwords are named links with `(token user)` and `(password user)` ownership links.
- `ILinks` constants: `ANY` is the variable `$any` and `NULL` is address 0, which clink treats as no link. `ILinks.update` refuses renames.
- Requires clink 5.x (CI uses 5.6.0 on .NET 10) and Python 3.11 or later; depends on `links-notation`.

### Added

- `types.lino`, `load_types`, `parse_types`, `require_types` and `LinkDBService.ensure_types`, `create_instance`, `get_instances`, `create_named_link`, `create_links`.
- `links_client.references` helpers (`format_reference`, `parse_links`, `parse_changes`, `format_link`, ...).
- `RecursiveLinks.create_sequence` / `read_sequence`: lists longer than two become explicit sequences `(S: sequence S)`, `(S.1: S e1)`, ...
- An in-memory clink emulator for unit tests; integration tests run the same scenarios against a real clink, and `LINKS_CLIENT_REQUIRE_CLINK=1` fails instead of skipping when clink is missing.

### Fixed

- Menu reads and deletes, and nested reads in RecursiveLinks, terminate on self-loops and cycles: traversals use work lists with visited sets, and repeated menu items are marked `_ref: True`. `read_as_nested` expands each link once, so shared structure such as `(n2: n1 n1)` repeated 40 levels deep is read in linear time.
- `MenuStorageService.delete_menu_item` and `LinkDBService.delete_menu_item` delete only menu items and return False for other names; deleting a type marker would have cascaded to all of its instances.
- `AuthStorageService.delete_user`, `delete_token` and `delete_password` delete only users, tokens and passwords and return False for other names, such as the type markers.
- The name `*` is always quoted: clink reads an unquoted `*` as "any link", so updating or deleting the link named `*` would have changed every link.
- `update_link` and `delete_link` make the next `ensure_types` check the type markers again when they change a marker or delete more than one link (clink lists deleted links by address, so a marker removed by a cascade cannot be recognised by name), instead of reusing a stale result.
- Menu items whose stored data is empty, such as a group that only has children, are no longer dropped from `get_menu_structure` and `get_all_menu_items`.
- Content names hash the JSON text that JavaScript's `JSON.stringify` writes (new `links_client.js_json.stringify`) instead of `json.dumps(sort_keys=True)`, so every item, including items with integer-like keys or numbers such as `1.0`, gets the same `menu-item-<hash>` name as in the JavaScript client.

### Removed

- Numeric ids derived from hashes or counters, and the `USER_TYPE_ID = 2000` constant (the markers are now named in `types.lino`; `USER_TYPE`, `TOKEN_TYPE` and `PASSWORD_TYPE` hold their names).
