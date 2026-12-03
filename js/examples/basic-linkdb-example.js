#!/usr/bin/env node
/**
 * Basic LinkDB operations with name-first references.
 *
 * This example shows how to:
 * - Load the type markers from types.lino into a database
 * - Create named instances such as `(home: menu-item home)`
 * - Create anonymous relations between names, including a self-loop
 * - Read, update and delete links (deletes cascade in clink)
 *
 * Needs clink 5.x (dotnet tool install --global clink). The database lives in
 * a temporary directory that is removed at the end.
 */

import LinkDBService from '../src/services/link-db-service.js';
import { formatLink } from '../src/references.js';
import fs from 'fs';
import os from 'os';
import path from 'path';

const show = links => links.map(formatLink).join(' ');

async function main() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-example-'));
  const linkdb = new LinkDBService(path.join(dir, 'example.links'));

  console.log('=== Basic LinkDB Example ===\n');

  try {
    // Type markers come from types.lino: (type: type type), (menu-item: type menu-item), ...
    console.log('1. Loading the type markers...');
    const markers = await linkdb.ensureTypes();
    console.log(`   ${show(markers)}\n`);

    // Instances of a marker are named links (name: type name)
    console.log('2. Creating two menu items...');
    const home = await linkdb.createInstance('menu-item', 'home');
    const about = await linkdb.createInstance('menu-item', 'about');
    console.log(`   ${show([home, about])}\n`);

    // Anonymous links get an address from clink; their references stay names
    console.log('3. Placing about under home, and home under itself (a self-loop is legal data)...');
    const placement = await linkdb.createLink('about', 'home');
    const loop = await linkdb.createLink('home', 'home');
    console.log(`   ${show([placement, loop])}\n`);

    console.log('4. Finding the links that point at home...');
    console.log(`   ${show(await linkdb.findLinks({ target: 'home' }))}\n`);

    console.log(`5. Turning link ${placement.id} around...`);
    const updated = await linkdb.updateLink(placement.id, 'home', 'about');
    console.log(`   ${formatLink(updated)}\n`);

    // clink would silently rename that link, so the client refuses the request
    console.log('6. Trying to give the pair (type menu-item) a second name...');
    await linkdb.createNamedLink('menu-item-2', 'type', 'menu-item').catch(error => {
      console.log(`   Refused: ${error.message}\n`);
    });

    // Deleting a link deletes every link that refers to it
    console.log('7. Deleting home...');
    await linkdb.deleteLink('home');
    console.log(`   Left: ${show(await linkdb.readAllLinks())}`);
  } catch (error) {
    console.error('Error:', error.message);
    process.exitCode = 1;
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

main();
