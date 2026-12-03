#!/usr/bin/env node
/**
 * MenuStorageService: menus as graphs of named items.
 *
 * Each item is `(menu-item-<hash>: menu-item menu-item-<hash>)` and
 * `(child parent)` places it under a parent. An item may have several
 * parents or be part of a cycle; reading and deleting follow each item once,
 * and an item listed again is marked with `&` here (`_ref: true`).
 *
 * Needs clink 5.x. The database and item files live in a temporary directory.
 */

import MenuStorageService from '../src/services/menu-storage-service.js';
import fs from 'fs';
import os from 'os';
import path from 'path';

/** Print items, marking items that were already listed above with `&`. */
function print(items, indent = '   ') {
  for (const item of items) {
    console.log(`${indent}- ${item._ref ? '&' : ''}${item.label}`);
    if (item.items) print(item.items, `${indent}  `);
  }
}

async function main() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-menu-'));
  const menuStorage = new MenuStorageService({
    dbPath: path.join(dir, 'menu.links'),
    dataDir: path.join(dir, 'menu-items')
  });

  console.log('=== MenuStorageService Example ===\n');

  try {
    const menu = [
      {
        label: 'Dashboard',
        icon: 'pi pi-home',
        to: '/dashboard',
        items: [
          { label: 'Analytics', icon: 'pi pi-chart-bar', to: '/dashboard/analytics' },
          { label: 'Reports', icon: 'pi pi-file', to: '/dashboard/reports' }
        ]
      },
      {
        label: 'Settings',
        icon: 'pi pi-cog',
        to: '/settings',
        items: [{ label: 'Profile', icon: 'pi pi-user', to: '/settings/profile' }]
      }
    ];

    console.log('1. Storing the menu...');
    const [dashboard, settings] = await menuStorage.storeMenuStructure(menu);
    console.log(`   Root items: ${dashboard}, ${settings}\n`);

    // An item may have several parents, and menus may contain cycles
    console.log('2. Adding Reports under Settings, and Settings under its own child Profile...');
    const [, reports] = menu[0].items;
    const [profile] = menu[1].items;
    await menuStorage.storeMenuItem(reports, settings);
    await menuStorage.storeMenuItem({ label: 'Settings', icon: 'pi pi-cog', to: '/settings' },
      menuStorage.generateItemId(profile));
    console.log('   Reports has two parents; Settings -> Profile -> Settings is a cycle\n');

    console.log('3. Reading the menu back...');
    print(await menuStorage.getMenuStructure());
    console.log();

    console.log('4. Statistics:', await menuStorage.getStatistics());

    // Deleting follows the cycle once and removes everything below Settings
    console.log('\n5. Deleting Settings (Profile and Reports are below it)...');
    await menuStorage.deleteMenuItem(settings);
    print(await menuStorage.getMenuStructure());

    console.log('\nExample completed successfully!');
  } catch (error) {
    console.error('Error:', error.message);
    process.exitCode = 1;
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

main();
