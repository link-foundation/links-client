/**
 * RecursiveLinks tests (issue #28): nested arrays and objects stored as
 * name-first links. Two-element arrays are doublets, longer arrays are
 * explicit sequences `(S: sequence S) (S.1: S e1) (S.2: S.1 e2) ...`, and
 * reads terminate on self-referential and cyclic links.
 *
 * Most tests run against the clink emulator; the last suite repeats the main
 * flow against a real clink 5.x when it is installed.
 */

import { describe, it } from 'test-anywhere';
import assert from 'node:assert/strict';
import RecursiveLinks, { SEQUENCE_TYPE, sequenceElementName } from '../src/api/recursive-links.js';
import { MemoryLinkDB } from './support/fake-clink.js';
import { itWithClink, temporaryDatabase } from './support/clink.js';
import { contentName } from '../src/services/link-db-service.js';

const memoryLinks = () => new RecursiveLinks(null, { linkDB: new MemoryLinkDB() });

describe('RecursiveLinks notation', () => {
  const recursive = memoryLinks();

  it('writes nested arrays with numbers as addresses and strings as names', () => {
    assert.equal(recursive.toLinksNotation([[1, 2], [3, 4]]), '((1 2) (3 4))');
    assert.equal(recursive.toLinksNotation([['home', 'settings']]), '((home settings))');
    assert.equal(recursive.toLinksNotation([[['a', 'b'], 'c']]), '(((a b) c))');
    // Names made of digits are quoted so they are not read back as addresses
    assert.equal(recursive.toLinksNotation([['42', 42]]), "(('42' 42))");
    assert.equal(recursive.toLinksNotation([['a b', "it's"]]), '((\'a b\' "it\'s"))');
  });

  it('writes nested objects as named links', () => {
    assert.equal(recursive.toLinksNotation({ 1: [1, { 2: [5, 6] }, 3, 4] }), "(('1': 1 ('2': 5 6) 3 4))");
    assert.equal(recursive.toLinksNotation({ colors: ['red', 'green'] }), '((colors: red green))');
  });

  it('refuses structures that contain themselves', () => {
    const array = ['a'];
    array.push(array);
    assert.throws(() => recursive.toLinksNotation([array]), /contains itself/);
    const object = { a: ['x'] };
    object.a.push(object);
    assert.throws(() => recursive.toLinksNotation(object), /contains itself/);
  });

  it('parses links notation with the links-notation parser', () => {
    assert.deepEqual(recursive.parseLinksNotation('((1 2) (3 4))'), [[1, 2], [3, 4]]);
    assert.deepEqual(recursive.parseLinksNotation('(5 6)'), [5, 6]);
    assert.deepEqual(recursive.parseLinksNotation('(1 2 3)'), [1, 2, 3]);
    assert.deepEqual(recursive.parseLinksNotation('(home settings)'), ['home', 'settings']);
    assert.deepEqual(recursive.parseLinksNotation("('42' 42)"), ['42', 42]);
    assert.deepEqual(recursive.parseLinksNotation('(a: b c)'), [{ a: ['b', 'c'] }]);
    assert.deepEqual(recursive.parseLinksNotation('(x (a: b c) y)'), ['x', { a: ['b', 'c'] }, 'y']);
  });

  it('round-trips nested arrays and objects', () => {
    for (const original of [
      [[1, 2], [3, 4]],
      [['home', ['a', 'b']], ['42', 7]],
      [['red', 'green', 'blue']]
    ]) {
      assert.deepEqual(recursive.parseLinksNotation(recursive.toLinksNotation(original)), original);
    }
    const notation = recursive.toLinksNotation({ outer: ['x', { inner: ['y', 'z'] }, 'w'] });
    assert.equal(notation, '((outer: x (inner: y z) w))');
    assert.deepEqual(recursive.parseLinksNotation(notation), [{ outer: ['x', { inner: ['y', 'z'] }, 'w'] }]);
  });
});

