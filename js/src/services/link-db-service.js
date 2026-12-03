// LinkDBService.js - Service wrapper for link-cli (clink) database operations
import { execFile } from 'child_process';
import { createHash } from 'crypto';
import fs from 'fs/promises';
import path from 'path';
import { fileURLToPath } from 'url';
import logger from '../utils/logger.js';
import {
  formatLink,
  formatReference,
  isReference,
  parseChanges,
  parseLinks
} from '../references.js';
import { DEFAULT_TYPES_PATH, loadTypes, requireTypes } from '../types.js';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

// Default database path
const DEFAULT_DB_DIR = path.join(__dirname, '../../../data');
const DEFAULT_DB_FILE = path.join(DEFAULT_DB_DIR, 'linkdb.links');

// clink prints whole databases with --after, so allow large outputs
const MAX_OUTPUT_BYTES = 64 * 1024 * 1024;

/** Address 0 is NULL ("no link") in clink: it is never a wildcard and cannot be created. */
export const NULL_ADDRESS = 0;

/**
 * Build a link name from content, e.g. `menu-item-3f2a9c1b7d4e`.
 * @param {string} prefix - Name prefix, usually a type marker
 * @param {unknown} content - Value to hash (serialized as JSON)
 * @returns {string} - Content-addressed name
 */
export function contentName(prefix, content) {
  const hash = createHash('sha256').update(JSON.stringify(content)).digest('hex');
  return `${prefix}-${hash.slice(0, 12)}`;
}

/**
 * Files clink keeps for a database: the links file, its lock file and the
 * names file `<directory>/<stem>.names.links`.
 * @param {string} dbPath - Database file
 * @returns {Array<string>} - File paths
 */
export function databaseFiles(dbPath) {
  const { dir, name } = path.parse(dbPath);
  return [dbPath, `${dbPath}.lock`, path.join(dir, `${name}.names.links`)];
}

function checkName(value) {
  if (typeof value !== 'string') {
    throw new TypeError(`clink assigns addresses itself; use a name instead of address ${String(value)}`);
  }
  return checkReference(value, 'name');
}

function checkReference(value, role) {
  if (value === NULL_ADDRESS) {
    throw new TypeError(`${role} 0 is NULL ("no link") in clink and cannot be stored; use a name or an existing address`);
  }
  if (!isReference(value)) {
    throw new TypeError(`${role} must be a link name or address, got ${String(value)}`);
  }
  return formatReference(value);
}

function samePair(link, source, target) {
  return link !== null && link !== undefined && link.source === source && link.target === target;
}

/**
 * Check named links against the stored links before they are created.
 *
 * clink silently rewrites data in these cases, so they are errors here:
 * - the name is in use with another pair: clink would redefine that link;
 * - the pair is in use under another id: doublets are unique, so clink would
 *   rename that link (the old name or address stops printing);
 * - the link is `(n: r r)` and `r` is neither stored nor defined earlier in the
 *   batch: clink first makes `r` the point `(r: r r)`, which owns the pair, and
 *   then renames that point to `n` instead of storing `(n: r r)`.
 *
 * @param {Array<object>} links - Links to create
 * @param {Array<object>} existing - Stored links
 * @returns {Array<object>} - Named links that already exist and need no query
 */
export function checkNamedLinks(links, existing) {
  const byId = new Map(existing.map(link => [link.id, link]));
  const byPair = new Map();
  const pairKey = (source, target) => JSON.stringify([source, target]);
  for (const link of existing) {
    byPair.set(pairKey(link.source, link.target), link);
  }
  const present = [];
  const planned = new Map();
  const defined = new Set();
  for (const link of links) {
    if (link.id === undefined || link.id === null) continue;
    const current = byId.get(link.id);
    if (current) {
      if (!samePair(current, link.source, link.target)) {
        throw new Error(`Link name ${formatReference(link.id)} is already used by ${formatLink(current)}`);
      }
      present.push(current);
      defined.add(link.id);
      continue;
    }
    if (link.source === link.target && link.source !== link.id && typeof link.source === 'string' &&
        !byId.has(link.source) && !defined.has(link.source)) {
      const point = formatLink({ id: link.source, source: link.source, target: link.source });
      throw new Error(`Cannot create ${formatLink(link)}: ${formatReference(link.source)} is not stored yet, so clink would create the point ${point} first, and doublets are unique, so clink would rename that point instead; create ${formatReference(link.source)} first`);
    }
    defined.add(link.id);
    const key = pairKey(link.source, link.target);
    const owner = byPair.get(key) ?? planned.get(key);
    if (owner && owner.id !== link.id) {
      throw new Error(`Cannot create ${formatLink(link)}: the pair already belongs to ${formatLink(owner)}, and doublets are unique, so clink would rename that link`);
    }
    planned.set(key, link);
  }
  return present;
}

