# Link-CLI Database Integration

## Overview

This document describes how menus and other hierarchical data are stored in
[link-cli (clink)](https://github.com/link-foundation/link-cli) with
`MenuStorageService`, and the Express routes that expose it. The link shapes
are defined in [DATA_MODEL.md](../../DATA_MODEL.md).

## What is link-cli?

link-cli (`clink`) is a command-line tool that manipulates a links database
with a single substitution operation. It is based on associative theory and
uses [Links Notation](https://github.com/link-foundation/links-notation)
(LiNo) for queries and output.

### Key Concept: Links

A link is a doublet `(id: source target)`. Each part is a reference:

- a **name**, such as `home` or `menu-item-23bdcf1b29ae`, or
- an **address**, a positive integer that clink assigns to an anonymous link.

Links can represent types, instances, parent-child relations, sequences and
any other association.

## Installation

The clients need clink 5.x (CI uses 5.6.0, which runs on .NET 10):

```bash
dotnet tool install --global clink
clink --version
```

## Architecture

### Storage Model

1. **The clink database** stores the menu items as named links and the
   parent-child relations between them.
2. **JSON files** in `dataDir` store the item fields (`label`, `icon`, `to`,
   ...), one file per item: `<dataDir>/<item name>.json`.

Links describe the structure; JSON files hold objects with many fields.

### Link Schema for Menus

```
(menu-item: type menu-item)                                  type marker from types.lino
(menu-item-<hash>: menu-item menu-item-<hash>)               a menu item
(child parent)                                               child is placed below parent
```

- `<hash>` is the first 12 hex digits of the SHA-256 of the item's JSON
  (without `items`), so the same item gets the same name in every client.
- A root item has no parent link.
- An item may have several parents, and menus may contain cycles.

Example (as stored by clink 5.6.0):

```
(menu-item-23bdcf1b29ae: menu-item menu-item-23bdcf1b29ae)   Dashboard, a root item
(menu-item-b8986472d4e0: menu-item menu-item-b8986472d4e0)   Analytics
(9: menu-item-b8986472d4e0 menu-item-23bdcf1b29ae)           Analytics is below Dashboard
```

## Implementation

### File Structure

```
js/src/
├── types.lino                       # Type markers (menu-item, user, ...)
├── references.js                    # Name/address formatting and parsing
├── services/
│   ├── link-db-service.js           # clink wrapper
│   └── menu-storage-service.js      # Menu storage
└── api/
    └── menu-config-routes.js        # Express routes
```

### Services

#### 1. LinkDBService

Runs clink queries and works with single links.

**Key Methods**:
- `executeQuery(query, options)`: run a LiNo query
- `ensureTypes()`: load the type markers from `types.lino`
- `createInstance(type, name)`: create `(name: type name)`
- `createLink(source, target)`: create an anonymous link
- `createNamedLink(name, source, target)`: create `(name: source target)`
- `readAllLinks()`, `readLink(id)`, `findLinks({ id, source, target })`
- `updateLink(id, newSource, newTarget)`
- `deleteLink(id)`: delete a link and every link that refers to it

**Example Usage**:

```javascript
import { LinkDBService } from '@link-foundation/links-client';

const linkDB = new LinkDBService('/path/to/menu.links');

await linkDB.ensureTypes();
await linkDB.createInstance('menu-item', 'home');
await linkDB.createInstance('menu-item', 'about');

// (9: about home)
const link = await linkDB.createLink('about', 'home');

const allLinks = await linkDB.readAllLinks();

await linkDB.deleteLink(link.id);
```

#### 2. MenuStorageService

Stores and reads menu trees.

**Key Methods**:
- `storeMenuItem(item, parentId)`: store one item; returns its name
- `storeMenuStructure(menuItems, parentId)`: store a tree; returns the names
  of the top-level items
- `getMenuStructure(parentId)`: read the tree, or the items below one parent
- `getAllMenuItems()`: flat list with one entry per placement
- `deleteMenuItem(itemId)`: delete an item and every item below it;
  returns `false` and deletes nothing when `itemId` is not a menu item
- `clearAllMenus()`: delete every link in the database (type markers
  included) and every `.json` file in `dataDir`
- `getStatistics()`: `{ totalLinks, totalFiles, rootItems }`

`parentId` is the name of an existing item. `null` or no argument means a
root item; `0` is also accepted for root.

**Example Usage**:

```javascript
import { MenuStorageService } from '@link-foundation/links-client';

const menuStorage = new MenuStorageService({
  dbPath: '/path/to/menu.links',
  dataDir: '/path/to/menu-items'
});

const menu = [
  {
    label: 'Home',
    icon: 'pi pi-home',
    to: '/home'
  },
  {
    label: 'Settings',
    icon: 'pi pi-cog',
    items: [
      { label: 'Profile', to: '/settings/profile' },
      { label: 'Security', to: '/settings/security' }
    ]
  }
];

const [home, settings] = await menuStorage.storeMenuStructure(menu);

// Place an item below Settings
await menuStorage.storeMenuItem({ label: 'Help', to: '/help' }, settings);

const retrievedMenu = await menuStorage.getMenuStructure();
```

Each returned item has its stored fields plus `_itemId` (the item name) and
`_linkId` (the item name for a root item, or the address of its
`(child parent)` link). An item that is listed again, because it has several
parents or is part of a cycle, has `_ref: true` and no `items`.

### API Routes

`menuConfigRoutes` (the default export of `src/api/menu-config-routes.js`)
creates an Express router. The paths below assume it is mounted at `/api`:

```javascript
import express from 'express';
import { menuConfigRoutes } from '@link-foundation/links-client';

const app = express();
app.use(express.json());
app.use('/api', menuConfigRoutes());
```

The router uses a `MenuStorageService` with the default paths: the database
`data/linkdb.links` and the item files in `data/menu-items/`. The `data/`
directory is resolved relative to the package source (three levels above
`src/services/`), and is created when the module is imported.

##### GET /api/menu/config

Get the menu as a JSON string (the output of `getMenuStructure()`).

**Response**:
```json
{
  "success": true,
  "response": {
    "config": "[{\"label\":\"Home\",\"icon\":\"pi pi-home\",...}]",
    "updatedAt": "2025-11-02T10:30:00.000Z",
    "source": "linkdb"
  }
}
```

If no menu is stored, or reading fails, `config` and `updatedAt` are `null`
(on failure `response.error` holds the message).

##### POST /api/menu/config

Replace the stored menu: the database and the item files are cleared
(`clearAllMenus()`), then the new tree is stored.

**Request**:
```json
{
  "config": "[{\"label\":\"Home\",\"icon\":\"pi pi-home\",...}]"
}
```

**Response**:
```json
{
  "success": true,
  "message": "Menu configuration saved successfully to link-cli database",
  "response": {
    "updatedAt": "2025-11-02T10:30:00.000Z",
    "source": "linkdb"
  }
}
```

A missing `config` or invalid JSON returns 400.

##### DELETE /api/menu/config

Clear the database and the item files (`clearAllMenus()`).

##### GET /api/menu/items

Get all menu items as a flat list: `{ items, count, source }`. Each item has
`_parentId` (the parent's name, or `null` for a root item).

##### POST /api/menu/item

Add a single menu item. `parentId` is the name of an existing item; omit it
or send `null` for a root item.

**Request**:
```json
{
  "item": {
    "label": "New Item",
    "icon": "pi pi-star",
    "to": "/new"
  },
  "parentId": "menu-item-23bdcf1b29ae"
}
```

**Response**:
```json
{
  "success": true,
  "message": "Menu item added successfully",
  "response": {
    "itemId": "menu-item-…",
    "parentId": "menu-item-23bdcf1b29ae",
    "source": "linkdb"
  }
}
```

##### DELETE /api/menu/item/:itemId

Delete a menu item and every item below it. `:itemId` is the item name.
Names that are not menu items, such as the type markers, are not deleted
and the route answers `404`.

##### GET /api/menu/statistics

Get storage statistics.

**Response**:
```json
{
  "success": true,
  "response": {
    "totalLinks": 11,
    "totalFiles": 3,
    "rootItems": 1,
    "source": "linkdb"
  }
}
```

`totalLinks` counts every link in the database, including the type markers.

## link-cli Query Language (LiNo)

A query is a substitution `(restriction) (substitution)`. The examples below
run on an empty database with clink 5.6.0; `--db` is omitted, so clink uses
`db.links` in the current directory.

#### Create

Replace nothing with something:

```bash
clink '() ((type: type type) (menu-item: type menu-item))' --auto-create-missing-references --changes
clink '() ((home: menu-item home) (about: menu-item about))' --auto-create-missing-references --changes
# () ((home: menu-item home))
# () ((about: menu-item about))

clink '() ((about home))' --changes
# () ((5: about home))
```

#### Read

Match and keep (no net change):

```bash
clink '((($i: $s $t)) (($i: $s $t)))' --after
# (type: type type)
# (menu-item: type menu-item)
# (home: menu-item home)
# (about: menu-item about)
# (5: about home)

clink '((($i: $s home)) (($i: $s home)))' --changes
# ((home: menu-item home)) ((home: menu-item home))
# ((5: about home)) ((5: about home))
```

#### Update

Substitute one pattern for another:

```bash
clink '(((5: about home)) ((5: home about)))' --changes
# ((5: about home)) ((5: home about))
```

#### Delete

Replace something with nothing:

```bash
clink '(((5: $s $t)) ())' --changes
# ((5: home about)) ()
```

Deletes cascade: deleting `home` also deletes every link that refers to it.

### Pattern Matching

- `$i`, `$s`, `$t` (or any other `$` name) are variables that match any
  reference. This is why link names must not start with `$`.
- A name made only of digits must be quoted (`'1'`); an unquoted number is an
  address. `0` is NULL ("no link"), not a wildcard.
- A name that does not exist, used as the index of a restriction, matches
  every link. The services check that a link exists before they update or
  delete it.

See [DATA_MODEL.md](../../DATA_MODEL.md#clink-behaviour-the-clients-depend-on)
for the other clink behaviour the services rely on.

### CLI Options

| Option | Description |
|--------|-------------|
| `--db <path>` | Database file path (default: `db.links`); for `db.links` the names are kept in `db.names.links` |
| `--changes` / `-c` | Print the changes applied by the query |
| `--after` / `-a` | Print the database after the query |
| `--before` / `-b` | Print the database before the query |
| `--trace` / `-t` | Verbose output |
| `--auto-create-missing-references` | Create missing references as points `(r: r r)` |

## Testing

```bash
cd js
npm test
node examples/menu-storage-example.js
```

Tests that need clink are skipped with a warning when clink 5.x is not
installed; `LINKS_CLIENT_REQUIRE_CLINK=1` makes them fail instead. The example
stores a menu with an item that has two parents and a cycle, reads it back and
deletes part of it, in a temporary directory.

## Migration Guide

### From JSON file storage

To move a menu that is kept as a JSON array into clink, send it to
`POST /api/menu/config`:

```javascript
const config = JSON.stringify(menuItems); // the existing menu array

await fetch('/api/menu/config', {
  method: 'POST',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify({ config })
});
```

### From links-client 1.x

Databases written by links-client 1.x use numeric item ids, numeric type ids
and `0` as the root parent. The current services do not interpret them. Read the
old menu with the old version, then store it again with
`POST /api/menu/config` or `storeMenuStructure()`.

## Performance Considerations

### Trade-offs

1. **External dependency**: requires clink and the .NET runtime.
2. **Process overhead**: each operation starts one or more `clink` processes.
3. **Two stores**: links and JSON files have to be kept together.

### Optimization Tips

1. **Batch operations**: `storeMenuStructure()` writes a whole tree with one
   clink query; prefer it to many `storeMenuItem()` calls.
2. **Cache retrieved menus** to reduce clink calls.

## Troubleshooting

### clink not found

**Error**: `LinkDB not available: clink command not found. Please install link-cli.`

**Solution**:
```bash
dotnet tool install --global clink
```

The service also looks in `~/.dotnet/tools`. Pass `clinkPath` to
`LinkDBService` to use a binary elsewhere.

### clink too old

clink 2.x corrupts names that contain digits. Check `clink --version` and
update with `dotnet tool update --global clink`.

### Database file locked

clink serializes access to a database with a lock on `<db>.lock` and fails if
the lock is not released within 30 seconds by default. Make sure no other
process keeps the database busy.

### Invalid query syntax

**Error**: `LinkDB query failed: ...`

Check the LiNo syntax: balanced parentheses, `$` only in variables, quoted
digit-only names, and quote escaping in shell commands.

### Menu structure not loading

1. Check the links: `clink '((($i: $s $t)) (($i: $s $t)))' --db /path/to/menu.links --after`
2. Check the item files: `ls -la /path/to/menu-items/`
3. Check the logs for errors.
4. Check that every `menu-item-…` link has a matching `<name>.json` file.

## References

- link-cli: https://github.com/link-foundation/link-cli
- Links Notation: https://github.com/link-foundation/links-notation
- [DATA_MODEL.md](../../DATA_MODEL.md)
- [SERVICES_README.md](SERVICES_README.md)
