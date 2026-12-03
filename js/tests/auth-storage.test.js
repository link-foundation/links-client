/**
 * AuthStorageService tests (issue #28): users, tokens and passwords are named
 * instances of the `user`, `token` and `password` markers from types.lino;
 * `(tokenId userId)` and `(passwordId userId)` say who owns what.
 *
 * The shared scenarios run against the clink emulator and against a real
 * clink 5.x in a temporary database (skipped when clink is not installed).
 */

import { describe, it } from 'test-anywhere';
import assert from 'node:assert/strict';
import fs from 'fs';
import os from 'os';
import path from 'path';
import AuthStorageService, { USER_TYPE, TOKEN_TYPE, PASSWORD_TYPE } from '../src/services/auth-storage-service.js';
import { MemoryLinkDB } from './support/fake-clink.js';
import { clink, itWithClink, LinkDBService, temporaryDatabase } from './support/clink.js';

const alice = { username: 'alice', email: 'alice@example.com', profile: { firstName: 'Alice', role: 'admin' } };
const bob = { username: 'bob', email: 'bob@example.com', profile: { firstName: 'Bob', role: 'user' } };

/** Links of an entity: its instance link and the relations it takes part in. */
const linksOf = (links, id) => links.filter(link => link.id === id || link.source === id || link.target === id);

const backends = [
  {
    name: 'emulated clink',
    it,
    open: () => {
      const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-auth-'));
      return { db: new MemoryLinkDB(), dir, close: () => fs.rmSync(dir, { recursive: true, force: true }) };
    }
  },
  {
    name: clink.available ? `clink ${clink.version}` : 'clink (not installed)',
    it: itWithClink,
    open: () => {
      const database = temporaryDatabase('auth.links');
      return { db: new LinkDBService(database.dbPath), dir: database.dir, close: database.cleanup };
    }
  }
];

