/**
 * Integration of the storage services with a real clink (issue #28).
 *
 * The services run with their own database files in a temporary data
 * directory. The database is then read with clink directly to check what is
 * stored: the type markers from types.lino, named instances and anonymous
 * relations between names, and no numeric type constants. A second service
 * instance on the same files sees the same data.
 *
 * Skipped when clink is not installed.
 */

import { describe } from 'test-anywhere';
import assert from 'node:assert/strict';
import fs from 'fs';
import os from 'os';
import path from 'path';
import AuthStorageService from '../src/services/auth-storage-service.js';
import MenuStorageService, { MENU_ITEM_TYPE } from '../src/services/menu-storage-service.js';
import { parseLinks } from '../src/references.js';
import { loadTypes } from '../src/types.js';
import { itWithClink, runClink } from './support/clink.js';

const READ_ALL = '((($i: $s $t)) (($i: $s $t)))';
const markers = loadTypes();

/** Run a test body with a temporary data directory. */
const withDataDir = body => async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-integration-'));
  try {
    await body(dir);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
};

/** All links of a database, read with clink directly. */
const stored = dbPath => parseLinks(runClink(dbPath, READ_ALL, '--after'));

const pair = link => [link.source, link.target];

describe('storage services on clink', () => {
  itWithClink('stores auth data as named instances and relations between names', withDataDir(async dir => {
    const auth = new AuthStorageService({ dataDir: dir });
    const dbPath = path.join(dir, 'auth.links');
    assert.equal(auth.linkDB.dbPath, dbPath);

    const user = await auth.createUser({ username: 'alice_test', email: 'alice@test.com' });
    const token = await auth.createToken(user.userId, { apiKey: 'test_api_key_12345', permissions: ['read'] });
    const password = await auth.setPassword(user.userId, { hash: 'hash', salt: 'salt', algorithm: 'pbkdf2-sha512' });

    const links = stored(dbPath);
    // The markers come from types.lino, by name
    assert.deepEqual(links.slice(0, markers.length), markers);
    const rest = links.slice(markers.length);
    assert.deepEqual(rest.filter(link => typeof link.id === 'string'), [
      { id: user.userId, source: 'user', target: user.userId },
      { id: token.tokenId, source: 'token', target: token.tokenId },
      { id: password.passwordId, source: 'password', target: password.passwordId }
    ]);
    // Ownership relations are anonymous links between names
    const relations = rest.filter(link => typeof link.id === 'number');
    assert.deepEqual(relations.map(pair), [[token.tokenId, user.userId], [password.passwordId, user.userId]]);
    assert.ok(links.every(link => typeof link.source === 'string' && typeof link.target === 'string'));

    // Another instance on the same files sees the same data
    const reopened = new AuthStorageService({ dataDir: dir });
    assert.deepEqual(await reopened.getUser(user.userId), user);
    assert.deepEqual((await reopened.getUserTokens(user.userId)).map(item => item.tokenId), [token.tokenId]);
    assert.equal((await reopened.findTokenByApiKey('test_api_key_12345')).userId, user.userId);
    assert.equal((await reopened.getUserPassword(user.userId)).passwordId, password.passwordId);
    const stats = await reopened.getStatistics();
    assert.deepEqual([stats.totalLinks, stats.users.links, stats.tokens.links, stats.passwords.links],
      [links.length, 1, 1, 1]);

    await reopened.deleteUser(user.userId);
    assert.deepEqual(stored(dbPath), markers);
  }));

  itWithClink('stores a menu with a cycle as a graph and reads it back after reopening', withDataDir(async dir => {
    const options = { dbPath: path.join(dir, 'menu.links'), dataDir: path.join(dir, 'menu-items') };
    const menu = new MenuStorageService(options);
    const [main] = await menu.storeMenuStructure([
      { label: 'Main', items: [{ label: 'Tasks', to: '/dash' }, { label: 'Agents', to: '/spaces' }] }
    ]);
    const tasks = menu.generateItemId({ label: 'Tasks', to: '/dash' });
    // Tasks also leads back to Main: the same content is the same item
    assert.equal(await menu.storeMenuItem({ label: 'Main' }, tasks), main);

    const links = stored(options.dbPath);
    assert.deepEqual(links.slice(0, markers.length), markers);
    const items = links.filter(link => link.source === MENU_ITEM_TYPE && link.id === link.target);
    assert.equal(items.length, 3);
    assert.ok(links.some(link => link.source === tasks && link.target === main));
    assert.ok(links.some(link => link.source === main && link.target === tasks));

    const reopened = new MenuStorageService(options);
    const structure = await reopened.getMenuStructure();
    const labels = items => items.map(item => item.items
      ? [item._ref ? `&${item.label}` : item.label, labels(item.items)]
      : (item._ref ? `&${item.label}` : item.label));
    // Every item has a parent now, so the items are listed from the first one in the cycle
    assert.deepEqual(labels(structure), [['Main', [['Tasks', ['&Main']], 'Agents']]]);
    assert.equal((await reopened.getStatistics()).rootItems, 0);

    // Deleting Main follows the cycle once and removes everything below it
    assert.equal(await reopened.deleteMenuItem(main), true);
    assert.deepEqual(stored(options.dbPath), markers);
    assert.deepEqual(fs.readdirSync(options.dataDir), []);
  }));
});
