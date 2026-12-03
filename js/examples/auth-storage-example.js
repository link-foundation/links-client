#!/usr/bin/env node
/**
 * AuthStorageService: users, tokens and passwords as named links.
 *
 * Each entity is an instance of a marker from types.lino, such as
 * `(user_…: user user_…)`, and `(token_… user_…)` says who owns a token.
 *
 * Needs clink 5.x. The database and data files live in a temporary directory.
 */

import AuthStorageService from '../src/services/auth-storage-service.js';
import { formatLink } from '../src/references.js';
import fs from 'fs';
import os from 'os';
import path from 'path';

async function main() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-auth-'));
  const authStorage = new AuthStorageService({ dataDir: dir });

  console.log('=== AuthStorageService Example ===\n');

  try {
    console.log('1. Creating a user...');
    const user = await authStorage.createUser({
      username: 'alice',
      email: 'alice@example.com',
      profile: { firstName: 'Alice', lastName: 'Smith' }
    });
    console.log(`   ${user.userId} (${user.username})\n`);

    console.log('2. Setting a password...');
    const password = await authStorage.setPassword(user.userId, {
      hash: 'hashed_password_here',
      salt: 'random_salt_here',
      algorithm: 'pbkdf2-sha512',
      iterations: 100000
    });
    console.log(`   ${password.passwordId}\n`);

    console.log('3. Creating an API token...');
    const token = await authStorage.createToken(user.userId, {
      apiKey: 'api_key_12345',
      permissions: ['read', 'write']
    });
    console.log(`   ${token.tokenId}\n`);

    console.log('4. Finding the user by the API key...');
    const owner = await authStorage.findTokenByApiKey('api_key_12345');
    console.log(`   ${owner.userId}\n`);

    console.log('5. Stored links:');
    for (const link of await authStorage.linkDB.readAllLinks()) {
      console.log(`   ${formatLink(link)}`);
    }

    console.log('\n6. Statistics:', await authStorage.getStatistics());

    console.log('\n7. Deleting the user deletes its token and password links too...');
    await authStorage.deleteUser(user.userId);
    console.log(`   Links left: ${(await authStorage.linkDB.readAllLinks()).map(formatLink).join(' ')}`);

    console.log('\nExample completed successfully!');
  } catch (error) {
    console.error('Error:', error.message);
    process.exitCode = 1;
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

main();
