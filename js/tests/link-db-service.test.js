/**
 * LinkDBService tests (issue #28: name-first links).
 *
 * The shared scenarios run twice: against the in-memory clink emulator
 * (always) and against a real clink 5.x in a temporary database (skipped when
 * clink is not installed, required in CI with LINKS_CLIENT_REQUIRE_CLINK=1).
 */

import { describe, it } from 'test-anywhere';
import assert from 'node:assert/strict';
import fs from 'fs';
import os from 'os';
import path from 'path';
import { MemoryLinkDB } from './support/fake-clink.js';
import { clink, itWithClink, LinkDBService, temporaryDatabase } from './support/clink.js';
import { contentName, NULL_ADDRESS } from '../src/services/link-db-service.js';

const byId = (a, b) => String(a.id).localeCompare(String(b.id));
const sorted = links => [...links].sort(byId);

const backends = [
  {
    name: 'emulated clink',
    it,
    open: (options = {}) => ({ db: new MemoryLinkDB(options), close() {} })
  },
  {
    name: clink.available ? `clink ${clink.version}` : 'clink (not installed)',
    it: itWithClink,
    open: (options = {}) => {
      const database = temporaryDatabase();
      return { db: new LinkDBService(database.dbPath, options), close: database.cleanup, database };
    }
  }
];

