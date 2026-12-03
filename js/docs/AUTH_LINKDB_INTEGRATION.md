# Authentication Data Storage with Links Theory (link-cli)

## Overview

This document describes how `AuthStorageService` stores users, tokens and
passwords in [link-cli](https://github.com/link-foundation/link-cli)
(`clink`), and the Express routes that expose it. The link shapes are defined
in [DATA_MODEL.md](../../DATA_MODEL.md).

The services need clink 5.x (CI uses 5.6.0, which runs on .NET 10):

```bash
dotnet tool install --global clink
```

## What is Links Theory?

Links Theory represents data as associations (links). A link is a doublet:

```
(id: source target)
```

Each part is a reference: a **name** such as `user` or `user_163562848032862`,
or an **address**, a positive integer that clink assigns to an anonymous link.

Links can represent:
- types and their instances (`(user_163562848032862: user user_163562848032862)`:
  "this is a user")
- relations (`(token_117175089508243 user_163562848032862)`: "this token
  belongs to this user")
- hierarchies (`(child parent)`)

## Architecture

### Storage Model

1. **The clink database** (`{dataDir}/auth.links` by default) stores which
   entities exist and who owns which token and password.
2. **JSON files** in `{dataDir}/users`, `{dataDir}/tokens` and
   `{dataDir}/passwords` store the entity fields, one file per entity:
   `<id>.json`.

Links describe the entities and their relations; JSON files hold objects with
many fields.

### Type Markers

`user`, `token` and `password` are type markers loaded from
[`src/types.lino`](../src/types.lino) before the first write:

```
(type: type type)
(user: type user)
(token: type token)
(password: type password)
```

Pass `typesPath` to the service to load another markers file. A file that
lacks one of these markers is rejected.

### Entity IDs

IDs are generated as `<prefix>_<n>`: `n` is the first 12 hex digits of a
SHA-256 (of the entity data, the current time and random bytes) read as a
decimal number, and the prefix is `user`, `token` or `pwd`. For example
`user_163562848032862`. The IDs are names, not addresses.

### Link Schemas

#### 1. Users

```
(user_<n>: user user_<n>)
```

**File**: `{dataDir}/users/user_<n>.json`

```json
{
  "username": "alice",
  "email": "alice@example.com",
  "profile": {
    "firstName": "Alice",
    "lastName": "Smith",
    "role": "admin"
  },
  "userId": "user_163562848032862",
  "createdAt": "2025-11-06T10:30:00.000Z",
  "updatedAt": "2025-11-06T15:45:00.000Z"
}
```

#### 2. Tokens

```
(token_<n>: token token_<n>)
(token_<n> user_<n>)            the token belongs to the user
```

**File**: `{dataDir}/tokens/token_<n>.json`

```json
{
  "apiKey": "api_key_12345",
  "permissions": ["read", "write", "admin"],
  "expiresAt": "2025-12-06T10:30:00.000Z",
  "description": "Admin API token",
  "tokenId": "token_117175089508243",
  "userId": "user_163562848032862",
  "createdAt": "2025-11-06T10:30:00.000Z"
}
```

#### 3. Passwords

```
(pwd_<n>: password pwd_<n>)
(pwd_<n> user_<n>)              the password belongs to the user
```

**File**: `{dataDir}/passwords/pwd_<n>.json`

```json
{
  "hash": "a1b2c3d4e5f6...",
  "salt": "f6e5d4c3b2a1...",
  "algorithm": "pbkdf2-sha512",
  "iterations": 100000,
  "passwordId": "pwd_253036134493566",
  "userId": "user_163562848032862",
  "createdAt": "2025-11-06T10:30:00.000Z"
}
```

### Example Database

After creating a user, a password and a token, clink holds (the relations get
addresses):

```
(type: type type)
(menu-item: type menu-item)
(user: type user)
(token: type token)
(password: type password)
(sequence: type sequence)
(user_163562848032862: user user_163562848032862)
(pwd_253036134493566: password pwd_253036134493566)
(9: pwd_253036134493566 user_163562848032862)
(token_117175089508243: token token_117175089508243)
(11: token_117175089508243 user_163562848032862)
```

## Implementation

### File Structure

```
js/src/
├── types.lino                       # Type markers (user, token, password, ...)
├── services/
│   ├── link-db-service.js           # clink wrapper
│   └── auth-storage-service.js      # Authentication storage
└── api/
    └── auth-data-routes.js          # Express routes
```

### Services

#### AuthStorageService

```javascript
new AuthStorageService({ dataDir, dbPath, typesPath, linkDB })
```

All options are optional. `dbPath` defaults to `{dataDir}/auth.links`; pass
`linkDB` to share a `LinkDBService`.

**User Operations**:
- `createUser(userData)`: create a user; returns the data with `userId` and `createdAt`
- `getUser(userId)`: get a user, or `null`
- `getAllUsers()`: get all users
- `updateUser(userId, updates)`: update user fields; adds `updatedAt`
- `deleteUser(userId)`: delete the user with its tokens and passwords; returns
  `false` and deletes nothing when `userId` is not a user, such as the `user`
  type marker
- `findUserByUsername(username)`, `findUserByEmail(email)`

**Password Operations**:
- `setPassword(userId, passwordData)`: replace the user's password
- `getUserPassword(userId)`: get the user's password data, or `null`
- `getUserPasswords(userId)`: get all password entries of the user
- `deletePassword(passwordId)`: delete a password; returns `false` and deletes
  nothing when `passwordId` is not a password

**Token Operations**:
- `createToken(userId, tokenData)`: create a token for an existing user
- `getToken(tokenId)`: get a token, or `null`
- `getUserTokens(userId)`: get all tokens of the user
- `deleteToken(tokenId)`: delete a token; returns `false` and deletes nothing
  when `tokenId` is not a token
- `findTokenByApiKey(apiKey)`: find a token by its API key

**Utilities**:
- `getStatistics()`: `{ totalLinks, users: { links, files }, tokens: { links, files }, passwords: { links, files } }`
- `clearAllAuthData()`: delete every link in the database (type markers
  included) and every JSON file in the three data directories

**Example Usage**:

```javascript
import { AuthStorageService } from '@link-foundation/links-client';

const authStorage = new AuthStorageService({ dataDir: '/path/to/auth-data' });

const user = await authStorage.createUser({
  username: 'alice',
  email: 'alice@example.com',
  profile: {
    firstName: 'Alice',
    lastName: 'Smith',
    role: 'admin'
  }
});

await authStorage.setPassword(user.userId, {
  hash: 'hashed_password_here',
  salt: 'random_salt_here',
  algorithm: 'pbkdf2-sha512',
  iterations: 100000
});

const token = await authStorage.createToken(user.userId, {
  apiKey: 'api_key_12345',
  permissions: ['read', 'write'],
  expiresAt: new Date(Date.now() + 30 * 24 * 60 * 60 * 1000).toISOString(),
  description: 'Admin API token'
});

const foundUser = await authStorage.findUserByUsername('alice');
const verifiedToken = await authStorage.findTokenByApiKey('api_key_12345');

// Deletes the user with its tokens and passwords
await authStorage.deleteUser(user.userId);
```

### API Routes

`authDataRoutes` (the default export of `src/api/auth-data-routes.js`) is an
Express router. The paths below assume it is mounted at `/api/auth-data`:

```javascript
import express from 'express';
import { authDataRoutes } from '@link-foundation/links-client';

const app = express();
app.use(express.json());
app.use('/api/auth-data', authDataRoutes);
```

The router uses an `AuthStorageService` with the default data directory
`data/auth-data`, resolved relative to the package source (three levels above
`src/services/`). The directories are created when the module is imported.

Errors are returned as `{ "success": false, "error": "...", "details": "..." }`
with status 400 (missing fields), 401, 404, 409 (duplicate username or email)
or 500.

#### User Routes

##### POST /api/auth-data/users
Create a new user. `username` and `email` are required; if `password` is
given, it is hashed and stored.

**Request**:
```json
{
  "username": "alice",
  "email": "alice@example.com",
  "password": "secure_password_123",
  "profile": {
    "firstName": "Alice",
    "lastName": "Smith"
  }
}
```

**Response**:
```json
{
  "success": true,
  "message": "User created successfully",
  "data": {
    "userId": "user_163562848032862",
    "username": "alice",
    "email": "alice@example.com",
    "createdAt": "2025-11-06T10:30:00.000Z"
  }
}
```

##### GET /api/auth-data/users
Get all users

**Response**:
```json
{
  "success": true,
  "data": [
    {
      "userId": "user_163562848032862",
      "username": "alice",
      "email": "alice@example.com",
      "profile": { ... },
      "createdAt": "2025-11-06T10:30:00.000Z"
    }
  ]
}
```

##### GET /api/auth-data/users/:userId
Get user by ID

**Response**:
```json
{
  "success": true,
  "data": {
    "userId": "user_163562848032862",
    "username": "alice",
    "email": "alice@example.com",
    "profile": { ... }
  }
}
```

##### PUT /api/auth-data/users/:userId
Update `username`, `email` or `profile`

**Request**:
```json
{
  "email": "newemail@example.com",
  "profile": {
    "department": "Engineering"
  }
}
```

##### DELETE /api/auth-data/users/:userId
Delete user (also deletes its tokens and passwords). Returns 404 when `userId`
is not a user, for example the `user` or `type` marker.

#### Token Routes

##### POST /api/auth-data/users/:userId/tokens
Create a token for a user. The API key is generated by the server.

**Request**:
```json
{
  "permissions": ["read", "write"],
  "expiresAt": "2025-12-06T10:30:00.000Z",
  "description": "API access token"
}
```

**Response**:
```json
{
  "success": true,
  "message": "Token created successfully",
  "data": {
    "tokenId": "token_117175089508243",
    "apiKey": "a1b2c3d4...",
    "permissions": ["read", "write"],
    "expiresAt": "2025-12-06T10:30:00.000Z",
    "description": "API access token",
    "createdAt": "2025-11-06T10:30:00.000Z"
  }
}
```

##### GET /api/auth-data/users/:userId/tokens
Get all tokens of a user (including their API keys)

##### DELETE /api/auth-data/tokens/:tokenId
Delete a token. Returns 404 when `tokenId` is not a token.

##### POST /api/auth-data/tokens/verify
Verify a token by API key. Returns 404 for an unknown key and 401 for an
expired token.

**Request**:
```json
{
  "apiKey": "a1b2c3d4..."
}
```

**Response**:
```json
{
  "success": true,
  "data": {
    "tokenId": "token_117175089508243",
    "userId": "user_163562848032862",
    "permissions": ["read", "write"],
    "expiresAt": "2025-12-06T10:30:00.000Z"
  }
}
```

#### Password Routes

##### POST /api/auth-data/users/:userId/password
Set or replace the password of a user

**Request**:
```json
{
  "password": "new_secure_password_456"
}
```

##### POST /api/auth-data/users/:userId/password/verify
Verify a password

**Request**:
```json
{
  "password": "user_entered_password"
}
```

**Response**:
```json
{
  "success": true,
  "data": {
    "valid": true
  }
}
```

#### Authentication Routes

##### POST /api/auth-data/login
Log in with `username` or `email` and `password`. On success a session token
(permission `session`, valid for 24 hours) is created.

**Request**:
```json
{
  "username": "alice",
  "password": "secure_password_123"
}
```

**Response**:
```json
{
  "success": true,
  "message": "Login successful",
  "data": {
    "userId": "user_163562848032862",
    "username": "alice",
    "email": "alice@example.com",
    "sessionToken": "a1b2c3d4...",
    "expiresAt": "2025-11-07T10:30:00.000Z"
  }
}
```

#### Statistics and Maintenance Routes

##### GET /api/auth-data/statistics
Get statistics. `totalLinks` counts every link in the database, including the
type markers and the ownership links.

**Response**:
```json
{
  "success": true,
  "data": {
    "totalLinks": 11,
    "users": { "links": 1, "files": 1 },
    "tokens": { "links": 1, "files": 1 },
    "passwords": { "links": 1, "files": 1 }
  }
}
```

##### DELETE /api/auth-data/clear-all
Delete all authentication data (`clearAllAuthData()`). The body must be
`{ "confirm": "YES_DELETE_ALL" }`.

## Testing

```bash
cd js
npm test
node examples/auth-storage-example.js
```

Tests that need clink are skipped with a warning when clink 5.x is not
installed; `LINKS_CLIENT_REQUIRE_CLINK=1` makes them fail instead. The example
creates a user, a password and a token in a temporary directory, prints the
stored links and deletes the user.

## Security Considerations

### Password Hashing

The API routes use **PBKDF2-SHA512** for password hashing:

```javascript
import crypto from 'crypto';

function hashPassword(password, salt = null) {
  if (!salt) {
    salt = crypto.randomBytes(16).toString('hex');
  }

  const hash = crypto.pbkdf2Sync(password, salt, 100000, 64, 'sha512').toString('hex');

  return { hash, salt, algorithm: 'pbkdf2-sha512', iterations: 100000 };
}
```

**Parameters**:
- Algorithm: PBKDF2 with SHA-512
- Iterations: 100,000
- Salt: 16 random bytes (hex encoded)
- Output: 64-byte hash (hex encoded)

`AuthStorageService` itself stores whatever password data it is given; hash
passwords before you call `setPassword`.

### Token Generation

The API routes create API keys from **32 random bytes** (hex encoded):

```javascript
const apiKey = crypto.randomBytes(32).toString('hex');
```

API keys are stored in plain text in the token files, and
`GET /users/:userId/tokens` returns them.

### Best Practices

1. **Never store plain passwords**: store only hashes and salts
2. **Rotate tokens regularly**: set expiration dates
3. **Use HTTPS**: always use encrypted connections
4. **Rate limiting**: add it to the authentication endpoints
5. **Access control**: the routes do not check who calls them; protect them,
   especially `DELETE /clear-all`
6. **Audit logging**: log authentication events
7. **Token permissions**: use granular permissions

## Performance Considerations

### Trade-offs

1. **External dependency**: requires clink and the .NET runtime
2. **Process overhead**: each operation starts one or more `clink` processes
3. **Two stores**: links and JSON files have to be kept together
4. **Lookups by field**: `findUserByUsername`, `findUserByEmail` and
   `findTokenByApiKey` read every user or token file

### Optimization Tips

1. **Cache frequently accessed data**: users, permissions
2. **Index searches**: keep your own index for username, email or API key
   lookups if there are many entries

## Migration Guide

### From Traditional Database

If you have existing user data in PostgreSQL/MySQL:

1. Export users, tokens, passwords to JSON
2. For each user:
   ```javascript
   const user = await authStorage.createUser(userData);
   await authStorage.setPassword(user.userId, passwordData);
   for (const token of userTokens) {
     await authStorage.createToken(user.userId, token);
   }
   ```

### Example Migration Script

```javascript
import { AuthStorageService } from '@link-foundation/links-client';
import oldDatabase from './old-db-connection.js';

const authStorage = new AuthStorageService({ dataDir: '/path/to/auth-data' });

// Migrate users
const users = await oldDatabase.query('SELECT * FROM users');

for (const oldUser of users) {
  const newUser = await authStorage.createUser({
    username: oldUser.username,
    email: oldUser.email,
    profile: JSON.parse(oldUser.profile || '{}')
  });

  // Migrate password
  await authStorage.setPassword(newUser.userId, {
    hash: oldUser.password_hash,
    salt: oldUser.password_salt,
    algorithm: 'pbkdf2-sha512',
    iterations: 100000
  });

  // Migrate tokens
  const tokens = await oldDatabase.query('SELECT * FROM tokens WHERE user_id = ?', [oldUser.id]);
  for (const token of tokens) {
    await authStorage.createToken(newUser.userId, {
      apiKey: token.api_key,
      permissions: JSON.parse(token.permissions || '[]'),
      expiresAt: token.expires_at,
      description: token.description
    });
  }

  console.log(`Migrated user: ${oldUser.username}`);
}
```

### From links-client 1.x

links-client 1.x stored numeric hashes with numeric type ids. The current
service does not interpret those databases. The JSON files keep their format,
so the same migration loop can read the old `users`, `tokens` and `passwords`
files and store them again; the entities get new IDs.

## Troubleshooting

### clink not found

**Error**: `LinkDB not available: clink command not found. Please install link-cli.`

**Solution**:
```bash
dotnet tool install --global clink
```

The service also looks in `~/.dotnet/tools`. Pass a `linkDB` created with
`new LinkDBService(dbPath, { clinkPath })` to use a binary elsewhere.

### clink too old

clink 2.x corrupts names that contain digits, such as `user_163562848032862`.
Check `clink --version` and update with `dotnet tool update --global clink`.

### Database file locked

clink serializes access to a database with a lock on `<db>.lock` and fails if
the lock is not released within 30 seconds by default. Make sure no other
process keeps the database busy.

### Invalid link query

**Error**: `LinkDB query failed: ...`

The service builds its queries itself, so this usually means an invalid ID
(for example one that starts with `$`) or a clink problem. The message
contains clink's output.

### User not found after creation

1. Check the links: `clink '((($i: $s $t)) (($i: $s $t)))' --db /path/to/auth-data/auth.links --after`
2. Check the user files: `ls -la /path/to/auth-data/users/`
3. Check the logs for errors.
4. Check that the `user_…` link and the `user_….json` file have the same ID.

## References

- link-cli: https://github.com/link-foundation/link-cli
- Links Notation: https://github.com/link-foundation/links-notation
- [DATA_MODEL.md](../../DATA_MODEL.md)
- [SERVICES_README.md](SERVICES_README.md)
- [LINKDB_INTEGRATION.md](LINKDB_INTEGRATION.md): menu storage
