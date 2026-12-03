# LinkDB Implementation Notes

How the JavaScript services talk to [link-cli](https://github.com/link-foundation/link-cli)
(`clink`). The link shapes and the clink behaviour the services rely on are
described in [DATA_MODEL.md](../../DATA_MODEL.md).

## Key Points

### 1. Real clink

The services run the `clink` command-line tool; there is no built-in
database:

- **Tool**: `clink` (`dotnet tool install --global clink`)
- **Version**: 5.x (CI uses 5.6.0, which runs on .NET 10)
- **Execution**: `child_process.execFile()` with an argument array, so queries
  are not passed through a shell
- **Database files**: for `db.links`, clink also keeps the names in
  `db.names.links` and a lock in `db.links.lock`

### 2. Link Notation

Links are written in [links notation](https://github.com/link-foundation/links-notation)
and use **spaces**, not commas:

```
(id: source target)
```

Each part is a reference: a **name** (`home`, `menu-item`, `user_42`) or an
**address**, a positive integer that clink assigns to an anonymous link.

**Type marker** (loaded from [`src/types.lino`](../src/types.lino)):
```
(user: type user)
```

**Instance** of a marker:
```
(user_42: user user_42)
```

**Relation** (the token belongs to the user); clink assigns the address:
```
(11: token_7 user_42)
```

No number carries a type meaning. The markers are looked up by name.

### 3. Architecture

**Two-layer storage**:

1. **Link database** (for example `auth.links`):
   - which entities exist (instances of `user`, `token`, `password`, `menu-item`)
   - relations between them (token to user, password to user, child item to
     parent item)

2. **JSON files** (for example `{dataDir}/users/<id>.json`):
   - user profiles (username, email, profile data)
   - token details (apiKey, permissions, expiration)
   - password hashes (hash, salt, algorithm, iterations)
   - menu item fields (label, icon, route)

Links hold the relations; JSON files hold objects with many fields.

### 4. Implementation Files

**Core**:
- `src/references.js`: formatting and parsing of references and links
- `src/types.js` and `src/types.lino`: type markers
- `src/services/link-db-service.js`: clink wrapper
- `src/services/menu-storage-service.js`: menu storage
- `src/services/auth-storage-service.js`: users, tokens and passwords

**API**:
- `src/api/menu-config-routes.js` and `src/api/auth-data-routes.js`: Express routes
- `src/api/ilinks.js` and `src/api/recursive-links.js`: see
  [UNIVERSAL_API.md](../../UNIVERSAL_API.md)

**Tests**:
- `tests/*.test.js`: Node.js test runner
- `tests/support/clink.js`: skips the tests that need clink when it is not installed
- `tests/support/fake-clink.js`: an in-memory stand-in for clink 5.x
  (`MemoryLinkDB`) for tests that must run without clink

**Documentation**:
- [AUTH_LINKDB_INTEGRATION.md](AUTH_LINKDB_INTEGRATION.md): auth storage guide
- [LINKDB_INTEGRATION.md](LINKDB_INTEGRATION.md): menu storage guide
- [SERVICES_README.md](SERVICES_README.md): service overview

### 5. How LinkDBService Works

```javascript
import { LinkDBService } from '@link-foundation/links-client';

const linkDB = new LinkDBService('/path/to/database.links');

await linkDB.ensureTypes();
await linkDB.createInstance('menu-item', 'home');   // (home: menu-item home)
await linkDB.createInstance('menu-item', 'about');  // (about: menu-item about)

const link = await linkDB.createLink('about', 'home');
// { id: 9, source: 'about', target: 'home' }

const allLinks = await linkDB.readAllLinks();
// [{ id: 'type', source: 'type', target: 'type' }, ..., { id: 9, source: 'about', target: 'home' }]

await linkDB.updateLink(9, 'home', 'about');
// { id: 9, source: 'home', target: 'about' }

await linkDB.deleteLink(9); // true
```

**Behind the scenes**, each method runs `clink` with the query as the first
argument, followed by `--db <path>` and the output flags:

| Method | Query | Flags |
| --- | --- | --- |
| `ensureTypes()` | `() ((type: type type) (menu-item: type menu-item) ...)` | `--changes --auto-create-missing-references` |
| `createLink('about', 'home')` | `() ((about home))` | `--changes --auto-create-missing-references` |
| `createNamedLink('about-home', 'about', 'home')` | `() ((about-home: about home))` | `--changes --auto-create-missing-references` |
| `readAllLinks()` | `((($i: $s $t)) (($i: $s $t)))` | `--after` |
| `readLink('home')` | `(((home: $s $t)) ((home: $s $t)))` | `--changes` |
| `updateLink(9, 'home', 'about')` | `(((9: $s $t)) ((9: home about)))` | `--changes --auto-create-missing-references` |
| `deleteLink(9)` | `(((9: $s $t)) ())` | `--changes` |
| `clearDatabase()` | `((($i: $s $t)) ())` | `--changes` |

`--auto-create-missing-references` is passed for creates and updates unless the
service was created with `autoCreateMissingReferences: false`.

Some methods read before they write:

- `createNamedLink`, `createLinks` and `ensureTypes` read all links first and
  refuse a name that is in use with another pair, or a pair that already
  belongs to another link. clink would otherwise rename or redefine the
  existing link.
- `updateLink` and `deleteLink` call `readLink` first and return `null` or
  `false` if the link does not exist. A name that does not exist matches every
  link in a restriction, so an update or delete by a missing name would change
  every link.
- A numeric reference must be an existing address. An address that belongs to
  a named link is replaced by the name, because clink prints such links by name.

### 6. References and Parsing

`src/references.js` converts between references and query text:

- `formatReference` quotes names when links notation needs it. Names made only
  of digits are always quoted, so the name `'1'` is never read as the address
  `1`. Names that start with `$` are rejected, because clink reads them as
  variables.
- The service rejects `0` as a link end: it is the NULL address ("no link") in
  clink and cannot be stored.
- `parseLinks` and `parseChanges` read clink's output with the links-notation
  parser. Unquoted digits become addresses (numbers); everything else becomes
  a name (string).

```javascript
import { parseLinks, parseChanges } from '@link-foundation/links-client';

parseLinks("(9: about home)\n('1': menu-item '1')");
// [{ id: 9, source: 'about', target: 'home' }, { id: '1', source: 'menu-item', target: '1' }]

parseChanges('((9: about home)) ((9: home about))');
// [{ before: { id: 9, source: 'about', target: 'home' }, after: { id: 9, source: 'home', target: 'about' } }]
```

### 7. Type Markers

`src/types.lino` defines the markers `type`, `menu-item`, `user`, `token`,
`password` and `sequence`, each written as `name: source target`. The service
loads the file when it is created (or the file given with `typesPath`), and
`ensureTypes()` writes the markers to the database with one query. Services
check at construction that the markers they need are defined, for example
`AuthStorageService` needs `user`, `token` and `password`.

### 8. PATH Configuration

clink is installed in `~/.dotnet/tools`, which may not be in `PATH`.
LinkDBService puts that directory first in `PATH` for the `clink` process:

```javascript
const env = {
  ...process.env,
  PATH: [path.join(process.env.HOME || '', '.dotnet', 'tools'), process.env.PATH].join(path.delimiter)
};

execFile(this.clinkPath, args, { env, maxBuffer: MAX_OUTPUT_BYTES }, callback);
```

Pass `clinkPath` to use a binary elsewhere.

### 9. Cycles

A menu item may have several parents, and menus may contain cycles. The menu
service walks the links with a worklist and a visited set, so reads, writes
and deletes always finish. Deleting a link in clink also deletes every link
that refers to it, transitively.

### 10. Auth API Endpoints

Base path: `/api/auth-data` (see [AUTH_LINKDB_INTEGRATION.md](AUTH_LINKDB_INTEGRATION.md))

**Users**:
- `POST /users`: create user
- `GET /users`: list all users
- `GET /users/:userId`: get user by ID
- `PUT /users/:userId`: update user
- `DELETE /users/:userId`: delete user (also deletes its tokens and passwords)

**Tokens**:
- `POST /users/:userId/tokens`: create a token for a user
- `GET /users/:userId/tokens`: list the user's tokens
- `DELETE /tokens/:tokenId`: delete a token
- `POST /tokens/verify`: verify a token by API key

**Passwords**:
- `POST /users/:userId/password`: set or replace the password
- `POST /users/:userId/password/verify`: verify a password

**Authentication**:
- `POST /login`: log in with username or email and password (returns a session token)

**Maintenance**:
- `GET /statistics`: database statistics
- `DELETE /clear-all`: delete everything (needs `{ "confirm": "YES_DELETE_ALL" }`)

### 11. Security Features

**Password hashing** (in the routes):
- Algorithm: PBKDF2-SHA512
- Iterations: 100,000
- Salt: 16 random bytes (hex)

**Token generation** (in the routes):
- API keys: 32 random bytes (hex)
- Expiration: set per token
- Permissions: array of permission strings

**Cascade deletion**: deleting a user deletes:
- all of the user's tokens and passwords (links and files)
- the user link and the user file

### 12. Testing

```bash
cd js
npm test
```

Tests that need clink are skipped with a warning when clink 5.x is not
installed; `LINKS_CLIENT_REQUIRE_CLINK=1` makes a missing or older clink fail
the run. The examples in `examples/` run against temporary databases:

```bash
node examples/auth-storage-example.js
```

### 13. Verification

To see what is stored, read the database with clink:

```bash
clink '((($i: $s $t)) (($i: $s $t)))' --db /path/to/auth-data/auth.links --after
```

The output starts with the type markers, followed by the stored entities and
relations:

```
(type: type type)
...
(user_163562848032862: user user_163562848032862)
(pwd_253036134493566: password pwd_253036134493566)
(9: pwd_253036134493566 user_163562848032862)
```

## Common Issues

### "clink command not found"

**Error**: `LinkDB not available: clink command not found. Please install link-cli.`

**Solution**: install clink globally:
```bash
dotnet tool install --global clink
```

### Names come back changed

clink 2.x corrupts names that contain digits (it prints `token_1` back as
`token_type`). Check `clink --version` and update with
`dotnet tool update --global clink`.

### "Database is empty after operations"

**Check**:
1. Is clink installed? `clink --version`
2. Does the service use the database you read? Check `dbPath` (or
   `{dataDir}/auth.links` for `AuthStorageService`).
3. Are there errors in the logs? Check the logger output.

## References

- link-cli: https://github.com/link-foundation/link-cli
- Links Notation: https://github.com/link-foundation/links-notation
- [DATA_MODEL.md](../../DATA_MODEL.md)