for (const backend of backends) {
  describe(`LinkDBService on ${backend.name}`, () => {
    const test = (title, body, options) => backend.it(title, async () => {
      const opened = backend.open(options);
      try {
        await body(opened.db, opened);
      } finally {
        opened.close();
      }
    });

    test('refuses address 0, which is NULL in clink, before sending a query', async db => {
      await assert.rejects(db.createLink(NULL_ADDRESS, 'a'), { name: 'TypeError', message: /NULL/ });
      await assert.rejects(db.createLink('a', 0), TypeError);
      await assert.rejects(db.createNamedLink('a', 0, 'a'), TypeError);
      await assert.rejects(db.createLinks([{ source: 'a', target: 0 }]), TypeError);
      await assert.rejects(db.updateLink('a', 'b', 0), TypeError);
      assert.equal(await db.readLink(0), null);
      assert.deepEqual(await db.readAllLinks(), []);
    });

    test('refuses addresses as names, since clink assigns addresses itself', async db => {
      await assert.rejects(db.createNamedLink(5, 'a', 'b'), /use a name instead of address 5/);
      await assert.rejects(db.createLinks([{ id: 5, source: 'a', target: 'b' }]), TypeError);
    });

    test('creates anonymous links, and missing references as points', async db => {
      const link = await db.createLink('home', 'settings');
      assert.equal(typeof link.id, 'number');
      assert.deepEqual({ source: link.source, target: link.target }, { source: 'home', target: 'settings' });
      // Doublets are unique
      assert.deepEqual(await db.createLink('home', 'settings'), link);
      assert.deepEqual(sorted(await db.readAllLinks()), sorted([
        link,
        { id: 'home', source: 'home', target: 'home' },
        { id: 'settings', source: 'settings', target: 'settings' }
      ]));
      assert.deepEqual(await db.readLink(link.id), link);
    });

    test('refuses addresses that do not exist, since clink would make them points or new addresses', async db => {
      const link = await db.createLink('a', 'b');
      const missing = typeof link.id === 'number' ? link.id + 10 : 50;
      const before = sorted(await db.readAllLinks());
      await assert.rejects(db.createLink(missing, 'a'), new RegExp(`Address ${missing} does not exist`));
      await assert.rejects(db.createNamedLink('x', 'a', missing), /does not exist/);
      await assert.rejects(db.createLinks([{ source: link.id, target: missing }]), /does not exist/);
      await assert.rejects(db.updateLink(link.id, missing, 'b'), /does not exist/);
      assert.deepEqual(sorted(await db.readAllLinks()), before);
      // Existing addresses are fine
      const nested = await db.createLink(link.id, 'a');
      assert.deepEqual({ source: nested.source, target: nested.target }, { source: link.id, target: 'a' });
    });

    test('refuses missing references when auto-creation is off', async db => {
      await assert.rejects(db.createLink('home', 'settings'));
      assert.deepEqual(await db.readAllLinks(), []);
    }, { autoCreateMissingReferences: false });

    test('creates named links once and never renames or redefines a link', async db => {
      const home = await db.createNamedLink('home', 'menu-item', 'home');
      assert.deepEqual(home, { id: 'home', source: 'menu-item', target: 'home' });
      assert.deepEqual(await db.createNamedLink('home', 'menu-item', 'home'), home);

      // clink would redefine (home: menu-item home)
      await assert.rejects(db.createNamedLink('home', 'user', 'home'), /Link name home is already used by \(home: menu-item home\)/);
      // clink would rename the link that owns the pair
      const relation = await db.createLink('home', 'settings');
      await assert.rejects(db.createNamedLink('home-settings', 'home', 'settings'), /the pair already belongs to/);
      await assert.rejects(
        db.createLinks([{ id: 'a', source: 'x', target: 'y' }, { id: 'b', source: 'x', target: 'y' }]),
        /the pair already belongs to \(a: x y\)/
      );

      assert.deepEqual(await db.readLink('home'), home);
      assert.deepEqual(await db.readLink(relation.id), relation);
    });

    test('creates links that refer to each other in one query, in any order', async db => {
      const links = [
        { id: 'S.2', source: 'S.1', target: 'c' },
        { id: 'S.1', source: 'S', target: 'b' },
        { id: 'S', source: 'sequence', target: 'S' },
        { source: 'S.2', target: 'S' }
      ];
      const created = await db.createLinks(links);
      assert.deepEqual(created.slice(0, 3), links.slice(0, 3));
      assert.equal(typeof created[3].id, 'number');
      assert.deepEqual(await db.readLink('S'), { id: 'S', source: 'sequence', target: 'S' });
    });

    test('reads a missing name as null and leaves the database alone when asked to change it', async db => {
      // In the index position clink matches every link for a name that does
      // not exist, so a careless update or delete would touch all of them.
      await db.createNamedLink('home', 'menu-item', 'home');
      await db.createLink('home', 'settings');
      const before = sorted(await db.readAllLinks());

      assert.equal(await db.readLink('missing'), null);
      assert.equal(await db.readLink(987654), null);
      assert.equal(await db.updateLink('missing', 'a', 'b'), null);
      assert.equal(await db.deleteLink('missing'), false);
      assert.equal(await db.deleteLink(987654), false);
      assert.deepEqual(sorted(await db.readAllLinks()), before);
    });

    test('finds links by exact id, source and target', async db => {
      const home = await db.createNamedLink('home', 'menu-item', 'home');
      const about = await db.createNamedLink('about', 'menu-item', 'about');
      const relation = await db.createLink('about', 'home');
      // menu-item was missing, so clink created it as the point (menu-item: menu-item menu-item)
      const marker = { id: 'menu-item', source: 'menu-item', target: 'menu-item' };
      assert.deepEqual(sorted(await db.findLinks({ source: 'menu-item' })), sorted([home, about, marker]));
      assert.deepEqual(await db.findLinks({ source: 'about', target: 'home' }), [relation]);
      assert.deepEqual(await db.findLinks({ id: 'home' }), [home]);
      assert.deepEqual(await db.findLinks({ target: 'nowhere' }), []);
    });

    test('updates links, and returns the surviving link when the new pair exists', async db => {
      const moved = await db.createLink('p', 'q');
      assert.deepEqual(await db.updateLink(moved.id, 'p', 'r'), { id: moved.id, source: 'p', target: 'r' });

      const kept = await db.createLink('x', 'y');
      const merged = await db.createLink('x', 'z');
      const referrer = await db.createLink(merged.id, 'w');
      // Doublets are unique, so clink merges (x z) into (x y) and points the
      // links that referred to it at the survivor.
      assert.deepEqual(await db.updateLink(merged.id, 'x', 'y'), kept);
      assert.equal(await db.readLink(merged.id), null);
      assert.deepEqual(await db.readLink(referrer.id), { id: referrer.id, source: kept.id, target: 'w' });
    });

    test('cascades deletes and terminates on a self-loop and a two-cycle', async db => {
      await db.createLinks([
        { id: 'a', source: 'b', target: 'x' },
        { id: 'b', source: 'a', target: 'x' },
        { id: 'loop', source: 'loop', target: 'x' },
        { source: 'loop', target: 'a' }
      ]);
      assert.deepEqual(await db.readLink('a'), { id: 'a', source: 'b', target: 'x' });
      assert.deepEqual(await db.readLink('b'), { id: 'b', source: 'a', target: 'x' });
      assert.equal(await db.deleteLink('a'), true);
      assert.deepEqual(sorted(await db.readAllLinks()), [
        { id: 'loop', source: 'loop', target: 'x' },
        { id: 'x', source: 'x', target: 'x' }
      ]);
      assert.equal(await db.deleteLink('a'), false);
      assert.equal(await db.deleteLink('loop'), true);
      // x is a point (x: x x), the smallest self-loop
      assert.equal(await db.deleteLink('x'), true);
      assert.deepEqual(await db.readAllLinks(), []);
    });

    test('makes a two-cycle with updates and deletes it from one end', async db => {
      await db.createLinks([{ id: 'a', source: 'x', target: 'y' }, { id: 'b', source: 'x', target: 'z' }]);
      assert.deepEqual(await db.updateLink('a', 'b', 'b'), { id: 'a', source: 'b', target: 'b' });
      assert.deepEqual(await db.updateLink('b', 'a', 'a'), { id: 'b', source: 'a', target: 'a' });
      assert.equal(await db.deleteLink('b'), true);
      assert.deepEqual((await db.readAllLinks()).map(link => link.id).sort(), ['x', 'y', 'z']);
    });

    test('refuses links that clink would turn into a renamed or merged point', async db => {
      // `a` is missing: clink creates the point (a: a a), which owns the pair,
      // and renames it to b instead of storing (b: a a).
      await assert.rejects(db.createNamedLink('b', 'a', 'a'), /a is not stored yet, so clink would create the point \(a: a a\) first/);
      // `b` is defined later in the batch, so it is still a point when (a: b b) is stored
      await assert.rejects(
        db.createLinks([{ id: 'a', source: 'b', target: 'b' }, { id: 'b', source: 'c', target: 'd' }]),
        /b is not stored yet/
      );
      assert.deepEqual(await db.readAllLinks(), []);

      // Defined earlier in the batch, or stored, is fine
      await db.createLinks([{ id: 'q', source: 'r', target: 's' }, { id: 'p', source: 'q', target: 'q' }]);
      assert.deepEqual(await db.readLink('p'), { id: 'p', source: 'q', target: 'q' });
      assert.deepEqual(await db.createNamedLink('o', 'r', 's').catch(error => error.message), 'Cannot create (o: r s): the pair already belongs to (q: r s), and doublets are unique, so clink would rename that link');

      // Updating to (m m) with m missing would merge the link into the new point m
      await assert.rejects(db.updateLink('q', 'm', 'm'), /m does not exist, so clink would create the point \(m: m m\) and merge the link into it/);
      assert.deepEqual(await db.readLink('q'), { id: 'q', source: 'r', target: 's' });
      assert.equal(await db.readLink('m'), null);
    });

    test('writes the type markers from types.lino once and creates instances of them', async db => {
      const markers = await db.ensureTypes();
      assert.deepEqual(markers, db.types);
      assert.deepEqual(await db.ensureTypes({ force: true }), db.types);
      assert.deepEqual(sorted(await db.readAllLinks()), sorted(db.types));

      const home = await db.createInstance('menu-item', 'home');
      assert.deepEqual(home, { id: 'home', source: 'menu-item', target: 'home' });
      await db.createInstance('user', 'alice');
      assert.deepEqual(await db.getInstances('menu-item'), [home]);
      await assert.rejects(db.createInstance('widget', 'w'), /missing type marker\(s\) widget/);

      // Deleting a marker deletes its instances; the marker comes back on demand
      assert.equal(await db.deleteLink('menu-item'), true);
      assert.deepEqual(await db.getInstances('menu-item'), []);
      assert.deepEqual(await db.createInstance('menu-item', 'about'), { id: 'about', source: 'menu-item', target: 'about' });
    });

    test('reports type markers that conflict with stored links', async db => {
      await db.createNamedLink('user', 'person', 'user');
      await assert.rejects(db.ensureTypes(), /conflict with the database: Link name user is already used by \(user: person user\)/);
    });

    test('checks the type markers again after an update or a delete changes one', async db => {
      await db.ensureTypes();

      // An update that turns the `user` marker into something else
      await db.updateLink('user', 'menu-item', 'user');
      await assert.rejects(db.ensureTypes(), /conflict with the database/);
      await assert.rejects(db.createInstance('user', 'alice'), /conflict with the database/);
      await db.updateLink('user', 'type', 'user');
      await db.createInstance('user', 'alice');

      // A delete that removes the marker along with a link it refers to
      await db.createInstance('menu-item', 'home');
      await db.executeQuery('(((user: $s $t)) ((user: home user)))');
      assert.equal(await db.deleteLink('home'), true);
      assert.equal(await db.readLink('user'), null);
      await db.ensureTypes();
      assert.deepEqual(await db.readLink('user'), { id: 'user', source: 'type', target: 'user' });
    });

    test('stores menu items under content names', async db => {
      const name = await db.storeMenuItem({ label: 'Home', to: '/' });
      assert.equal(name, contentName('menu-item', { label: 'Home', to: '/' }));
      assert.deepEqual(await db.getAllMenuItems(), [{ id: name, source: 'menu-item', target: name }]);
      assert.equal(await db.deleteMenuItem(name), true);
      assert.deepEqual(await db.getAllMenuItems(), []);
    });

    test('round-trips names with digits, spaces, quotes and other scripts', async db => {
      const names = ['42', 'a b', "it's", 'Главное', 'item_7', '*'];
      for (const name of names) {
        assert.deepEqual(await db.createNamedLink(name, 'thing', name), { id: name, source: 'thing', target: name });
      }
      for (const name of names) {
        assert.deepEqual(await db.readLink(name), { id: name, source: 'thing', target: name });
      }
      assert.deepEqual(
        sorted(await db.findLinks({ source: 'thing' })),
        sorted([...names, 'thing'].map(name => ({ id: name, source: 'thing', target: name })))
      );
    });

    test('updates and deletes the link named * and nothing else', async db => {
      // Unquoted, clink reads * as "any link", which matches every link
      await db.ensureTypes();
      await db.createInstance('user', 'alice');
      assert.deepEqual(await db.createInstance('user', '*'), { id: '*', source: 'user', target: '*' });
      assert.deepEqual(await db.updateLink('*', 'alice', '*'), { id: '*', source: 'alice', target: '*' });
      assert.equal(await db.deleteLink('*'), true);
      assert.equal(await db.readLink('*'), null);
      assert.deepEqual(
        sorted(await db.readAllLinks()),
        sorted([...db.types, { id: 'alice', source: 'user', target: 'alice' }])
      );
    });

    test('clears the database, type markers included', async db => {
      await db.ensureTypes();
      await db.createInstance('menu-item', 'home');
      assert.equal(await db.clearDatabase(), true);
      assert.deepEqual(await db.readAllLinks(), []);
      await db.ensureTypes();
      assert.deepEqual(sorted(await db.readAllLinks()), sorted(db.types));
    });
  });
}

