/**
 * Basic clink usage the client is built on (issue #28): name-first queries
 * and output read with the links-notation parser instead of a `\d+` regex.
 *
 * The first suite parses output recorded from clink 5.6.0 and always runs;
 * the second runs the same queries against a real clink in a temporary
 * database and is skipped when clink is not installed.
 */

import { describe, it } from 'test-anywhere';
import assert from 'node:assert/strict';
import fs from 'fs';
import { parseChanges, parseLinks } from '../src/references.js';
import { itWithClink, runClink, temporaryDatabase } from './support/clink.js';

const READ_ALL = '((($i: $s $t)) (($i: $s $t)))';

/** Output of clink 5.6.0 for the queries below, recorded in a fresh database. */
const recorded = {
  create: '() ((type: type type))\n() ((menu-item: type menu-item))\n() ((item42: menu-item item42))\n() ((home: menu-item home))',
  relation: '() ((5: item42 home))',
  children: '((home: menu-item home)) ((home: menu-item home))\n((5: item42 home)) ((5: item42 home))',
  all: '(type: type type)\n(menu-item: type menu-item)\n(item42: menu-item item42)\n(home: menu-item home)\n(5: item42 home)\n(6: home home)',
  update: '((5: item42 home)) ((5: home item42))',
  // Deleted links are printed by address: their names are gone by then
  delete: '((3: menu-item 3)) ()\n((5: home 3)) ()'
};

describe('clink output', () => {
  it('reads named and anonymous links with the links-notation parser', () => {
    assert.deepEqual(parseChanges(recorded.create).map(change => change.after), [
      { id: 'type', source: 'type', target: 'type' },
      { id: 'menu-item', source: 'type', target: 'menu-item' },
      { id: 'item42', source: 'menu-item', target: 'item42' },
      { id: 'home', source: 'menu-item', target: 'home' }
    ]);
    assert.deepEqual(parseChanges(recorded.relation), [
      { before: null, after: { id: 5, source: 'item42', target: 'home' } }
    ]);
    assert.deepEqual(parseLinks(recorded.all).map(link => link.id), ['type', 'menu-item', 'item42', 'home', 5, 6]);
    assert.deepEqual(parseLinks(recorded.all)[5], { id: 6, source: 'home', target: 'home' });
  });

  it('reads matches, updates and deletions as change records', () => {
    assert.deepEqual(parseChanges(recorded.children).map(change => change.after.id), ['home', 5]);
    assert.deepEqual(parseChanges(recorded.update), [{
      before: { id: 5, source: 'item42', target: 'home' },
      after: { id: 5, source: 'home', target: 'item42' }
    }]);
    assert.deepEqual(parseChanges(recorded.delete), [
      { before: { id: 3, source: 'menu-item', target: 3 }, after: null },
      { before: { id: 5, source: 'home', target: 3 }, after: null }
    ]);
  });
});

describe('clink basics', () => {
  itWithClink('creates, reads, updates and deletes links by name', () => {
    const { dbPath, files, cleanup } = temporaryDatabase('basic.links');
    try {
      // Names with digits survive (clink 2.2.2 rewrote them)
      const created = runClink(dbPath, '() ((type: type type) (menu-item: type menu-item) (item42: menu-item item42) (home: menu-item home))', '--changes');
      assert.doesNotMatch(created, /,/);
      assert.deepEqual(parseChanges(created).map(change => change.after.id), ['type', 'menu-item', 'item42', 'home']);
      // Names are kept next to the links file, in basic.names.links
      const [links, , names] = files();
      assert.ok(fs.existsSync(links) && fs.existsSync(names));

      // An anonymous relation gets the next address
      const [relation] = parseChanges(runClink(dbPath, '() ((item42 home))', '--changes'));
      assert.equal(typeof relation.after.id, 'number');
      assert.deepEqual([relation.after.source, relation.after.target], ['item42', 'home']);
      const address = relation.after.id;

      // A restriction by target finds the links that point at home
      const children = parseChanges(runClink(dbPath, '((($i: $s home)) (($i: $s home)))', '--changes'));
      assert.deepEqual(children.map(change => change.after.id), ['home', address]);

      // A self-loop is legal data
      const [loop] = parseChanges(runClink(dbPath, '() ((home home))', '--changes'));
      assert.deepEqual([loop.after.source, loop.after.target], ['home', 'home']);

      const [update] = parseChanges(runClink(dbPath, `(((${address}: item42 home)) ((${address}: home item42)))`, '--changes'));
      assert.deepEqual(update.after, { id: address, source: 'home', target: 'item42' });

      // Deleting a link deletes the links that refer to it
      runClink(dbPath, '(((item42: $s $t)) ())', '--changes');
      assert.deepEqual(parseLinks(runClink(dbPath, READ_ALL, '--after')), [
        { id: 'type', source: 'type', target: 'type' },
        { id: 'menu-item', source: 'type', target: 'menu-item' },
        { id: 'home', source: 'menu-item', target: 'home' },
        { id: loop.after.id, source: 'home', target: 'home' }
      ]);
      runClink(dbPath, '(((home: $s $t)) ())', '--changes');
      assert.deepEqual(parseLinks(runClink(dbPath, READ_ALL, '--after')).map(link => link.id), ['type', 'menu-item']);
    } finally {
      cleanup();
    }
  });
});
