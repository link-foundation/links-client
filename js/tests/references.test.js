// Unit tests for name-first references, type markers and the checks that
// stop clink from silently renaming or redefining links (issue #28).
import { describe, it } from 'test-anywhere';
import assert from 'node:assert/strict';
import fs from 'fs';
import os from 'os';
import path from 'path';
import {
  formatLink,
  formatReference,
  isAddress,
  isReference,
  parseChanges,
  parseLinks
} from '../src/references.js';
import { DEFAULT_TYPES_PATH, loadTypes, parseTypes, requireTypes } from '../src/types.js';
import { checkNamedLinks, contentName, databaseFiles } from '../src/services/link-db-service.js';

describe('references', () => {
  it('treats non-negative safe integers as addresses and everything else as names', () => {
    assert.equal(isAddress(0), true);
    assert.equal(isAddress(7), true);
    assert.equal(isAddress('7'), false);
    assert.equal(isAddress(-1), false);
    assert.equal(isAddress(1.5), false);
    assert.equal(isReference('menu-item'), true);
    assert.equal(isReference(''), false);
    assert.equal(isReference(null), false);
  });

  it('quotes names made of digits so they are never read back as addresses', () => {
    assert.equal(formatReference(2), '2');
    assert.equal(formatReference('2'), "'2'");
    assert.equal(formatReference('menu-item'), 'menu-item');
    assert.equal(formatReference('a b'), "'a b'");
    assert.equal(formatReference('Главное'), 'Главное');
  });

  it('quotes the name * so clink never reads it as "any link"', () => {
    assert.equal(formatReference('*'), "'*'");
    assert.equal(formatReference('a*'), 'a*');
    assert.equal(parseLinks(`(${formatReference('*')}: user ${formatReference('*')})`)[0].id, '*');
  });

  it('rejects names that clink would read back as variables', () => {
    assert.throws(() => formatReference('$any'), /must not start with "\$"/);
    assert.throws(() => formatReference(''), /Invalid link reference/);
  });

  it('parses clink output with links-notation instead of a digits-only regex', () => {
    const odd = { id: 'a b', source: "it's", target: 'Главное' };
    const links = parseLinks([
      '(type: type type)',
      '(menu-item: type menu-item)',
      "('2': x y)",
      '(5: x z)',
      formatLink(odd)
    ].join('\n'));
    assert.deepEqual(links, [
      { id: 'type', source: 'type', target: 'type' },
      { id: 'menu-item', source: 'type', target: 'menu-item' },
      { id: '2', source: 'x', target: 'y' },
      { id: 5, source: 'x', target: 'z' },
      odd
    ]);
  });

  it('parses change records of creations, matches, updates and deletions', () => {
    const changes = parseChanges([
      '() ((home: menu-item home))',
      '((home: menu-item home)) ((home: menu-item home))',
      '((6: 5 home)) ()',
      'not links notation ((('
    ].join('\n'));
    assert.deepEqual(changes, [
      { before: null, after: { id: 'home', source: 'menu-item', target: 'home' } },
      {
        before: { id: 'home', source: 'menu-item', target: 'home' },
        after: { id: 'home', source: 'menu-item', target: 'home' }
      },
      { before: { id: 6, source: 5, target: 'home' }, after: null }
    ]);
  });

  it('formats links back to links notation', () => {
    assert.equal(formatLink({ id: '2', source: 1, target: 'a b' }), "('2': 1 'a b')");
  });

  it('derives stable content names and lists the files of a database', () => {
    assert.equal(contentName('menu-item', { label: 'Home' }), contentName('menu-item', { label: 'Home' }));
    assert.match(contentName('menu-item', { label: 'Home' }), /^menu-item-[0-9a-f]{12}$/);
    assert.deepEqual(databaseFiles(path.join('data', 'auth.links')), [
      path.join('data', 'auth.links'),
      path.join('data', 'auth.links.lock'),
      path.join('data', 'auth.names.links')
    ]);
  });

  it('derives the same content names as the Python and Rust clients', () => {
    // python/tests/test_js_json.py and the Rust tests check the same names
    const vectors = [
      [{ label: 'Home', to: '/' }, 'menu-item-d6f506b022f3'],
      [{ label: 'x', 1: 'y' }, 'menu-item-aa1e96a3e9e6'],
      [{ label: 'x', order: 1.0 }, 'menu-item-c5fc2d52db8f'],
      [{ 10: 1, 2: 2, '02': 3, a: 4, 4294967295: 5, 4294967294: 6 }, 'menu-item-6581b089ae24'],
      [
        { n: 1e-7, m: 1e21, k: 123.456, z: -0, big: 2 ** 60, small: 5e-324, half: 0.5, e20: 1e20 },
        'menu-item-2dce9cd1de18'
      ],
      [{ s: 'it\'s "q" \n\t\u0001\u007f Главное 😀 \\' }, 'menu-item-78b59864a873'],
      [
        { label: 'Group', items: [], nested: { b: [1, 2.5, null, true, false], a: {} } },
        'menu-item-c322a5b906cc'
      ]
    ];
    for (const [content, name] of vectors) {
      assert.equal(contentName('menu-item', content), name);
    }
  });
});