for (const backend of backends) {
  describe(`AuthStorageService on ${backend.name}`, () => {
    const test = (title, body) => backend.it(title, async () => {
      const { db, dir, close } = backend.open();
      try {
        const dataDir = path.join(dir, 'auth-data');
        await body(new AuthStorageService({ linkDB: db, dataDir }), { db, dataDir });
      } finally {
        close();
      }
    });

    test('stores users, passwords and tokens as named instances owned by users', async (auth, { db }) => {
      const user1 = await auth.createUser(alice);
      const user2 = await auth.createUser(bob);
      assert.match(user1.userId, /^user_\d+$/);
      assert.notEqual(user1.userId, user2.userId);
      assert.equal(user1.username, 'alice');
      assert.ok(user1.createdAt);
      assert.deepEqual(await db.readLink(user1.userId), { id: user1.userId, source: USER_TYPE, target: user1.userId });
      assert.deepEqual(await auth.getUser(user1.userId), user1);
      assert.deepEqual((await auth.getAllUsers()).map(user => user.username).sort(), ['alice', 'bob']);
      assert.equal((await auth.findUserByUsername('alice')).userId, user1.userId);
      assert.equal((await auth.findUserByEmail('bob@example.com')).userId, user2.userId);
      assert.equal(await auth.findUserByUsername('nobody'), null);

      const updated = await auth.updateUser(user1.userId, { userId: 'user_1', profile: { firstName: 'Alicia' } });
      assert.equal(updated.userId, user1.userId);
      assert.equal((await auth.getUser(user1.userId)).profile.firstName, 'Alicia');
      await assert.rejects(auth.updateUser('user_0', {}), /User user_0 not found/);

      // A user has one password; setting another replaces it
      const first = await auth.setPassword(user1.userId, { hash: 'h1', salt: 's1', algorithm: 'pbkdf2' });
      assert.match(first.passwordId, /^pwd_\d+$/);
      const second = await auth.setPassword(user1.userId, { hash: 'h2', salt: 's2', algorithm: 'pbkdf2' });
      assert.deepEqual((await auth.getUserPasswords(user1.userId)).map(pwd => pwd.passwordId), [second.passwordId]);
      assert.equal((await auth.getUserPassword(user1.userId)).hash, 'h2');
      assert.equal(await db.readLink(first.passwordId), null);
      assert.equal(await auth.getUserPassword(user2.userId), null);

      const token1 = await auth.createToken(user1.userId, { apiKey: 'key-1', permissions: ['read'] });
      const token2 = await auth.createToken(user1.userId, { apiKey: 'key-2', permissions: ['write'] });
      const token3 = await auth.createToken(user2.userId, { apiKey: 'key-3', permissions: [] });
      assert.match(token1.tokenId, /^token_\d+$/);
      assert.equal(token1.userId, user1.userId);
      assert.deepEqual(await auth.getToken(token1.tokenId), token1);

      const links = await db.readAllLinks();
      const tokenLinks = linksOf(links, token1.tokenId).map(({ source, target }) => [source, target]);
      assert.deepEqual(tokenLinks.sort(), [[TOKEN_TYPE, token1.tokenId], [token1.tokenId, user1.userId]].sort());
      assert.ok(links.some(link => link.source === second.passwordId && link.target === user1.userId));
      assert.deepEqual((await auth.getUserTokens(user1.userId)).map(token => token.apiKey).sort(), ['key-1', 'key-2']);
      assert.deepEqual((await auth.getUserTokens(user2.userId)).map(token => token.apiKey), ['key-3']);
      assert.equal((await auth.findTokenByApiKey('key-2')).tokenId, token2.tokenId);
      assert.equal(await auth.findTokenByApiKey('key-0'), null);

      assert.deepEqual(await auth.getStatistics(), {
        totalLinks: links.length,
        users: { links: 2, files: 2 },
        tokens: { links: 3, files: 3 },
        passwords: { links: 1, files: 1 }
      });

      assert.equal(await auth.deleteToken(token2.tokenId), true);
      assert.deepEqual((await auth.getUserTokens(user1.userId)).map(token => token.apiKey), ['key-1']);
      assert.equal(await auth.getToken(token2.tokenId), null);

      // Deleting a user deletes its tokens and passwords, and nothing of other users
      assert.equal(await auth.deleteUser(user1.userId), true);
      assert.equal(await auth.getUser(user1.userId), null);
      assert.deepEqual(await auth.getUserTokens(user1.userId), []);
      assert.equal(await auth.getUserPassword(user1.userId), null);
      const left = await db.readAllLinks();
      for (const id of [user1.userId, token1.tokenId, second.passwordId]) assert.deepEqual(linksOf(left, id), []);
      assert.deepEqual((await auth.getUserTokens(user2.userId)).map(token => token.tokenId), [token3.tokenId]);
      const stats = await auth.getStatistics();
      assert.deepEqual([stats.users, stats.tokens, stats.passwords], [
        { links: 1, files: 1 }, { links: 1, files: 1 }, { links: 0, files: 0 }
      ]);
    });

    test('refuses tokens and passwords of users that do not exist and leaves no files', async (auth, { db }) => {
      await assert.rejects(auth.createToken('user_0', { apiKey: 'orphan' }), /User user_0 not found/);
      await assert.rejects(auth.setPassword('user_0', { hash: 'x' }), /User user_0 not found/);
      // A token is not a user, even though it is a named link
      const user = await auth.createUser(alice);
      const token = await auth.createToken(user.userId, { apiKey: 'key' });
      await assert.rejects(auth.createToken(token.tokenId, { apiKey: 'nested' }), /not found/);

      const stats = await auth.getStatistics();
      assert.deepEqual([stats.users.files, stats.tokens.files, stats.passwords.files], [1, 1, 0]);
      assert.deepEqual((await db.readAllLinks()).filter(link => link.source === TOKEN_TYPE).map(link => link.id), [token.tokenId]);
      assert.equal(await auth.deleteUser('user_0'), false);
      assert.equal((await auth.getAllUsers()).length, 1);
    });

    test('deletes only instances of the type, never type markers', async (auth, { db }) => {
      const user = await auth.createUser(alice);
      const token = await auth.createToken(user.userId, { apiKey: 'key' });
      const password = await auth.setPassword(user.userId, { hash: 'h', salt: 's' });
      const before = await db.readAllLinks();

      // Deleting a marker would cascade to every instance (and `type` to every marker)
      const attempts = [
        ['deleteUser', [USER_TYPE, 'type', token.tokenId]],
        ['deleteToken', [TOKEN_TYPE, 'type', user.userId]],
        ['deletePassword', [PASSWORD_TYPE, 'type', user.userId]]
      ];
      for (const [method, names] of attempts) {
        for (const name of names) assert.equal(await auth[method](name), false, `${method}(${name})`);
      }
      assert.deepEqual(await db.readAllLinks(), before);
      assert.deepEqual(await auth.getUser(user.userId), user);
      assert.deepEqual(await auth.getToken(token.tokenId), token);

      assert.equal(await auth.deletePassword(password.passwordId), true);
      assert.equal(await auth.getUserPassword(user.userId), null);
    });
  });
}