describe('RecursiveLinks on emulated clink', () => {
  it('shares the database with its ILinks instance', async () => {
    const recursive = memoryLinks();
    const links = recursive.getLinks();
    assert.equal(links.db, recursive.db);
    const before = await links.count();
    await recursive.createFromNestedArray([['a', 'b']]);
    assert.ok(await links.count() > before);
  });

  it('stores two-element arrays as doublets and returns their addresses', async () => {
    const recursive = memoryLinks();
    const [pair, nested] = await recursive.createFromNestedArray([['home', 'settings'], [['a', 'b'], 'c']]);
    assert.equal(typeof pair, 'number');
    assert.equal(typeof nested, 'number');
    assert.deepEqual(await recursive.readAsNested(pair), ['home', 'settings']);
    assert.deepEqual(await recursive.readAsNested(nested), [['a', 'b'], 'c']);
    // Addresses of stored links can be used as references
    const [again] = await recursive.createFromNestedArray([[pair, 'c']]);
    assert.deepEqual(await recursive.readAsNested(again), [['home', 'settings'], 'c']);
  });

  it('refuses addresses that do not exist instead of creating them', async () => {
    const recursive = memoryLinks();
    await assert.rejects(recursive.createFromNestedArray([[1, 2]]), /Address 1 does not exist/);
    assert.deepEqual(await recursive.db.readAllLinks(), []);
  });

  it('stores longer arrays as explicit sequences instead of anonymous chains', async () => {
    const recursive = memoryLinks();
    const [colors] = await recursive.createFromNestedArray([['red', 'green', 'blue']]);
    assert.equal(colors, contentName('seq', ['red', 'green', 'blue']));
    assert.deepEqual(await recursive.db.readLink(colors), { id: colors, source: SEQUENCE_TYPE, target: colors });
    assert.deepEqual(await recursive.db.readLink(sequenceElementName(colors, 1)), { id: `${colors}.1`, source: colors, target: 'red' });
    assert.deepEqual(await recursive.db.readLink(sequenceElementName(colors, 2)), { id: `${colors}.2`, source: `${colors}.1`, target: 'green' });
    assert.deepEqual(await recursive.db.readLink(sequenceElementName(colors, 3)), { id: `${colors}.3`, source: `${colors}.2`, target: 'blue' });
    assert.deepEqual(await recursive.readSequence(colors), ['red', 'green', 'blue']);
    assert.deepEqual(await recursive.readAsNested(colors), ['red', 'green', 'blue']);
    // The same content gives the same sequence
    assert.deepEqual(await recursive.createFromNestedArray([['red', 'green', 'blue']]), [colors]);
    // A one-element array is a sequence too when it is nested
    const [single] = await recursive.createFromNestedArray([[['only'], 'x']]);
    assert.deepEqual(await recursive.readAsNested(single), [['only'], 'x']);
  });

  it('stores named doublets and sequences from nested objects', async () => {
    const recursive = memoryLinks();
    const names = await recursive.createFromNestedObject({
      pair: ['a', 'b'],
      outer: ['x', { inner: ['y', 'z'] }, 'w', 'v']
    });
    assert.deepEqual(names, { pair: 'pair', inner: 'inner', outer: 'outer' });
    assert.deepEqual(await recursive.db.readLink('pair'), { id: 'pair', source: 'a', target: 'b' });
    assert.deepEqual(await recursive.readSequence('outer'), ['x', 'inner', 'w', 'v']);
    assert.deepEqual(await recursive.readAsNested('outer'), ['x', ['y', 'z'], 'w', 'v']);
    // Names are not renamed or redefined
    await assert.rejects(recursive.createFromNestedObject({ pair: ['a', 'c'] }), /Link name pair is already used by \(pair: a b\)/);
    await assert.rejects(recursive.createSequence(['p', 'q', 'r'], 'outer'), /Sequence outer already holds \(x inner w v\)/);
    await assert.rejects(recursive.createSequence(['x', 'inner'], 'outer'), /Sequence outer already holds/);
    assert.equal(await recursive.createSequence(['x', 'inner', 'w', 'v'], 'outer'), 'outer');
    await assert.rejects(recursive.createSequence(['p', 'q', 'r'], 'pair'), /Link name pair is already used by \(pair: a b\)/);
  });

  it('refuses empty and one-element input', async () => {
    const recursive = memoryLinks();
    await assert.rejects(recursive.createFromNestedArray([['x']]), /at least 2 elements/);
    await assert.rejects(recursive.createFromNestedArray([[[], 'x']]), /Cannot create sequence from empty array/);
    await assert.rejects(recursive.createSequence([]), /Cannot create sequence from empty array/);
    await assert.rejects(recursive.createFromNestedArray([['x', null]]), /Elements must be names, addresses, arrays or objects/);
    await assert.rejects(recursive.createFromNestedArray([['x', 0]]), /NULL/);
  });

  it('refuses JavaScript input that contains itself', async () => {
    const recursive = memoryLinks();
    const array = ['x', 'y'];
    array.push(array);
    await assert.rejects(recursive.createFromNestedArray([array]), /contains itself; name the link and refer to the name instead/);
  });

  it('stores self-referential sequences by name', async () => {
    const recursive = memoryLinks();
    // A cycle is stored by naming the link and referring to the name
    assert.deepEqual(await recursive.createFromNestedObject({ loop: ['loop', 'a', 'b'] }), { loop: 'loop' });
    assert.deepEqual(await recursive.readSequence('loop'), ['loop', 'a', 'b']);
    assert.deepEqual(await recursive.readAsNested('loop'), ['loop', 'a', 'b']);
  });

  it('expands self-loops, two-cycles and points without looping', async () => {
    const recursive = memoryLinks();
    await recursive.db.createLinks([
      { id: 'a', source: 'b', target: 'x' },
      { id: 'b', source: 'a', target: 'x' },
      { id: 'loop', source: 'loop', target: 'x' },
      { id: 'self', source: 'self', target: 'self' }
    ]);
    assert.deepEqual(await recursive.readAsNested('loop'), ['loop', 'x']);
    assert.deepEqual(await recursive.readAsNested('a'), [['a', 'x'], 'x']);
    assert.deepEqual(await recursive.readAsNested('b'), [['b', 'x'], 'x']);
    // Points and unknown references stay references
    assert.equal(await recursive.readAsNested('self'), 'self');
    assert.equal(await recursive.readAsNested('x'), 'x');
    assert.equal(await recursive.readAsNested('unknown'), 'unknown');
    assert.equal(await recursive.readSequence('a'), null);
  });

  it('expands each link once, so shared structure is read in linear time', async () => {
    const recursive = memoryLinks();
    // (n1: a b) (n2: n1 n1) ... (n40: n39 n39) holds 2**39 copies of (a b) when expanded naively
    const chain = [{ id: 'n1', source: 'a', target: 'b' }];
    for (let k = 2; k <= 40; k++) chain.push({ id: `n${k}`, source: `n${k - 1}`, target: `n${k - 1}` });
    await recursive.db.createLinks(chain);
    const ab = ['a', 'b'];
    assert.deepEqual(await recursive.readAsNested('n3'), [[ab, ab], [ab, ab]]);
    const n3 = await recursive.readAsNested('n3');
    assert.equal(n3[0], n3[1], 'a repeat reuses the value expanded first');
    const bottom = (value) => {
      for (let k = 40; k > 1; k--) {
        assert.equal(value[0], value[1]);
        value = value[0];
      }
      return value;
    };
    assert.deepEqual(bottom(await recursive.readAsNested('n40')), ab);
    // The same chain with a cycle: n1 refers back to n40, which stays a reference inside its own expansion
    await recursive.db.updateLink('n1', 'n40', 'b');
    assert.deepEqual(bottom(await recursive.readAsNested('n40')), ['n40', 'b']);
  });

  it('stops reading a sequence whose elements do not follow each other', async () => {
    const recursive = memoryLinks();
    await recursive.db.createLinks([
      { id: 'S', source: SEQUENCE_TYPE, target: 'S' },
      { id: 'S.1', source: 'S', target: 'a' },
      { id: 'S.2', source: 'S', target: 'b' }
    ]);
    assert.deepEqual(await recursive.readSequence('S'), ['a']);
  });

  it('reads stored links as [source, target] pairs', async () => {
    const recursive = memoryLinks();
    const { Any } = recursive.getLinks().constants;
    await recursive.createFromNestedObject({ pair: ['a', 'b'], other: ['a', 'c'] });
    assert.deepEqual(await recursive.readAsNestedArray(['pair']), [['a', 'b']]);
    // pair, other and the point (a: a a)
    assert.deepEqual(await recursive.readAsNestedArray([Any, 'a', Any]), [['a', 'b'], ['a', 'a'], ['a', 'c']]);
    // pair, other and the points a, b and c
    assert.equal((await recursive.readAsNestedArray()).length, 5);
  });
});