describe('LinkDBService queries (emulated clink)', () => {
  it('reads with the universal form and writes names, not hash-derived numbers', async () => {
    const db = new MemoryLinkDB();
    await db.ensureTypes();
    await db.createInstance('menu-item', 'home');
    await db.createLink('home', 'about');
    const queries = db.clink.queries.map(entry => entry.query);
    assert.ok(queries.includes('((($i: $s $t)) (($i: $s $t)))'));
    assert.ok(queries.includes('() ((type: type type) (menu-item: type menu-item) (user: type user) (token: type token) (password: type password) (sequence: type sequence))'));
    assert.ok(queries.includes('() ((home: menu-item home))'));
    assert.ok(queries.includes('() ((home about))'));
    for (const query of queries) {
      assert.doesNotMatch(query, /\d/, `no addresses in ${query}`);
    }
  });

  it('passes --auto-create-missing-references only to create and update', async () => {
    const db = new MemoryLinkDB();
    const link = await db.createLink('a', 'b');
    await db.updateLink(link.id, 'a', 'c');
    await db.deleteLink(link.id);
    const flags = db.clink.queries.map(({ query, options }) => [query, Boolean(options.autoCreateMissingReferences)]);
    assert.deepEqual(flags.filter(([, flag]) => flag).map(([query]) => query), [
      '() ((a b))',
      `(((${link.id}: $s $t)) ((${link.id}: a c)))`
    ]);
    const strict = new MemoryLinkDB({ autoCreateMissingReferences: false });
    await assert.rejects(strict.createLink('a', 'b'), /does not exist/);
    assert.equal(strict.clink.queries[0].options.autoCreateMissingReferences, false);
  });

  it('turns the address of a named link into its name', async () => {
    const db = new MemoryLinkDB();
    const home = await db.createNamedLink('home', 'menu-item', 'home');
    const homeAddress = db.clink.names.get('home');
    const markerAddress = db.clink.names.get('menu-item');
    assert.deepEqual(await db.readLink(homeAddress), home);

    const relation = await db.createLink(homeAddress, 'settings');
    assert.deepEqual({ source: relation.source, target: relation.target }, { source: 'home', target: 'settings' });

    // (zz: <menu-item> <home>) would rename (home: menu-item home) to zz
    await assert.rejects(db.createNamedLink('zz', markerAddress, homeAddress), /the pair already belongs to \(home: menu-item home\)/);
    assert.deepEqual(await db.readLink('home'), home);

    assert.deepEqual(await db.updateLink(relation.id, homeAddress, homeAddress), { id: relation.id, source: 'home', target: 'home' });
  });

  it('only asks clink to update or delete links that exist', async () => {
    const db = new MemoryLinkDB();
    await db.createLink('a', 'b');
    const sent = db.clink.queries.length;
    await db.updateLink('missing', 'x', 'y');
    await db.deleteLink('missing');
    const later = db.clink.queries.slice(sent).map(entry => entry.query);
    assert.deepEqual(later, [
      '(((missing: $s $t)) ((missing: $s $t)))',
      '(((missing: $s $t)) ((missing: $s $t)))'
    ]);
  });

  it('resets the database with removeDatabase', async () => {
    const db = new MemoryLinkDB();
    await db.ensureTypes();
    await db.removeDatabase();
    assert.deepEqual(await db.readAllLinks(), []);
  });
});

