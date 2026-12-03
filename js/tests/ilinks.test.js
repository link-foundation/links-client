/**
 * ILinks tests (issue #28): the Platform.Data-style flat API over name-first
 * links. `Null` is address 0 ("no link") and `Any` is a clink variable.
 *
 * Most tests run against the clink emulator; the last suite repeats the main
 * flow against a real clink 5.x when it is installed.
 */

import { describe, it } from 'test-anywhere';
import assert from 'node:assert/strict';
import ILinks, { isVariable } from '../src/api/ilinks.js';
import { MemoryLinkDB } from './support/fake-clink.js';
import { itWithClink, temporaryDatabase } from './support/clink.js';

const memoryLinks = () => new ILinks(null, { linkDB: new MemoryLinkDB() });

describe('ILinks constants', () => {
  it('has Continue and Break, Null as address 0 and Any as a variable', () => {
    const { Continue, Break, Null, Any } = memoryLinks().getConstants();
    assert.equal(typeof Continue, 'symbol');
    assert.equal(typeof Break, 'symbol');
    assert.notEqual(Continue, Break);
    assert.equal(Null, 0);
    assert.equal(Any, '$any');
    assert.equal(isVariable(Any), true);
    assert.equal(isVariable('any'), false);
    assert.equal(isVariable(0), false);
  });
});