/**
 * LinkDBService - Wrapper for link-cli database operations
 * Uses the clink tool (link-cli) for associative link-based data storage.
 *
 * Links are doublets `(id: source target)`. Every reference is name-first: a
 * string name such as `menu-item`, or the numeric address clink assigned to an
 * anonymous link. Type markers are loaded from a .lino file (see types.lino)
 * instead of being numbers in code.
 */
class LinkDBService {
  /**
   * @param {string|null} [dbPath] - Database file, defaults to data/linkdb.links
   * @param {object} [options] - Options
   * @param {boolean} [options.autoCreateMissingReferences=true] - Let create and update
   *   create missing references as point links (clink's --auto-create-missing-references)
   * @param {string} [options.typesPath] - .lino file with the type markers
   * @param {string} [options.clinkPath='clink'] - clink executable
   */
  constructor(dbPath = DEFAULT_DB_FILE, options = {}) {
    this.dbPath = dbPath ?? DEFAULT_DB_FILE;
    this.autoCreateMissingReferences = options.autoCreateMissingReferences ?? true;
    this.clinkPath = options.clinkPath ?? 'clink';
    this.typesPath = options.typesPath ?? DEFAULT_TYPES_PATH;
    this.types = loadTypes(this.typesPath);
    this._typesReady = null;
  }

  /**
   * Execute a clink command
   * @param {string} query - LiNo query string
   * @param {object} options - Additional options
   * @param {boolean} [options.before] - Print the database before the query
   * @param {boolean} [options.changes] - Print the changes the query made or matched
   * @param {boolean} [options.after] - Print the database after the query
   * @param {boolean} [options.trace] - Print clink's trace
   * @param {boolean} [options.autoCreateMissingReferences=false] - Create missing references
   * @returns {Promise<string>} - Command output
   */
  async executeQuery(query, options = {}) {
    const {
      before = false,
      changes = false,
      after = false,
      trace = false,
      autoCreateMissingReferences = false
    } = options;

    const args = [query, '--db', this.dbPath];
    if (before) args.push('--before');
    if (changes) args.push('--changes');
    if (after) args.push('--after');
    if (trace) args.push('--trace');
    if (autoCreateMissingReferences) args.push('--auto-create-missing-references');

    // Set PATH to include .dotnet/tools directory where clink is installed
    const env = {
      ...process.env,
      PATH: [path.join(process.env.HOME || '', '.dotnet', 'tools'), process.env.PATH].join(path.delimiter)
    };

    logger.debug({ command: this.clinkPath, args }, 'Executing clink command');

    return new Promise((resolve, reject) => {
      execFile(this.clinkPath, args, { env, maxBuffer: MAX_OUTPUT_BYTES }, (error, stdout, stderr) => {
        if (error) {
          // Issue #1823: Check if clink is not installed
          if (error.code === 'ENOENT') {
            logger.error('clink command not found - link-cli may not be installed');
            reject(new Error('LinkDB not available: clink command not found. Please install link-cli.'));
            return;
          }
          const detail = (stderr || '').trim() || (stdout || '').trim() || error.message;
          logger.error({ error: detail, query }, 'Failed to execute clink command');
          reject(new Error(`LinkDB query failed: ${detail}`));
          return;
        }
        if (stderr) {
          logger.warn({ stderr }, 'clink command produced stderr output');
        }
        resolve(stdout.trim());
      });
    });
  }

  /**
   * Parse clink output to extract links
   * Format: (id: source target), where each reference is a name or an address
   * @param {string} output - Raw clink output
   * @returns {Array<object>} - Parsed links
   */
  parseLinks(output) {
    return parseLinks(output);
  }

  /**
   * Parse the change records of a query run with `changes: true`.
   * @param {string} output - Raw clink output
   * @returns {Array<{before: object|null, after: object|null}>} - Changes
   */
  parseChanges(output) {
    return parseChanges(output);
  }