describe('LinkDBService without clink', () => {
  it('rejects with an install hint when the clink executable is missing', async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-'));
    try {
      const db = new LinkDBService(path.join(dir, 'db.links'), { clinkPath: path.join(dir, 'no-such-clink') });
      await assert.rejects(db.readAllLinks(), /LinkDB not available: clink command not found/);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('loads its type markers when it is constructed', () => {
    const db = new LinkDBService(path.join(os.tmpdir(), 'unused.links'));
    assert.deepEqual(db.types.map(link => link.id), ['type', 'menu-item', 'user', 'token', 'password', 'sequence']);
    assert.throws(() => db.requireTypes(['menu-item', 'widget']), /missing type marker\(s\) widget/);
  });
});

describe('LinkDBService files (clink)', () => {
  itWithClink('keeps links and names in separate files and removes both', async () => {
    const database = temporaryDatabase('menu.links');
    try {
      const db = new LinkDBService(database.dbPath);
      await db.createInstance('menu-item', 'home');
      const [links, , names] = database.files();
      assert.ok(fs.existsSync(links));
      assert.equal(path.basename(names), 'menu.names.links');
      assert.ok(fs.existsSync(names));
      await db.removeDatabase();
      for (const file of database.files()) {
        assert.equal(fs.existsSync(file), false, `${file} removed`);
      }
      // A new database does not inherit the old names
      assert.deepEqual(await db.readAllLinks(), []);
    } finally {
      database.cleanup();
    }
  });

  itWithClink('reports clink errors with clink\'s message', async () => {
    const database = temporaryDatabase();
    try {
      const db = new LinkDBService(database.dbPath);
      await assert.rejects(db.executeQuery('((('), /LinkDB query failed: .*Parse error/);
    } finally {
      database.cleanup();
    }
  });
});
