/**
 * MenuStorageService tests (issue #28): menus are graphs of named items.
 *
 * Items are instances `(name: menu-item name)` and `(child parent)` places an
 * item under another one. An item may be its own parent or part of a cycle,
 * and every traversal must still terminate.
 *
 * The shared scenarios run against the clink emulator and against a real
 * clink 5.x in a temporary database (skipped when clink is not installed).
 */

import { describe, it } from 'test-anywhere';
import assert from 'node:assert/strict';
import fs from 'fs';
import os from 'os';
import path from 'path';
import MenuStorageService, { MENU_ITEM_TYPE, readMenuGraph } from '../src/services/menu-storage-service.js';
import { MemoryLinkDB } from './support/fake-clink.js';
import { clink, itWithClink, LinkDBService, temporaryDatabase } from './support/clink.js';

const sampleMenu = [
  {
    label: 'Главное',
    icon: 'pi pi-home',
    items: [
      { label: 'Задачи', icon: 'pi pi-fw pi-home', to: '/dash' },
      { label: 'Агенты', icon: 'pi pi-fw pi-th-large', to: '/spaces' }
    ]
  },
  {
    label: 'Управление',
    icon: 'pi pi-briefcase',
    items: [
      { label: 'Редактор', icon: 'pi pi-pencil', to: '/editor' },
      { label: 'Таблицы', icon: 'pi pi-fw pi-table', to: '/A2025/tables' }
    ]
  }
];

/** Labels of a menu structure, children nested; references are marked with `&`. */
const outline = items => items.map(item => {
  const label = item._ref ? `&${item.label}` : item.label;
  return item.items ? [label, outline(item.items)] : label;
});

const backends = [
  {
    name: 'emulated clink',
    it,
    open: () => {
      const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-menu-'));
      return { db: new MemoryLinkDB(), dir, close: () => fs.rmSync(dir, { recursive: true, force: true }) };
    }
  },
  {
    name: clink.available ? `clink ${clink.version}` : 'clink (not installed)',
    it: itWithClink,
    open: () => {
      const database = temporaryDatabase('menu.links');
      return { db: new LinkDBService(database.dbPath), dir: database.dir, close: database.cleanup };
    }
  }
];