describe('AuthStorageService on emulated clink only', () => {
  const withAuth = body => async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-auth-'));
    const db = new MemoryLinkDB();
    try {
      await body(new AuthStorageService({ linkDB: db, dataDir: dir }), { db, dir });
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  };

  it('gives equal requests in the same millisecond different names', withAuth(async auth => {
    const realNow = Date.now;
    Date.now = () => 1700000000000;
    try {
      const first = await auth.createUser(alice);
      const second = await auth.createUser(alice);
      assert.notEqual(first.userId, second.userId);
      assert.equal((await auth.getAllUsers()).length, 2);
    } finally {
      Date.now = realNow;
    }
  }));

  it('removes the data file of a user whose link is refused', withAuth(async (auth, { db, dir }) => {
    auth.generateId = () => 'clash';
    await db.ensureTypes();
    await db.createNamedLink('clash', USER_TYPE, TOKEN_TYPE);
    await assert.rejects(auth.createUser(alice), /clash/);
    assert.deepEqual(fs.readdirSync(path.join(dir, 'users')), []);
  }));

  it('keeps data files of names from requests inside the data directory', withAuth(async (auth, { dir }) => {
    assert.equal(await auth.getUser('../../etc/passwd'), null);
    await auth.saveData(auth.usersDir, '../escape', { ok: true });
    assert.deepEqual(fs.readdirSync(auth.usersDir), ['..%2Fescape.json']);
    assert.deepEqual(fs.readdirSync(dir).sort(), ['passwords', 'tokens', 'users']);
  }));

  it('clears links and data files', withAuth(async (auth, { db }) => {
    const user = await auth.createUser(alice);
    await auth.createToken(user.userId, { apiKey: 'key' });
    await auth.setPassword(user.userId, { hash: 'h' });
    assert.equal(await auth.clearAllAuthData(), true);
    assert.deepEqual(await db.readAllLinks(), []);
    const stats = await auth.getStatistics();
    assert.deepEqual([stats.totalLinks, stats.users.files, stats.tokens.files, stats.passwords.files], [0, 0, 0, 0]);
  }));

  it('requires the user, token and password markers in the types file', () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-types-'));
    try {
      const typesPath = path.join(dir, 'types.lino');
      fs.writeFileSync(typesPath, `type: type type\n${USER_TYPE}: type ${USER_TYPE}\n${TOKEN_TYPE}: type ${TOKEN_TYPE}\n`);
      assert.throws(
        () => new AuthStorageService({ linkDB: new MemoryLinkDB({ typesPath }), dataDir: dir }),
        new RegExp(PASSWORD_TYPE)
      );
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
