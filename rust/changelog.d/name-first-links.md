### Changed

- References are names or clink-assigned addresses (`Reference::Name`, `Reference::Address`) instead of `u64`; clink output is parsed with links-notation instead of a `(\d+): (\d+) (\d+)` regex, and the name `"1"` is kept apart from the address `1` (issue #28).
- Type markers (`type`, `menu-item`, `user`, `token`, `password`, `sequence`) are loaded from `src/types.lino` (or `LinkDBService::with_types_file`) instead of numeric constants; entities are stored as `(name: type name)`.
- `MenuStorageService` stores menus as graphs: items are `(menu-item-<hash>: menu-item menu-item-<hash>)` with their fields in JSON files, placed with `(child parent)`, with the same names as the JavaScript and Python clients; `parent_id = None` means the root.
- `AuthStorageService` stores users, tokens and passwords as named links with `(token user)` and `(password user)` ownership links, and their data in JSON files, like the other clients.
- `RecursiveLinks` reads and writes `Nested` values (references, lists and named entries) instead of the `LinkNode { link, children }` tree; `Nested::List` holds a shared `Arc<[Nested]>`.
- `LinkConstants::any()` is the variable `$any` and `LinkConstants::null()` is the address 0, which clink treats as no link. `ILinks::update` refuses renames, and `ILinks::new` no longer returns a `Result`.
- `RecursiveLinks::to_links_notation` returns a `Result` and refuses empty names and names starting with `$`, which clink would read as variables.
- `MenuStorageService::new` and `AuthStorageService::new` return a `Result`, because the types file must define their markers; `AuthStorageService::new` takes the data directory, which holds `auth.links` and the data files.
- Requires clink 5.x (CI uses 5.6.0 on .NET 10) and Rust 1.87 or later; depends on `links-notation`, `serde_json` and `sha2` instead of `regex-lite`.

### Added

- `types.lino`, `links_client::types` and `LinkDBService::ensure_types`, `create_instance`, `get_instances`, `create_named_link`, `create_links`, `find_links`.
- `links_client::references` (`Reference`, `Link`, `parse_links`, `parse_changes`, `format_link`, ...) and `links_client::js_json`, which writes the JSON text of JavaScript's `JSON.stringify`, so content names match the other clients.
- `RecursiveLinks::create_sequence` / `read_sequence`: lists longer than two become explicit sequences `(S: sequence S)`, `(S.1: S e1)`, ...; `create_from_nested_array`, `create_from_nested_object`, `read_as_nested`, `to_links_notation` and `parse_links_notation`.
- `MenuEntry::to_json` and `MenuEntry::to_flat_json` write the menu JSON of the JavaScript client (`_linkId`, `_itemId`, `_ref`, `items`, and `_parentId` in the flat list); children in the database replace any stored `items` field.
- An in-memory clink emulator (`MemoryClink`, `LinkDBService::in_memory`); the integration tests run every scenario on it and on a real clink, and `LINKS_CLIENT_REQUIRE_CLINK=1` fails instead of skipping when clink is missing.
- Examples that run on temporary databases: `basic_linkdb`, `ilinks_api`, `recursive_links`, `menu_storage` and `auth_storage`.

### Fixed

- Menu reads and deletes, and the walks in `RecursiveLinks`, terminate on self-loops and cycles: traversals use work lists with visited sets instead of recursion, and repeated menu items are marked `is_ref` (`_ref: true`). `read_as_nested` expands each link once, so shared structure such as `(n2: n1 n1)` repeated 40 levels deep is read in linear time.
- `delete_menu_item` deletes only menu items, and `delete_user`, `delete_token` and `delete_password` only users, tokens and passwords; they return false for other names, such as the type markers, whose deletion would have cascaded to all of their instances.
- The name `*` is always quoted: clink reads an unquoted `*` as "any link", so updating or deleting the link named `*` would have changed every link.
- `update_link` and `delete_link` make the next `ensure_types` check the type markers again when they change a marker or delete more than one link (clink lists deleted links by address, so a marker removed by a cascade cannot be recognised by name), instead of reusing a stale result.
- `AuthStorageService` returns the original write error when removing the links of a half-created entity fails too; the cleanup failure is logged.

### Removed

- `LinkNode`, `RecursiveLinks::build_tree`, `set_max_depth`, `count_nodes` and `flatten_tree`; `MenuItem`, `User`, `store_user`, `clear_all_menu_items` and `clear_all_users` (use `clear_all_menus` and `clear_all_auth_data`); `LinkConstants::Any` and `any_value()`; numeric ids derived from hashes or counters.
