/**
 * clink behaviour behind LinkDBService's guards (issue #28).
 *
 * Each test runs the raw query with clink first, to show what clink does with
 * it, and then the LinkDBService call that guards against it on a database
 * with the same links. If a clink release changes one of these behaviours,
 * the raw half fails and points at the guard to revisit. The probes in
 * experiments/ record the same behaviours (experiments/evidence/README.md).
 *
 * Skipped when clink is not installed.
 */

import { describe } from 'test-anywhere';
import assert from 'node:assert/strict';
import { parseChanges, parseLinks } from '../src/references.js';
import { clink, itWithClink, LinkDBService, runClink, temporaryDatabase } from './support/clink.js';

const READ_ALL = '((($i: $s $t)) (($i: $s $t)))';
const AUTO = '--auto-create-missing-references';

/**
 * Two databases with the same seed: one for raw clink, one for the client.
 * @param {string} seed - Links to create first, in a create query
 */
async function withDatabases(seed, body) {
  const raw = temporaryDatabase('raw.links');
  const guarded = temporaryDatabase('client.links');
  try {
    if (seed) {
      runClink(raw.dbPath, `() (${seed})`, AUTO);
      runClink(guarded.dbPath, `() (${seed})`, AUTO);
    }
    const db = new LinkDBService(guarded.dbPath);
    await body({
      raw: (query, ...flags) => runClink(raw.dbPath, query, ...flags),
      rawLinks: () => parseLinks(runClink(raw.dbPath, READ_ALL, '--after')),
      db
    });
  } finally {
    raw.cleanup();
    guarded.cleanup();
  }
}

const MENU = '(type: type type) (menu-item: type menu-item) (home: menu-item home)';

describe(`clink ${clink.available ? clink.version : '(not installed)'} behind the client's guards`, () => {
  itWithClink('treats 0 as NULL: it matches nothing and cannot be stored', () => withDatabases(MENU, async ({ raw, db }) => {
    assert.equal(raw('(((0: $s $t)) ((0: $s $t)))', '--changes'), '');
    assert.throws(() => raw('() ((home 0))', '--changes', AUTO), /unsupported link address 0/);

    assert.equal(await db.readLink(0), null);
    await assert.rejects(db.createLink('home', 0), /target 0 is NULL/);
    assert.equal((await db.readAllLinks()).length, 3);
  }));

  itWithClink('matches every link for a name that does not exist in the index position', () => withDatabases(MENU, async ({ raw, db }) => {
    const matches = parseChanges(raw('(((missing: $s $t)) ((missing: $s $t)))', '--changes'));
    assert.deepEqual(matches.map(change => change.after.id), ['type', 'menu-item', 'home']);

    assert.equal(await db.readLink('missing'), null);
    assert.equal(await db.deleteLink('missing'), false);
    assert.equal(await db.updateLink('missing', 'home', 'home'), null);
    assert.deepEqual((await db.readAllLinks()).map(link => link.id), ['type', 'menu-item', 'home']);
  }));

  itWithClink('turns addresses that do not exist into points or into the new address', () => withDatabases(null, async ({ raw, rawLinks, db }) => {
    assert.deepEqual(parseChanges(raw('() ((5 6))', '--changes', AUTO)).map(change => change.after), [
      { id: 1, source: 5, target: 6 },
      { id: 5, source: 5, target: 5 },
      { id: 6, source: 6, target: 6 }
    ]);
    assert.throws(() => raw('() ((7 8))', '--changes'), /non-existent link '7'/);
    assert.equal(rawLinks().length, 3);

    await assert.rejects(db.createLink(5, 6), /Address 5 does not exist/);
    await assert.rejects(db.createNamedLink('x', 'menu', 9), /Address 9 does not exist/);
    assert.deepEqual(await db.readAllLinks(), []);
  }));

  itWithClink('renames the point it creates for a missing reference of (n: r r)', () => withDatabases(null, async ({ raw, rawLinks, db }) => {
    raw('() ((b: a a))', '--changes', AUTO);
    assert.deepEqual(rawLinks(), [{ id: 'b', source: 'b', target: 'b' }]);

    await assert.rejects(db.createNamedLink('b', 'a', 'a'), /a is not stored yet/);
    assert.deepEqual(await db.readAllLinks(), []);
    // Once a is stored (and is not the point that owns (a a)), (b: a a) is stored as written
    await db.createLinks([{ id: 'x', source: 'x', target: 'x' }, { id: 'a', source: 'x', target: 'a' }]);
    assert.deepEqual(await db.createNamedLink('b', 'a', 'a'), { id: 'b', source: 'a', target: 'a' });
  }));

  itWithClink('renames the link that owns a pair when a new name is given to it', () => withDatabases('(x: x x) (y: y y) (a: x y)', async ({ raw, rawLinks, db }) => {
    raw('() ((b: x y))', '--changes', AUTO);
    assert.deepEqual(rawLinks().map(link => link.id), ['x', 'y', 'b']);

    await assert.rejects(db.createNamedLink('b', 'x', 'y'), /the pair already belongs to \(a: x y\)/);
    assert.deepEqual((await db.readAllLinks()).map(link => link.id), ['x', 'y', 'a']);
  }));

  itWithClink('stores self-loops and two-cycles and deletes a cycle from one end', () => withDatabases('(loop: loop loop) (a: b a) (b: a b)', async ({ rawLinks, db }) => {
    assert.deepEqual(rawLinks(), [
      { id: 'loop', source: 'loop', target: 'loop' },
      { id: 'a', source: 'b', target: 'a' },
      { id: 'b', source: 'a', target: 'b' }
    ]);

    assert.equal(await db.deleteLink('a'), true);
    assert.deepEqual(await db.readAllLinks(), [{ id: 'loop', source: 'loop', target: 'loop' }]);
    assert.equal(await db.deleteLink('loop'), true);
    assert.deepEqual(await db.readAllLinks(), []);
  }));
});