describe('ILinks on emulated clink', () => {
  it('creates anonymous links and returns their addresses', async () => {
    const links = memoryLinks();
    const { Any, Null } = links.constants;
    const first = await links.create(['home', 'settings']);
    assert.equal(typeof first, 'number');
    assert.equal(await links.create([Any, 'home', 'settings']), first, 'doublets are unique');
    assert.equal(await links.create([Null, 'home', 'settings']), first);
    assert.equal(await links.create([null, 'home', 'settings']), first);
    assert.notEqual(await links.create(['home', 'about']), first);
  });

  it('creates named links and returns their names', async () => {
    const links = memoryLinks();
    assert.equal(await links.create(['home', 'menu-item', 'home']), 'home');
    assert.equal(await links.create(['home', 'menu-item', 'home']), 'home');
    assert.equal(await links.count(['home']), 1);
  });

  it('refuses an address as the id and address 0 as a reference', async () => {
    const links = memoryLinks();
    await assert.rejects(links.create([7, 'a', 'b']), /use a name instead of address 7/);
    await assert.rejects(links.create(['a', links.constants.Null]), /NULL/);
    await assert.rejects(links.create(['a']), /Substitution must contain at least \[source, target\]/);
    await assert.rejects(links.create(null), /Substitution must contain at least/);
  });

  it('calls the create handler with the new link', async () => {
    const links = memoryLinks();
    const changes = [];
    const id = await links.create(['home', 'menu-item', 'home'], change => { changes.push(change); });
    assert.equal(id, 'home');
    assert.deepEqual(changes, [{ before: null, after: { id: 'home', source: 'menu-item', target: 'home' } }]);
  });

  it('counts with names, addresses and variables; Null matches nothing', async () => {
    const links = memoryLinks();
    const { Any, Null } = links.constants;
    await links.create(['home', 'menu-item', 'home']);
    await links.create(['about', 'menu-item', 'about']);
    const relation = await links.create(['about', 'home']);
    // home, about, the point menu-item and the relation
    assert.equal(await links.count(), 4);
    assert.equal(await links.count(null), 4);
    assert.equal(await links.count([Any]), 4);
    // menu-item was missing, so it was created as the point (menu-item: menu-item menu-item)
    assert.equal(await links.count(['menu-item', Any]), 3);
    assert.equal(await links.count([Any, 'menu-item', Any]), 3);
    assert.equal(await links.count([Any, 'menu-item', 'home']), 1);
    assert.equal(await links.count(['about', 'home']), 1);
    assert.equal(await links.count([relation]), 1);
    assert.equal(await links.count(['missing']), 0);
    assert.equal(await links.count([Null]), 0);
    assert.equal(await links.count([Null, Any]), 0);
    // Variables with other names match too
    assert.equal(await links.count(['$s', '$s']), 4);
    await assert.rejects(links.count([{}]), /Restriction elements must be names, addresses or variables/);
  });

  it('iterates matching links and stops on Break', async () => {
    const links = memoryLinks();
    const { Any, Break, Continue } = links.constants;
    for (const name of ['a', 'b', 'c']) await links.create([name, 'item', name]);
    const seen = [];
    assert.equal(await links.each(['item', Any], link => { seen.push(link.id); }), Continue);
    // a, b, c and the point (item: item item)
    assert.deepEqual(seen.sort(), ['a', 'b', 'c', 'item']);
    const first = [];
    assert.equal(await links.each(['item', Any], link => { first.push(link.id); return Break; }), Break);
    assert.equal(first.length, 1);
    assert.equal(await links.each(['item', Any]), Continue);
  });

  it('updates the first matching link and reports the change', async () => {
    const links = memoryLinks();
    const { Any } = links.constants;
    const id = await links.create(['p', 'q']);
    const changes = [];
    assert.equal(await links.update([id], ['p', 'r'], change => { changes.push(change); }), id);
    assert.deepEqual(changes, [{ before: { id, source: 'p', target: 'q' }, after: { id, source: 'p', target: 'r' } }]);
    assert.equal(await links.update(['p', 'r'], [Any, 'p', 's']), id);
    assert.equal(await links.update([id], [id, 'p', 't']), id);
    assert.equal(await links.count([id, 'p', 't']), 1);
  });

  it('reports the surviving link when an update merges two links', async () => {
    const links = memoryLinks();
    const kept = await links.create(['x', 'y']);
    const merged = await links.create(['x', 'z']);
    assert.equal(await links.update([merged], ['x', 'y']), kept);
    assert.equal(await links.count([merged]), 0);
  });

  it('refuses updates without a restriction, a match or a valid substitution', async () => {
    const links = memoryLinks();
    const id = await links.create(['a', 'b']);
    await assert.rejects(links.update(null, ['a', 'c']), /Restriction required for update/);
    await assert.rejects(links.update([], ['a', 'c']), /Restriction required for update/);
    await assert.rejects(links.update([id], ['a']), /Substitution must contain at least/);
    await assert.rejects(links.update(['missing'], ['a', 'c']), /No links found matching restriction/);
    await assert.rejects(links.update([id], ['renamed', 'a', 'c']), /Cannot rename/);
    await assert.rejects(links.update([id], ['m', 'm']), /m does not exist, so clink would create the point/);
    assert.equal(await links.count([id, 'a', 'b']), 1);
  });

  it('deletes the first matching link and the links that refer to it', async () => {
    const links = memoryLinks();
    await links.create(['home', 'menu-item', 'home']);
    const relation = await links.create(['settings', 'home']);
    const changes = [];
    assert.equal(await links.delete(['home'], change => { changes.push(change); }), 'home');
    assert.deepEqual(changes, [{ before: { id: 'home', source: 'menu-item', target: 'home' }, after: null }]);
    assert.equal(await links.count([relation]), 0);
    assert.equal(await links.count(['settings']), 1);
  });

  it('refuses deletes without a restriction or a match', async () => {
    const links = memoryLinks();
    await links.create(['a', 'b']);
    await assert.rejects(links.delete(null), /Restriction required for delete/);
    await assert.rejects(links.delete(['missing']), /No links found matching restriction/);
    await assert.rejects(links.delete([links.constants.Null]), /No links found matching restriction/);
    assert.equal(await links.count(), 3);
  });

  it('deletes self-loops and two-cycles', async () => {
    const links = memoryLinks();
    const { Any } = links.constants;
    await links.db.createLinks([
      { id: 'a', source: 'b', target: 'x' },
      { id: 'b', source: 'a', target: 'x' },
      { id: 'loop', source: 'loop', target: 'x' }
    ]);
    assert.equal(await links.delete(['loop', 'loop', Any]), 'loop');
    assert.equal(await links.delete(['b', Any]), 'a');
    assert.deepEqual((await links.db.readAllLinks()).map(link => link.id), ['x']);
  });
});

describe('ILinks on clink', () => {
  itWithClink('creates, counts, updates and deletes named and anonymous links', async () => {
    const database = temporaryDatabase();
    try {
      const links = new ILinks(database.dbPath);
      const { Any, Null } = links.constants;
      assert.equal(await links.create(['home', 'menu-item', 'home']), 'home');
      const relation = await links.create(['settings', 'home']);
      assert.equal(typeof relation, 'number');
      assert.equal(await links.count([Any, 'menu-item', 'home']), 1);
      assert.equal(await links.count(['menu-item', 'menu-item']), 1, 'the auto-created point');
      assert.equal(await links.count([Null]), 0);
      assert.equal(await links.update([relation], ['settings', 'about']), relation);
      assert.equal(await links.count(['settings', 'about']), 1);
      assert.equal(await links.delete(['home']), 'home');
      assert.equal(await links.count(['home']), 0);
      // settings, about, menu-item and the updated relation (it no longer refers to home)
      assert.equal(await links.count(), 4);
    } finally {
      database.cleanup();
    }
  });
});
