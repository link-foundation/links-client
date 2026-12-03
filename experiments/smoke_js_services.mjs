// Smoke test of the name-first JS services against a real clink.
// Usage: DOTNET_GCHeapHardLimit=0x20000000 node experiments/smoke_js_services.mjs
import os from 'os';
import path from 'path';
import fs from 'fs/promises';
import LinkDBService from '../js/src/services/link-db-service.js';
import MenuStorageService from '../js/src/services/menu-storage-service.js';
import AuthStorageService from '../js/src/services/auth-storage-service.js';

const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'links-client-smoke-'));
try {
  const menuDB = new LinkDBService(path.join(dir, 'menu.links'));
  const menus = new MenuStorageService({ linkDB: menuDB, dataDir: path.join(dir, 'menu') });
  const top = await menus.storeMenuStructure([
    { label: 'Home', icon: 'pi-home', to: '/' },
    { label: 'Settings', icon: 'pi-cog', items: [{ label: 'Profile', to: '/profile' }] }
  ]);
  console.log('top', top);
  const [home, settings] = top;
  // Make a two-cycle: Home under Settings, Settings under Home
  await menuDB.createLink(home, settings);
  await menuDB.createLink(settings, home);
  // Self-loop: Home is its own parent
  await menuDB.createLink(home, home);
  console.log('links', (await menuDB.readAllLinks()).map(l => `(${l.id}: ${l.source} ${l.target})`).join(' '));
  console.log('structure', JSON.stringify(await menus.getMenuStructure(), null, 1));
  console.log('flat', (await menus.getAllMenuItems()).map(i => `${i.label}<-${i._parentId}`).join(', '));
  console.log('stats', await menus.getStatistics());
  console.log('delete', await menus.deleteMenuItem(home));
  console.log('after delete', (await menuDB.readAllLinks()).map(l => `(${l.id}: ${l.source} ${l.target})`).join(' '));

  const auth = new AuthStorageService({ dataDir: path.join(dir, 'auth') });
  const user = await auth.createUser({ username: 'alice', email: 'alice@example.test' });
  const token = await auth.createToken(user.userId, { apiKey: 'k1' });
  await auth.setPassword(user.userId, { hash: 'h1' });
  const pwd = await auth.setPassword(user.userId, { hash: 'h2' });
  console.log('users', (await auth.getAllUsers()).map(u => u.userId));
  console.log('tokens', (await auth.getUserTokens(user.userId)).map(t => t.tokenId), token.tokenId);
  console.log('password', (await auth.getUserPassword(user.userId))?.passwordId, pwd.passwordId);
  console.log('byKey', (await auth.findTokenByApiKey('k1'))?.tokenId);
  console.log('stats', JSON.stringify(await auth.getStatistics()));
  try {
    await auth.createToken('user_missing', { apiKey: 'k2' });
  } catch (error) {
    console.log('missing user error:', error.message);
  }
  console.log('deleteUser', await auth.deleteUser(user.userId));
  console.log('auth links after delete', (await auth.linkDB.readAllLinks()).map(l => `(${l.id}: ${l.source} ${l.target})`).join(' '));
  console.log('stats', JSON.stringify(await auth.getStatistics()));
} finally {
  await fs.rm(dir, { recursive: true, force: true });
}