  /**
   * Create an anonymous link `(source target)`. Doublets are unique, so
   * creating an existing pair returns the existing link.
   * @param {string|number} source - Source reference
   * @param {string|number} target - Target reference
   * @returns {Promise<object>} - Created link
   */
  async createLink(source, target) {
    checkReference(source, 'source');
    checkReference(target, 'target');
    // An address that belongs to a named link is printed as that name.
    const aliases = await this.resolveAddresses([source, target]);
    const from = aliases.get(source) ?? source;
    const to = aliases.get(target) ?? target;
    const query = `() ((${formatReference(from)} ${formatReference(to)}))`;
    const output = await this.executeQuery(query, {
      changes: true,
      autoCreateMissingReferences: this.autoCreateMissingReferences
    });

    // With auto-create clink also reports the point links it created for
    // missing references, and not necessarily in query order.
    const change = parseChanges(output).find(item => samePair(item.after, from, to));
    if (change) {
      return change.after;
    }

    throw new Error('Failed to parse created link');
  }

  /**
   * Map the numeric references that are addresses of named links to those
   * names, since clink prints such links by name. Addresses of anonymous
   * links are left out.
   *
   * An address that does not exist is an error: clink assigns addresses
   * itself, and with auto-create it would make a missing address the point
   * `(5: 5 5)`, or give the new link that address (`() ((1 2))` with 2
   * missing stores `(2: 1 2)`). Links that do not exist yet are referred to by
   * name.
   * @param {Array<string|number>} references - References to resolve
   * @param {Array<object>|null} [existing] - Stored links, to skip known addresses
   * @returns {Promise<Map<number, string|number>>} - Address to printed reference
   */
  async resolveAddresses(references, existing = null) {
    const known = new Set((existing ?? []).map(link => link.id));
    const aliases = new Map();
    for (const reference of new Set(references)) {
      if (typeof reference !== 'number' || reference === NULL_ADDRESS || known.has(reference)) continue;
      const link = await this.readLink(reference);
      if (!link) {
        throw new Error(`Address ${reference} does not exist; clink assigns addresses itself and would turn it into the point (${reference}: ${reference} ${reference}) or into the address of the new link, so refer to links that do not exist yet by name`);
      }
      if (link.id !== reference) {
        aliases.set(reference, link.id);
      }
    }
    return aliases;
  }

  /**
   * Replace addresses of named links by their names, then check the links
   * with checkNamedLinks.
   * @private
   * @param {Array<object>} links - Links to create
   * @param {Array<object>} existing - Stored links
   * @returns {Promise<{links: Array<object>, present: Array<object>}>} - Resolved links
   *   and the named links that already exist
   */
  async _prepareLinks(links, existing) {
    const aliases = await this.resolveAddresses(
      links.flatMap(link => [link.source, link.target]), existing
    );
    const resolve = reference => aliases.get(reference) ?? reference;
    const resolved = links.map(link => ({ ...link, source: resolve(link.source), target: resolve(link.target) }));
    return { links: resolved, present: checkNamedLinks(resolved, existing) };
  }

  /**
   * Create a named link `(name: source target)`, for example
   * `(home: menu-item home)`. Creating it again is a no-op. A name that is
   * already used with another pair, or a pair that already belongs to another
   * link, is an error, because clink would redefine or rename that link.
   * @param {string} name - Link name
   * @param {string|number} source - Source reference
   * @param {string|number} target - Target reference
   * @returns {Promise<object>} - Created or existing link
   */
  async createNamedLink(name, source, target) {
    const id = checkName(name);
    checkReference(source, 'source');
    checkReference(target, 'target');
    const { links: [link], present: [existing] } = await this._prepareLinks(
      [{ id: name, source, target }], await this.readAllLinks()
    );
    if (existing) {
      return existing;
    }
    const query = `() ((${id}: ${formatReference(link.source)} ${formatReference(link.target)}))`;
    const output = await this.executeQuery(query, {
      changes: true,
      autoCreateMissingReferences: this.autoCreateMissingReferences
    });
    const change = parseChanges(output).find(item => item.after && item.after.id === name);
    if (change) {
      return change.after;
    }
    throw new Error('Failed to parse created link');
  }