describe('RecursiveLinks on clink', () => {
  itWithClink('stores doublets, sequences and cycles and reads them back', async () => {
    const database = temporaryDatabase();
    try {
      const recursive = new RecursiveLinks(database.dbPath);
      const [pair, colors] = await recursive.createFromNestedArray([[['a', 'b'], 'c'], ['red', 'green', 'blue']]);
      assert.equal(typeof pair, 'number');
      assert.deepEqual(await recursive.readAsNested(pair), [['a', 'b'], 'c']);
      assert.deepEqual(await recursive.readAsNested(colors), ['red', 'green', 'blue']);

      assert.deepEqual(await recursive.createFromNestedObject({ loop: ['loop', { inner: ['y', 'z'] }, 'w'] }), { inner: 'inner', loop: 'loop' });
      assert.deepEqual(await recursive.readAsNested('loop'), ['loop', ['y', 'z'], 'w']);

      await recursive.db.createLinks([
        { id: 'p', source: 'q', target: 'x' },
        { id: 'q', source: 'p', target: 'x' }
      ]);
      assert.deepEqual(await recursive.readAsNested('p'), [['p', 'x'], 'x']);
      await assert.rejects(recursive.createFromNestedArray([[pair + 1000, 'c']]), /does not exist/);
    } finally {
      database.cleanup();
    }
  });
});
