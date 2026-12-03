// LinkDBService.js - Service wrapper for link-cli (clink) database operations
import { execFile } from 'child_process';
import { createHash } from 'crypto';
import path from 'path';
import { fileURLToPath } from 'url';
import logger from '../utils/logger.js';
import {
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
  return link !== null && link.source === source && link.target === target;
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
    const query = `() ((${checkReference(source, 'source')} ${checkReference(target, 'target')}))`;
    const output = await this.executeQuery(query, {
      changes: true,
      autoCreateMissingReferences: this.autoCreateMissingReferences
    });

    // With auto-create clink also reports the point links it created for
    // missing references, and not necessarily in query order.
    const change = parseChanges(output).find(item => samePair(item.after, source, target));
    if (change) {
      return change.after;
    }

    throw new Error('Failed to parse created link');
  }

  /**
   * Create a named link `(name: source target)`, for example
   * `(home: menu-item home)`. Creating it again is a no-op. A name that is
   * already used by a link with another source or target is an error, because
   * clink would otherwise replace or merge the existing link.
   * @param {string} name - Link name
   * @param {string|number} source - Source reference
   * @param {string|number} target - Target reference
   * @returns {Promise<object>} - Created or existing link
   */
  async createNamedLink(name, source, target) {
    const id = checkReference(name, 'name');
    const existing = await this.readLink(name);
    if (existing) {
      if (samePair(existing, source, target)) {
        return existing;
      }
      throw new Error(`Link name ${id} is already used by (${id}: ${formatReference(existing.source)} ${formatReference(existing.target)})`);
    }
    const query = `() ((${id}: ${checkReference(source, 'source')} ${checkReference(target, 'target')}))`;
    const output = await this.executeQuery(query, {
      changes: true,
      autoCreateMissingReferences: this.autoCreateMissingReferences
    });
    const changes = parseChanges(output);
    const change = changes.find(item => item.after && item.after.id === name)
      // The pair already belonged to another link: clink keeps that link
      || changes.find(item => samePair(item.after, source, target));
    if (change) {
      return change.after;
    }
    throw new Error('Failed to parse created link');
  }

  /**
   * Create several links in one query. Named links are `{id, source, target}`,
   * anonymous ones `{source, target}`. Names may refer to each other in any order.
   * @param {Array<{id?: string|number, source: string|number, target: string|number}>} links - Links
   * @returns {Promise<Array<object>>} - Resulting links, in input order
   */
  async createLinks(links) {
    if (!Array.isArray(links) || links.length === 0) {
      return [];
    }
    const parts = links.map(link => {
      const pair = `${checkReference(link.source, 'source')} ${checkReference(link.target, 'target')}`;
      return link.id === undefined || link.id === null ? `(${pair})` : `(${checkReference(link.id, 'name')}: ${pair})`;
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
    const match = parseChanges(output).find(change => change.after && change.after.id === id);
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
   *   If another link already has the new pair, clink merges the two and the
   *   surviving link is returned.
   */
  async updateLink(id, newSource, newTarget) {
    const ref = checkReference(id, 'id');
    const substitution = `${checkReference(newSource, 'source')} ${checkReference(newTarget, 'target')}`;
    const existing = await this.readLink(id);
    if (!existing) {
      return null;
    }
    const query = `(((${ref}: $s $t)) ((${ref}: ${substitution})))`;
    const output = await this.executeQuery(query, {
      changes: true,
      autoCreateMissingReferences: this.autoCreateMissingReferences
    });
    const change = parseChanges(output).find(item => item.before && item.before.id === id);
    if (change && change.after) {
      return change.after;
    }
    const [merged] = await this.findLinks({ source: newSource, target: newTarget });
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
    const ref = formatReference(id);
    await this.executeQuery(`(((${ref}: $s $t)) ())`, { changes: true });
    if (this.types.some(link => link.id === id)) {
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
        for (const marker of this.types) {
          const current = existing.find(link => link.id === marker.id);
          if (current && !samePair(current, marker.source, marker.target)) {
            throw new Error(`Type marker ${formatReference(marker.id)} conflicts with the stored link (${formatReference(current.id)}: ${formatReference(current.source)} ${formatReference(current.target)})`);
          }
        }
        return this.createLinks(this.types);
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
   * Delete menu item
   * @param {string|number} linkId - Link name or address
   * @returns {Promise<boolean>} - Success status
   */
  async deleteMenuItem(linkId) {
    return await this.deleteLink(linkId);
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