  /**
   * Create several links in one query. Named links are `{id, source, target}`,
   * anonymous ones `{source, target}`. Names may refer to each other in any order.
   * Named links are checked like in createNamedLink first.
   * @param {Array<{id?: string, source: string|number, target: string|number}>} links - Links
   * @param {object} [options] - Options
   * @param {Array<object>} [options.existing] - Stored links, when the caller has just read them
   * @returns {Promise<Array<object>>} - Resulting links, in input order
   */
  async createLinks(links, options = {}) {
    if (!Array.isArray(links) || links.length === 0) {
      return [];
    }
    for (const link of links) {
      checkReference(link.source, 'source');
      checkReference(link.target, 'target');
      if (link.id !== undefined && link.id !== null) checkName(link.id);
    }
    const prepared = await this._prepareLinks(links, options.existing ?? await this.readAllLinks());
    links = prepared.links;
    const parts = links.map(link => {
      const pair = `${formatReference(link.source)} ${formatReference(link.target)}`;
      return link.id === undefined || link.id === null ? `(${pair})` : `(${formatReference(link.id)}: ${pair})`;
    });
    const output = await this.executeQuery(`() (${parts.join(' ')})`, {
      changes: true,
      autoCreateMissingReferences: this.autoCreateMissingReferences
    });
    const changes = parseChanges(output);
    return links.map(link => {
      const change = (link.id !== undefined && link.id !== null
        ? changes.find(item => item.after && item.after.id === link.id)
        : null) || changes.find(item => samePair(item.after, link.source, link.target));
      return change ? change.after : null;
    });
  }

  /**
   * Read all links from database
   * @returns {Promise<Array<object>>} - All links
   */
  async readAllLinks() {
    const query = `((($i: $s $t)) (($i: $s $t)))`;
    const output = await this.executeQuery(query, { after: true });
    return parseLinks(output);
  }

  /**
   * Read a specific link by name or address
   * @param {string|number} id - Link name or address
   * @returns {Promise<object|null>} - Link or null if not found
   */
  async readLink(id) {
    if (id === NULL_ADDRESS || !isReference(id)) {
      return null;
    }
    const ref = formatReference(id);
    const query = `(((${ref}: $s $t)) ((${ref}: $s $t)))`;
    const output = await this.executeQuery(query, { changes: true });
    // clink treats a name that does not exist like a variable in this
    // position and matches every link, so keep only the requested one.
    const changes = parseChanges(output).filter(change => change.after);
    const match = changes.find(change => change.after.id === id) ??
      // An address matches at most one link; a named link prints its name.
      (typeof id === 'number' && changes.length === 1 ? changes[0] : null);
    return match ? match.after : null;
  }

  /**
   * Find links by any combination of id, source and target (compared exactly).
   * @param {{id?: string|number, source?: string|number, target?: string|number}} [restriction] - Fields to match
   * @returns {Promise<Array<object>>} - Matching links
   */
  async findLinks(restriction = {}) {
    const links = await this.readAllLinks();
    return links.filter(link => ['id', 'source', 'target'].every(
      key => restriction[key] === undefined || restriction[key] === null || link[key] === restriction[key]
    ));
  }

  /**
   * Update a link
   * @param {string|number} id - Link name or address
   * @param {string|number} newSource - New source reference
   * @param {string|number} newTarget - New target reference
   * @returns {Promise<object|null>} - Updated link, or null if the link does not exist.
   *   If another link already has the new pair, clink merges the two (links that
   *   referred to the updated link now refer to the other one, and a link that
   *   thereby duplicates another pair is merged too) and the surviving link is returned.
   */
  async updateLink(id, newSource, newTarget) {
    checkReference(id, 'id');
    checkReference(newSource, 'source');
    checkReference(newTarget, 'target');
    const existing = await this.readLink(id);
    if (!existing) {
      return null;
    }
    const aliases = await this.resolveAddresses([newSource, newTarget]);
    const source = aliases.get(newSource) ?? newSource;
    const target = aliases.get(newTarget) ?? newTarget;
    const substitution = `${formatReference(source)} ${formatReference(target)}`;
    if (source === target && typeof source === 'string' && source !== existing.id &&
        !(await this.readLink(source))) {
      // clink would create the point (r: r r), which owns the new pair, and
      // merge the updated link into it.
      const point = formatLink({ id: source, source, target: source });
      throw new Error(`Cannot update ${formatLink(existing)} to (${substitution}): ${formatReference(source)} does not exist, so clink would create the point ${point} and merge the link into it; create ${formatReference(source)} first`);
    }
    const ref = formatReference(existing.id);
    const query = `(((${ref}: $s $t)) ((${ref}: ${substitution})))`;
    const output = await this.executeQuery(query, {
      changes: true,
      autoCreateMissingReferences: this.autoCreateMissingReferences
    });
    const changes = parseChanges(output);
    // An update lists links by name: check the markers again if it changed
    // or merged one
    const touched = changes.flatMap(item => [item.before, item.after])
      .some(link => link && this.types.some(marker => marker.id === link.id));
    if (touched) {
      this._typesReady = null;
    }
    const change = changes.find(item => item.before && item.before.id === existing.id);
    if (change && change.after) {
      return change.after;
    }
    const [merged] = await this.findLinks({ source, target });
    return merged || null;
  }