describe('type markers', () => {
  it('loads the packaged markers from types.lino in the bootstrap style', () => {
    const types = loadTypes();
    assert.deepEqual(types[0], { id: 'type', source: 'type', target: 'type' });
    for (const name of ['menu-item', 'user', 'token', 'password', 'sequence']) {
      assert.deepEqual(types.find(link => link.id === name), { id: name, source: 'type', target: name });
    }
    assert.equal(path.basename(DEFAULT_TYPES_PATH), 'types.lino');
  });

  it('loads markers from another file', () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-types-'));
    try {
      const file = path.join(dir, 'types.lino');
      fs.writeFileSync(file, 'type: type type\n\nwidget: type widget\n');
      assert.deepEqual(loadTypes(file).map(link => link.id), ['type', 'widget']);
      assert.throws(() => requireTypes(loadTypes(file), ['menu-item'], file), /missing type marker\(s\) menu-item/);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('rejects entries that are not named doublets', () => {
    assert.throws(() => parseTypes('type type\n'), /must be a doublet/);
    assert.throws(() => parseTypes('a: b c d\n'), /must be a doublet/);
    assert.throws(() => parseTypes('$x: type $x\n'), /must not start with/);
  });
});

describe('checkNamedLinks', () => {
  const existing = [
    { id: 'type', source: 'type', target: 'type' },
    { id: 'menu-item', source: 'type', target: 'menu-item' },
    { id: 7, source: 'home', target: 'settings' }
  ];

  it('returns the named links that already exist with the same pair', () => {
    assert.deepEqual(
      checkNamedLinks([{ id: 'menu-item', source: 'type', target: 'menu-item' }, { id: 'user', source: 'type', target: 'user' }], existing),
      [existing[1]]
    );
  });

  it('refuses a name that is in use with another pair (clink would redefine it)', () => {
    assert.throws(
      () => checkNamedLinks([{ id: 'menu-item', source: 'type', target: 'user' }], existing),
      /Link name menu-item is already used by \(menu-item: type menu-item\)/
    );
  });

  it('refuses a pair that belongs to another link (clink would rename it)', () => {
    assert.throws(
      () => checkNamedLinks([{ id: 'home-settings', source: 'home', target: 'settings' }], existing),
      /the pair already belongs to \(7: home settings\)/
    );
    assert.throws(
      () => checkNamedLinks([{ id: 'a', source: 'x', target: 'y' }, { id: 'b', source: 'x', target: 'y' }], existing),
      /the pair already belongs to \(a: x y\)/
    );
  });

  it('ignores anonymous links', () => {
    assert.deepEqual(checkNamedLinks([{ source: 'home', target: 'settings' }], existing), []);
  });
});
