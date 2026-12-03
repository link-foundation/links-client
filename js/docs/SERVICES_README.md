# LinkDB Services

Services that use [link-cli](https://github.com/link-foundation/link-cli)
(`clink`) as a database.

## Overview

The services in `src/services/` store:

- links between named references (`LinkDBService`)
- menu configurations (`MenuStorageService`)
- authentication data: users, tokens and passwords (`AuthStorageService`)

The link shapes are described in [DATA_MODEL.md](../../DATA_MODEL.md).
References are names first; addresses (positive integers) are used only for
anonymous links. Type markers such as `menu-item` and `user` are links loaded
from [`src/types.lino`](../src/types.lino); no number has a type meaning.

## Services

### link-db-service.js

Wrapper around the `clink` command. Both `MenuStorageService` and
`AuthStorageService` use it.

```javascript
import { LinkDBService } from '@link-foundation/links-client';

const db = new LinkDBService('/path/to/database.links');

// Load the type markers (type, menu-item, user, token, password, sequence)
await db.ensureTypes();

// Named instances: (home: menu-item home), (about: menu-item about)
await db.createInstance('menu-item', 'home');
await db.createInstance('menu-item', 'about');

// Anonymous link; clink assigns the address
const link = await db.createLink('about', 'home');
console.log(link); // { id: 9, source: 'about', target: 'home' }

// Named link: (about-home: about home)
// await db.createNamedLink('about-home', 'about', 'home');

const links = await db.readAllLinks();
const home = await db.readLink('home');            // { id: 'home', source: 'menu-item', target: 'home' }
const toHome = await db.findLinks({ target: 'home' });
const items = await db.getInstances('menu-item');  // the links (home: menu-item home) and (about: menu-item about)

await db.updateLink(link.id, 'home', 'about');     // keeps the id; returns null if the link is gone

// Deletes cascade: links that refer to `home` are deleted too
await db.deleteLink('home');                       // true
```

Notes:

- `createLink` returns the existing link if the pair is already stored,
  because doublets are unique.
- `createNamedLink` refuses a name that is in use with another pair, and a
  pair that already belongs to another link.
- If an update moves a link onto a pair that another link already has, clink
  merges the two, and `updateLink` returns the surviving link.
- `clearDatabase()` deletes every link, including the type markers.
  `removeDatabase()` removes the database file and its `.names.links` and
  `.lock` side files.
- Options: `new LinkDBService(dbPath, { typesPath, clinkPath, autoCreateMissingReferences })`.

### menu-storage-service.js

Stores menu trees.

- Each item is a named instance `(menu-item-<hash>: menu-item menu-item-<hash>)`.
- `(child parent)` places an item below a parent. A root item has no parent
  link.
- The item fields are stored in JSON files in `dataDir`.
- An item may have several parents, and menus may contain cycles.

```javascript
import { MenuStorageService } from '@link-foundation/links-client';

const menuStorage = new MenuStorageService({
  dbPath: '/path/to/menu.links',
  dataDir: '/path/to/menu-items'
});

const menu = [
  {
    label: 'Dashboard',
    icon: 'pi pi-home',
    to: '/dashboard',
    items: [
      { label: 'Analytics', to: '/dashboard/analytics' },
      { label: 'Reports', to: '/dashboard/reports' }
    ]
  }
];

// Store the tree; returns the names of the top-level items
const [dashboard] = await menuStorage.storeMenuStructure(menu);

// Store one item below a parent (the parent must exist); returns its name
const help = await menuStorage.storeMenuItem({ label: 'Help', to: '/help' }, dashboard);

// The whole menu, or the items below one parent
const retrievedMenu = await menuStorage.getMenuStructure();
const below = await menuStorage.getMenuStructure(dashboard);

// One entry per placement, with _parentId (null for root items)
const allItems = await menuStorage.getAllMenuItems();

// Delete an item and every item below it (false for names that are not menu items)
await menuStorage.deleteMenuItem(dashboard);

// Delete every link in the database (type markers included) and the item files
await menuStorage.clearAllMenus();

const stats = await menuStorage.getStatistics();
// { totalLinks, totalFiles, rootItems }
```

The parent argument is an item name. `null` or no argument means a root item;
`0` is also accepted for root.

`getMenuStructure` returns the stored item fields plus `_itemId` (the item
name) and `_linkId` (the item name for a root item, or the address of the
`(child parent)` link). An item that appears again under another parent, or
in a cycle, is returned with `_ref: true` and without its children.

### auth-storage-service.js

Stores users, tokens and passwords. The database is `{dataDir}/auth.links`;
the entity fields are stored in JSON files in `{dataDir}/users`,
`{dataDir}/tokens` and `{dataDir}/passwords`.

| Entity | Links |
| --- | --- |
| User | `(user_<n>: user user_<n>)` |
| Token | `(token_<n>: token token_<n>)` and `(token_<n> user_<n>)` |
| Password | `(pwd_<n>: password pwd_<n>)` and `(pwd_<n> user_<n>)` |

```javascript
import { AuthStorageService } from '@link-foundation/links-client';

const authStorage = new AuthStorageService({ dataDir: '/path/to/auth-data' });

const user = await authStorage.createUser({
  username: 'alice',
  email: 'alice@example.com',
  profile: { firstName: 'Alice', lastName: 'Smith' }
});
// { username, email, profile, userId: 'user_…', createdAt }

// Replaces any existing password of the user
await authStorage.setPassword(user.userId, {
  hash: 'hashed_password',
  salt: 'random_salt',
  algorithm: 'pbkdf2-sha512',
  iterations: 100000
});

const token = await authStorage.createToken(user.userId, {
  apiKey: 'api_key_12345',
  permissions: ['read', 'write'],
  description: 'Admin token'
});

const foundUser = await authStorage.findUserByUsername('alice');
const owner = await authStorage.findTokenByApiKey('api_key_12345');

// Deletes the user with its tokens and passwords
await authStorage.deleteUser(user.userId);
```

## link-cli Queries

`executeQuery(query, { before, changes, after, trace, autoCreateMissingReferences })`
runs `clink` with the matching flags and returns its output. The output can be
parsed with `parseLinks` (for `after`) or `parseChanges` (for `changes`). The
service methods above build these queries; use `executeQuery` directly only for
queries they do not cover.

Outputs below are from clink 5.6.0, after creating `home` and `about` as above.

**Create a named link** (missing references are created as points):

```javascript
await db.executeQuery('() ((home: menu-item home))', { changes: true, autoCreateMissingReferences: true });
// () ((home: menu-item home))
```

**Create an anonymous link**:

```javascript
await db.executeQuery('() ((about home))', { changes: true });
// () ((5: about home))
```

**Read all links**:

```javascript
await db.executeQuery('((($i: $s $t)) (($i: $s $t)))', { after: true });
```

**Read links by target** (`$s`, `$t` and `$i` are variables):

```javascript
await db.executeQuery('((($i: $s home)) (($i: $s home)))', { changes: true });
// ((home: menu-item home)) ((home: menu-item home))
// ((5: about home)) ((5: about home))
```

**Update a link**:

```javascript
await db.executeQuery('(((5: about home)) ((5: home about)))', { changes: true });
// ((5: about home)) ((5: home about))
```

**Delete a link**:

```javascript
await db.executeQuery('(((5: $s $t)) ())', { changes: true });
// ((5: home about)) ()
```

Names made only of digits must be quoted (`'1'`), otherwise clink reads them
as addresses; `formatReference` and `formatLink` do this. A name that does not
exist, used as the index of a restriction, matches every link, so check that a
name exists before you update or delete by it. See
[DATA_MODEL.md](../../DATA_MODEL.md#clink-behaviour-the-clients-depend-on).

## Error Handling

The services throw on failure:

```javascript
try {
  await menuStorage.storeMenuItem(item, parentId);
} catch (error) {
  console.error('Failed to store menu item:', error.message);
}
```

Common errors:

- `LinkDB not available: clink command not found. Please install link-cli.`
- `LinkDB query failed: …`: clink exited with an error
- `Parent menu item … does not exist`
- `User … not found`: a token or password for a missing user
- `Link names must not start with "$" …` and `… 0 is NULL ("no link") in clink
  and cannot be stored …`: invalid references
- `… missing type marker(s) …`: the `typesPath` file lacks a marker a service needs

## Performance

- Each method call starts one or more `clink` processes, so prefer calls
  that write many links at once: `storeMenuStructure()` writes a whole tree
  with one query, and `createLinks()` writes several links with one query.
- Cache menu structures that you read often.

## Testing

```bash
npm test
```

Tests that need clink are skipped with a warning when clink 5.x is not
installed; `LINKS_CLIENT_REQUIRE_CLINK=1` makes them fail instead. The scripts
in `examples/` run against temporary databases.

## Dependencies

- clink 5.x (`dotnet tool install --global clink`; CI uses 5.6.0 on .NET 10).
  `clink --version` shows the installed version.
- Node.js 18 or newer
- File system access for the JSON data files

## Integration

The services are used by the Express routers in `src/api/`:

- `menu-config-routes.js`: menu configuration routes, see
  [LINKDB_INTEGRATION.md](LINKDB_INTEGRATION.md)
- `auth-data-routes.js`: authentication data routes, see
  [AUTH_LINKDB_INTEGRATION.md](AUTH_LINKDB_INTEGRATION.md)

## References

- link-cli: https://github.com/link-foundation/link-cli
- [DATA_MODEL.md](../../DATA_MODEL.md)
- [LINKDB_INTEGRATION.md](LINKDB_INTEGRATION.md)
- [AUTH_LINKDB_INTEGRATION.md](AUTH_LINKDB_INTEGRATION.md)
- [IMPLEMENTATION_NOTES.md](IMPLEMENTATION_NOTES.md)