  /**
   * Delete a link. clink also deletes every link that refers to it.
   * @param {string|number} id - Link name or address
   * @returns {Promise<boolean>} - True if the link existed and was deleted
   */
  async deleteLink(id) {
    const existing = await this.readLink(id);
    if (!existing) {
      return false;
    }
    const ref = formatReference(existing.id);
    const output = await this.executeQuery(`(((${ref}: $s $t)) ())`, { changes: true });
    // clink lists deleted links by address, so a marker deleted along with
    // the link cannot be recognised by name: check the markers again after
    // any delete that took more than the link itself
    const cascaded = parseChanges(output).length > 1;
    if (cascaded || this.types.some(link => link.id === existing.id)) {
      this._typesReady = null;
    }
    return true;
  }

  /**
   * Make sure the type markers from the types file exist in the database.
   * The first call writes them with one query; later calls reuse the result.
   * @param {object} [options] - Options
   * @param {boolean} [options.force=false] - Write the markers again
   * @returns {Promise<Array<object>>} - Marker links
   */
  async ensureTypes({ force = false } = {}) {
    if (!this._typesReady || force) {
      this._typesReady = (async () => {
        const existing = await this.readAllLinks();
        try {
          checkNamedLinks(this.types, existing);
        } catch (error) {
          throw new Error(`Type markers from ${this.typesPath} conflict with the database: ${error.message}`);
        }
        return this.createLinks(this.types, { existing });
      })();
      this._typesReady.catch(() => {
        this._typesReady = null;
      });
    }
    return this._typesReady;
  }

  /**
   * Check that the given markers are defined in the types file.
   * @param {Array<string>} names - Marker names
   */
  requireTypes(names) {
    requireTypes(this.types, names, this.typesPath);
  }

  /**
   * Create an instance of a type marker, `(name: type name)`.
   * @param {string} type - Type marker name, e.g. `menu-item`
   * @param {string} name - Instance name
   * @returns {Promise<object>} - Instance link
   */
  async createInstance(type, name) {
    this.requireTypes([type]);
    await this.ensureTypes();
    return this.createNamedLink(name, type, name);
  }

  /**
   * List the instances of a type marker: links `(name: type name)`.
   * @param {string} type - Type marker name
   * @param {Array<object>} [links] - Links to search instead of reading the database
   * @returns {Promise<Array<object>>} - Instance links
   */
  async getInstances(type, links = null) {
    const all = links ?? await this.readAllLinks();
    return all.filter(link => link.source === type && link.target === link.id);
  }

  /**
   * Store menu item data as an instance of the `menu-item` marker.
   * The name is derived from the item content.
   * @param {object} menuItem - Menu item object
   * @returns {Promise<string>} - Link name
   */
  async storeMenuItem(menuItem) {
    const link = await this.createInstance('menu-item', contentName('menu-item', menuItem));
    return link.id;
  }

  /**
   * Get all menu items
   * @returns {Promise<Array<object>>} - Menu item links `(name: menu-item name)`
   */
  async getAllMenuItems() {
    return this.getInstances('menu-item');
  }

  /**
   * Delete a menu item link `(name: menu-item name)`. Other links, such as the
   * type markers (whose deletion would cascade to every instance), are left alone.
   * @param {string|number} linkId - Link name or address
   * @returns {Promise<boolean>} - false when linkId is not a menu item
   */
  async deleteMenuItem(linkId) {
    const existing = await this.readLink(linkId);
    if (!existing || existing.source !== 'menu-item' || existing.target !== existing.id) {
      return false;
    }
    return await this.deleteLink(existing.id);
  }

  /**
   * Remove the database files (links, names and lock files).
   * @returns {Promise<void>}
   */
  async removeDatabase() {
    await Promise.all(databaseFiles(this.dbPath).map(file => fs.rm(file, { force: true })));
    this._typesReady = null;
  }

  /**
   * Clear all data from database (type markers included)
   * @returns {Promise<boolean>} - Success status
   */
  async clearDatabase() {
    try {
      await this.executeQuery(`((($i: $s $t)) ())`, { changes: true });
      this._typesReady = null;
      return true;
    } catch (error) {
      logger.error({ error: error.message }, 'Failed to clear database');
      throw error;
    }
  }
}

export { DEFAULT_DB_FILE };
export default LinkDBService;
