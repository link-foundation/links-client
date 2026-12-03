# Links Client - JavaScript/Node.js Implementation

Node.js client library for [link-cli](https://github.com/link-foundation/link-cli)
(`clink`), a database based on Links Theory.

Data is stored as described in [DATA_MODEL.md](../DATA_MODEL.md): references
are names first, type markers are links loaded from
[`src/types.lino`](src/types.lino), and the same database can be used from the
Python and Rust clients.

## Installation

### Prerequisites

- Node.js 18 or newer
- clink 5.x (CI uses 5.6.0, which runs on .NET 10):

```bash
dotnet tool install --global clink
```

`LinkDBService` runs `clink` from `PATH` and also looks in `~/.dotnet/tools`.
Pass `clinkPath` to use another binary.

### Package Installation

```bash
npm install @link-foundation/links-client
```

The package includes TypeScript declarations for all public exports, so no separate
`@types` package is required.

Or use GitHub directly:

```bash
npm install git+https://github.com/link-foundation/links-client.git
```

## Usage

### Basic Usage

```javascript
import { LinkDBService } from '@link-foundation/links-client';

const db = new LinkDBService('/path/to/database.links');

// Load the type markers from types.lino (idempotent)
await db.ensureTypes();

// Named instances: (home: menu-item home), (about: menu-item about)
await db.createInstance('menu-item', 'home');
await db.createInstance('menu-item', 'about');

// An anonymous link gets an address from clink
const link = await db.createLink('about', 'home');
console.log(link); // { id: 9, source: 'about', target: 'home' }

// Named link: (about-home: about home)
// await db.createNamedLink('about-home', 'about', 'home');

const all = await db.readAllLinks();
const children = await db.findLinks({ target: 'home' });
await db.updateLink(link.id, 'home', 'about'); // { id: 9, source: 'home', target: 'about' }

// Delete by name or address; links that refer to `home` are deleted too
await db.deleteLink('home'); // true
```

A reference is a name (string) or an address (positive integer). The name
`'1'` and the address `1` are different references. Names that start with `$`
are rejected, and `0` is the NULL address, so it cannot be used as a link end.

Options: `new LinkDBService(dbPath, { typesPath, clinkPath, autoCreateMissingReferences })`.
Use `typesPath` to load another markers file.

### Menu Storage

```javascript
import { MenuStorageService } from '@link-foundation/links-client';

const menuStorage = new MenuStorageService({
  dbPath: '/path/to/menu.links',
  dataDir: '/path/to/menu-items' // item fields are stored here as JSON
});

const menu = [
  {
    label: 'Dashboard',
    icon: 'pi pi-home',
    to: '/dashboard',
    items: [
      { label: 'Analytics', to: '/dashboard/analytics' }
    ]
  }
];

// Returns the names of the top-level items, e.g. ['menu-item-23bdcf1b29ae']
const [dashboard] = await menuStorage.storeMenuStructure(menu);

// Add an item below an existing one; omit the parent for a root item
await menuStorage.storeMenuItem({ label: 'Help', to: '/help' }, dashboard);

const retrievedMenu = await menuStorage.getMenuStructure();
```

Each item is stored as `(menu-item-<hash>: menu-item menu-item-<hash>)` and
placed below its parent with `(child parent)`. An item may have several
parents, and menus may contain cycles: `getMenuStructure` lists a repeated
item with `_ref: true` and does not expand it again.

### Authentication Storage

```javascript
import { AuthStorageService } from '@link-foundation/links-client';

// The database is {dataDir}/auth.links
const authStorage = new AuthStorageService({ dataDir: '/path/to/auth-data' });

// Create user: (user_<n>: user user_<n>)
const user = await authStorage.createUser({
  username: 'alice',
  email: 'alice@example.com'
});

// Set password: (pwd_<n>: password pwd_<n>) and (pwd_<n> user_<n>)
await authStorage.setPassword(user.userId, {
  hash: 'hashed_password',
  salt: 'random_salt'
});

// Create token: (token_<n>: token token_<n>) and (token_<n> user_<n>)
const token = await authStorage.createToken(user.userId, { apiKey: 'api_key_12345' });
const found = await authStorage.findTokenByApiKey('api_key_12345');
```

### ILinks and RecursiveLinks

`ILinks` is a flat API (`count`, `each`, `create`, `update`, `delete`) with
the `Any` variable (`'$any'`) and the `Null` address (`0`). `RecursiveLinks`
converts nested arrays and objects to links and sequences. See
[UNIVERSAL_API.md](../UNIVERSAL_API.md).

## API

- [docs/SERVICES_README.md](docs/SERVICES_README.md): `LinkDBService`,
  `MenuStorageService` and `AuthStorageService`
- [docs/LINKDB_INTEGRATION.md](docs/LINKDB_INTEGRATION.md): menu storage and
  its REST routes
- [docs/AUTH_LINKDB_INTEGRATION.md](docs/AUTH_LINKDB_INTEGRATION.md): auth
  storage and its REST routes
- [docs/IMPLEMENTATION_NOTES.md](docs/IMPLEMENTATION_NOTES.md): how the
  services talk to clink
- [UNIVERSAL_API.md](../UNIVERSAL_API.md): `ILinks` and `RecursiveLinks`
- [DATA_MODEL.md](../DATA_MODEL.md): link shapes and clink behaviour

## Examples

Each example uses a temporary database and needs clink 5.x:

- `examples/basic-linkdb-example.js`: type markers, instances and links
- `examples/menu-storage-example.js`: menus with several parents and cycles
- `examples/auth-storage-example.js`: users, passwords and tokens
- `examples/ilinks-api-example.js`: the `ILinks` API
- `examples/recursive-links-example.js`: nested data, sequences and links notation

```bash
node examples/basic-linkdb-example.js
```

## Testing

```bash
npm test
```

This runs the type checks and the Node.js test runner. Tests that need clink
are skipped with a warning when clink 5.x is not installed. Set
`LINKS_CLIENT_REQUIRE_CLINK=1` (as CI does) to make a missing or older clink
fail the run.

## License

The Unlicense

## Links

- Repository: https://github.com/link-foundation/links-client
- link-cli: https://github.com/link-foundation/link-cli
