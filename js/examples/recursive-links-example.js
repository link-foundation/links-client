#!/usr/bin/env node
/**
 * The RecursiveLinks API: nested arrays and objects as links.
 *
 * - Arrays with two elements are doublets `(source target)`.
 * - Longer arrays become explicit sequences, `(colors: sequence colors)`
 *   followed by `(colors.1: colors red)`, `(colors.2: colors.1 green)`, ...
 * - Strings are names and numbers are addresses.
 *
 * The notation helpers run without clink; storing needs clink 5.x and uses a
 * database in a temporary directory.
 */

import RecursiveLinks from '../src/api/recursive-links.js';
import { formatLink } from '../src/references.js';
import fs from 'fs';
import os from 'os';
import path from 'path';

async function main() {
  console.log('=== RecursiveLinks API Example ===\n');

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-recursive-'));
  const recursiveLinks = new RecursiveLinks(path.join(dir, 'recursive.links'));

  try {
    console.log('--- Links Notation ---');
    const nested = { colors: ['red', 'green', 'blue'], pair: ['red', 'blue'] };
    const notation = recursiveLinks.toLinksNotation(nested);
    console.log(`${JSON.stringify(nested)} -> ${notation}`);
    console.log(`${notation} -> ${JSON.stringify(recursiveLinks.parseLinksNotation(notation))}`);
    // Unquoted digits are addresses; quoted ones are names
    console.log(`(('1': 1 2)) -> ${JSON.stringify(recursiveLinks.parseLinksNotation("(('1': 1 2))"))}`);

    console.log('\n--- Storing Nested Objects ---');
    console.log('Created:', await recursiveLinks.createFromNestedObject(nested));
    console.log('colors holds', await recursiveLinks.readSequence('colors'));

    console.log('\n--- Storing Nested Arrays ---');
    // The inner doublet is created first; the outer one refers to its address
    console.log('Created:', await recursiveLinks.createFromNestedArray([['red', 'green'], [['red', 'green'], 'blue']]));

    console.log('\n--- Reading Cycles ---');
    // A self-loop and a two-cycle are legal data and read back without looping
    const links = recursiveLinks.getLinks();
    await links.create(['loop', 'loop', 'loop']);
    await links.create(['ping', 'pong', 'red']);
    await links.update(['pong'], ['ping', 'blue']);
    console.log('loop ->', JSON.stringify(await recursiveLinks.readAsNested('loop')));
    console.log('ping ->', JSON.stringify(await recursiveLinks.readAsNested('ping')));
    console.log('colors ->', JSON.stringify(await recursiveLinks.readAsNested('colors')));

    console.log('\n--- Stored Links ---');
    console.log((await recursiveLinks.db.readAllLinks()).map(formatLink).join('\n'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }

  console.log('\n=== Example Complete ===');
}

main().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