for (const backend of backends) {
  describe(`MenuStorageService on ${backend.name}`, () => {
    const test = (title, body) => backend.it(title, async () => {
      const { db, dir, close } = backend.open();
      try {
        const dataDir = path.join(dir, 'menu-items');
        await body(new MenuStorageService({ linkDB: db, dataDir }), { db, dataDir });
      } finally {
        close();
      }
    });

    test('stores a menu structure under content names and reads it back', async (menu, { db, dataDir }) => {
      const roots = await menu.storeMenuStructure(sampleMenu, 0);
      assert.equal(roots.length, 2);
      for (const root of roots) assert.match(root, /^menu-item-[0-9a-f]{12}$/);
      assert.equal(roots[0], menu.generateItemId({ label: 'Главное', icon: 'pi pi-home' }));

      const structure = await menu.getMenuStructure();
      assert.deepEqual(outline(structure), [
        ['Главное', ['Задачи', 'Агенты']],
        ['Управление', ['Редактор', 'Таблицы']]
      ]);
      assert.deepEqual(await menu.getMenuStructure(0), structure);
      assert.equal(structure[0]._itemId, roots[0]);
      assert.equal(structure[0]._linkId, roots[0]);
      // A child's link is the anonymous relation (child parent)
      const child = structure[0].items[0];
      assert.equal(typeof child._linkId, 'number');
      assert.deepEqual(await db.readLink(child._linkId), { id: child._linkId, source: child._itemId, target: roots[0] });
      assert.deepEqual(await db.readLink(roots[0]), { id: roots[0], source: MENU_ITEM_TYPE, target: roots[0] });

      assert.deepEqual(outline(await menu.getMenuStructure(roots[1])), ['Редактор', 'Таблицы']);

      const flat = await menu.getAllMenuItems();
      assert.equal(flat.length, 6);
      assert.deepEqual(flat.filter(item => item._parentId === null).map(item => item._itemId).sort(), [...roots].sort());

      const links = await db.readAllLinks();
      const stats = await menu.getStatistics();
      assert.deepEqual(stats, { totalLinks: links.length, totalFiles: 6, rootItems: 2 });
      assert.equal(fs.readdirSync(dataDir).length, 6);
      // Storing the same menu again changes nothing
      assert.deepEqual(await menu.storeMenuStructure(sampleMenu), roots);
      assert.equal((await db.readAllLinks()).length, links.length);
    });

    test('adds and deletes items, and refuses parents that do not exist', async (menu, { db }) => {
      const [root] = await menu.storeMenuStructure([sampleMenu[0]]);
      const extra = await menu.storeMenuItem({ label: 'Новый пункт', icon: 'pi pi-star', to: '/new-item' }, root);
      const top = await menu.storeMenuItem({ label: 'Top', to: '/top' });
      assert.deepEqual(outline(await menu.getMenuStructure()), [
        ['Главное', ['Задачи', 'Агенты', 'Новый пункт']],
        'Top'
      ]);
      await assert.rejects(menu.storeMenuItem({ label: 'Lost' }, 'missing'), /Parent menu item missing does not exist/);
      await assert.rejects(menu.storeMenuStructure([{ label: 'Lost', items: [{ label: 'Leaf' }] }], 'missing'), /does not exist/);
      // Refused items leave no data files behind
      assert.equal(await menu.loadItemData(menu.generateItemId({ label: 'Lost' })), null);
      assert.equal(await menu.loadItemData(menu.generateItemId({ label: 'Leaf' })), null);

      assert.equal(await menu.deleteMenuItem(extra), true);
      assert.equal(await menu.deleteMenuItem(top), true);
      assert.deepEqual(outline(await menu.getMenuStructure()), [['Главное', ['Задачи', 'Агенты']]]);
      assert.equal(await db.readLink(extra), null);
      assert.equal(await menu.loadItemData(extra), null);

      // Deleting an item deletes everything below it
      await menu.deleteMenuItem(root);
      assert.deepEqual(await menu.getMenuStructure(), []);
      assert.deepEqual(readMenuGraph(await db.readAllLinks()).items, []);
      assert.equal((await menu.getStatistics()).totalFiles, 0);
    });

    test('terminates on an item that is its own parent', async (menu, { db }) => {
      const item = { label: 'Loop', to: '/loop' };
      const loop = menu.generateItemId(item);
      assert.equal(await menu.storeMenuItem(item, loop), loop);
      const relation = (await db.findLinks({ source: loop, target: loop }))[0];
      assert.equal(typeof relation.id, 'number');

      // Reachable only through its own cycle, so it is listed at the top
      assert.deepEqual(outline(await menu.getMenuStructure()), [['Loop', ['&Loop']]]);
      assert.deepEqual(outline(await menu.getMenuStructure(loop)), ['&Loop']);
      assert.deepEqual((await menu.getAllMenuItems()).map(entry => entry._parentId), [loop]);
      assert.equal((await menu.getStatistics()).rootItems, 0);

      assert.equal(await menu.deleteMenuItem(loop), true);
      assert.deepEqual(readMenuGraph(await db.readAllLinks()), { items: [], relations: [], children: new Map(), parents: new Map() });
    });

    test('terminates on a two-cycle and deletes it from either end', async (menu, { db }) => {
      const a = await menu.storeMenuItem({ label: 'A' });
      const b = await menu.storeMenuItem({ label: 'B' }, a);
      await menu.storeMenuItem({ label: 'A' }, b);
      const c = await menu.storeMenuItem({ label: 'C' }, b);

      assert.deepEqual(outline(await menu.getMenuStructure()), [['A', [['B', ['&A', 'C']]]]]);
      assert.deepEqual(outline(await menu.getMenuStructure(b)), [['A', ['&B']], 'C']);
      assert.equal((await menu.getAllMenuItems()).length, 3);

      await menu.deleteMenuItem(b);
      assert.deepEqual(readMenuGraph(await db.readAllLinks()).items, []);
      for (const name of [a, b, c]) assert.equal(await menu.loadItemData(name), null);
    });

    test('deletes only menu items, never type markers', async (menu, { db }) => {
      const [root] = await menu.storeMenuStructure([sampleMenu[0]]);
      const before = await db.readAllLinks();

      // Deleting a marker would cascade to every instance (and `type` to every marker)
      for (const name of [MENU_ITEM_TYPE, 'type', 'user', 'missing']) {
        assert.equal(await menu.deleteMenuItem(name), false, name);
        assert.equal(await db.deleteMenuItem(name), false, name);
      }
      assert.deepEqual(await db.readAllLinks(), before);

      assert.equal(await db.deleteMenuItem(root), true);
      assert.equal(await db.readLink(root), null);
    });
  });
}

describe('MenuStorageService on emulated clink only', () => {
  const open = () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-menu-'));
    const db = new MemoryLinkDB();
    return { menu: new MenuStorageService({ linkDB: db, dataDir: dir }), db, dir };
  };

  it('stores an item object that contains itself once and links it again', async () => {
    const { menu, dir } = open();
    try {
      const item = { label: 'Self', items: [] };
      item.items.push(item, { label: 'Leaf' });
      const [self] = await menu.storeMenuStructure([item]);
      assert.deepEqual(outline(await menu.getMenuStructure()), [['Self', ['&Self', 'Leaf']]]);
      assert.equal(await menu.loadItemData(self).then(data => data.label), 'Self');
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('keeps a group item whose only data is its children', async () => {
    const { menu, dir } = open();
    try {
      // The group is stored with the data {}, which is still an item
      await menu.storeMenuStructure([{ items: [{ label: 'Child' }] }]);
      const structure = await menu.getMenuStructure();
      assert.equal(structure.length, 1);
      assert.deepEqual(outline(structure[0].items), ['Child']);
      assert.equal((await menu.getAllMenuItems()).length, 2);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('keeps data files of names from requests inside the data directory', async () => {
    const { menu, dir } = open();
    try {
      await menu.saveItemData('../escape', { label: 'x' });
      assert.deepEqual(fs.readdirSync(dir), ['..%2Fescape.json']);
      assert.deepEqual(await menu.loadItemData('../escape'), { label: 'x' });
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('clears links, type markers and data files', async () => {
    const { menu, db, dir } = open();
    try {
      await menu.storeMenuStructure(sampleMenu);
      assert.equal(await menu.clearAllMenus(), true);
      assert.deepEqual(await db.readAllLinks(), []);
      assert.deepEqual(fs.readdirSync(dir), []);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('refuses a types file without the menu-item marker', () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-types-'));
    try {
      const typesPath = path.join(dir, 'types.lino');
      fs.writeFileSync(typesPath, 'type: type type\n');
      assert.throws(
        () => new MenuStorageService({ linkDB: new MemoryLinkDB({ typesPath }), dataDir: dir }),
        /menu-item/
      );
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
