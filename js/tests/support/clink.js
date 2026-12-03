// clink.js - Gate tests that need a real clink 5.x.
//
// Without clink the gated tests are skipped with a warning. CI sets
// LINKS_CLIENT_REQUIRE_CLINK=1, so a missing or outdated clink fails there.
import { execFileSync } from 'child_process';
import fs from 'fs';
import os from 'os';
import path from 'path';
import { it } from 'test-anywhere';
import LinkDBService, { databaseFiles } from '../../src/services/link-db-service.js';

const MIN_MAJOR = 5;

const env = {
  ...process.env,
  PATH: [path.join(os.homedir(), '.dotnet', 'tools'), process.env.PATH].join(path.delimiter)
};

function detectClink() {
  try {
    const version = execFileSync('clink', ['--version'], { env, encoding: 'utf8', timeout: 60000 }).trim();
    const major = Number.parseInt(version, 10);
    if (!(major >= MIN_MAJOR)) {
      return { available: false, reason: `clink ${version} is older than ${MIN_MAJOR}.0 (2.x corrupts names with digits)` };
    }
    return { available: true, version };
  } catch (error) {
    return { available: false, reason: `clink is not installed (${error.code || error.message})` };
  }
}

export const clink = detectClink();

if (!clink.available) {
  if (process.env.LINKS_CLIENT_REQUIRE_CLINK === '1') {
    throw new Error(`LINKS_CLIENT_REQUIRE_CLINK=1 but ${clink.reason}`);
  }
  console.warn(`⚠️  ${clink.reason}: skipping tests that need clink (dotnet tool install --global clink)`);
}

/** Like `it`, but skipped when clink 5.x is not available. */
export const itWithClink = clink.available ? it : it.skip;

/**
 * A fresh database in a temporary directory.
 * @param {string} name - Database file name
 * @returns {{dir: string, dbPath: string, files: () => string[], cleanup: () => void}} -
 *   Paths, the files clink keeps for the database, and cleanup
 */
export function temporaryDatabase(name = 'test.links') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-'));
  const dbPath = path.join(dir, name);
  return {
    dir,
    dbPath,
    files: () => databaseFiles(dbPath),
    cleanup: () => fs.rmSync(dir, { recursive: true, force: true })
  };
}

/**
 * Run clink directly (no shell) and return its output.
 * @param {string} dbPath - Database file
 * @param {string} query - LiNo query
 * @param {...string} flags - Flags such as `--changes` or `--after`
 * @returns {string} - Trimmed standard output
 */
export function runClink(dbPath, query, ...flags) {
  return execFileSync('clink', [query, '--db', dbPath, ...flags], { env, encoding: 'utf8', timeout: 120000 }).trim();
}

export { LinkDBService };
