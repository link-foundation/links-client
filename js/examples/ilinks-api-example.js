#!/usr/bin/env node
/**
 * The ILinks flat API with name-first references.
 *
 * Restrictions are `[id]`, `[source, target]` or `[id, source, target]`;
 * `Any` is a variable (`$any`) that matches every reference, and `Null` is
 * address 0, which clink reads as "no link".
 *
 * Needs clink 5.x. The database lives in a temporary directory.
 */

import ILinks from '../src/api/ilinks.js';
import { formatLink } from '../src/references.js';
import fs from 'fs';
import os from 'os';
import path from 'path';

async function main() {
  console.log('=== ILinks Flat API Example ===\n');

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-ilinks-'));
  const links = new ILinks(path.join(dir, 'ilinks.links'));
  const { Any, Null, Continue, Break } = links.getConstants();
  console.log('Constants:', { Any, Null });

  try {
    console.log('\n--- Creating Links ---');
    // A name in the id position creates a named link; points refer to themselves
    for (const name of ['alice', 'bob', 'carol']) {
      console.log(`Created ${await links.create([name, name, name])}`);
    }
    // Without an id clink assigns an address
    const knows = await links.create(['alice', 'bob']);
    console.log(`Created (alice bob) at address ${knows}`);
    console.log(`Created (bob alice) at address ${await links.create(['bob', 'alice'])}`);

    console.log('\n--- Counting Links ---');
    console.log(`All links: ${await links.count()}`);
    console.log(`Links from alice: ${await links.count(['alice', Any])}`);
    console.log(`Links with Null: ${await links.count([Null])}`);

    console.log('\n--- Iterating Through Links ---');
    let seen = 0;
    await links.each([Any, Any, Any], link => {
      console.log(`  ${formatLink(link)}`);
      return ++seen >= 4 ? Break : Continue;
    });

    console.log('\n--- Updating Link ---');
    await links.update([knows], [Any, 'alice', 'carol'], change => {
      console.log(`${formatLink(change.before)} -> ${formatLink(change.after)}`);
    });
    // update keeps the id; a different name in the id position is refused
    await links.update([knows], ['renamed', 'alice', 'carol']).catch(error => {
      console.log(`Refused: ${error.message}`);
    });

    console.log('\n--- Deleting Link ---');
    // Deleting bob also deletes (bob alice), which refers to it
    await links.delete(['bob'], change => console.log(`Deleted ${formatLink(change.before)}`));
    const left = [];
    await links.each(null, link => { left.push(formatLink(link)); return Continue; });
    console.log(`Left: ${left.join(' ')}`);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }

  console.log('\n=== Example Complete ===');
}

main().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
