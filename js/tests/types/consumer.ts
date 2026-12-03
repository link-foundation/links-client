import {
  AuthStorageService,
  ILinks,
  LinkDBService,
  MENU_ITEM_TYPE,
  MenuStorageService,
  NULL_ADDRESS,
  RecursiveLinks,
  formatReference,
  isVariable,
  loadTypes,
  type Link,
  type MenuItem,
  type NestedReadValue,
  type Reference,
} from '../../src/index.js';

const db = new LinkDBService('/tmp/example.links', { autoCreateMissingReferences: true });
const created: Promise<Link> = db.createLink('home', 'settings');
const named: Promise<Link> = db.createNamedLink('home', MENU_ITEM_TYPE, 'home');
const found: Promise<Link | null> = db.readLink('home');
const byAddress: Promise<Link | null> = db.readLink(7);
const aliases: Promise<Map<number, Reference>> = db.resolveAddresses([7, 'home']);
const markers: Link[] = loadTypes();
const quoted: string = formatReference('2');

const menu: MenuItem[] = [{ label: 'Home', to: '/', items: [{ label: 'Child' }] }];
const menuStorage = new MenuStorageService({ dataDir: '/tmp/menu-items' });
const menuIds: Promise<string[]> = menuStorage.storeMenuStructure(menu, NULL_ADDRESS);

const auth = new AuthStorageService({ dataDir: '/tmp/auth-data' });
const userId: Promise<string> = auth.createUser({ username: 'alice' }).then(user => user.userId);

const links = new ILinks();
const { Any, Null } = links.getConstants();
const count: Promise<number> = links.count([Any, 'home', Any]);
const none: Promise<number> = links.count([Null]);
const id: Promise<Reference> = links.create(['home', MENU_ITEM_TYPE, 'home']);
const variable: boolean = isVariable(Any);

const recursive = new RecursiveLinks(null, { linkDB: db });
const notation: string = recursive.toLinksNotation({ colors: ['red', 'green', 'blue'] });
const sequence: Promise<string> = recursive.createSequence(['red', 'green', 'blue'], 'colors');
const nested: Promise<NestedReadValue> = recursive.readAsNested('colors');

void [created, named, found, byAddress, aliases, markers, quoted, menuIds, userId, count, none, id, variable, notation, sequence, nested];
