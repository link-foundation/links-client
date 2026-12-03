// ILinks.js - Universal flat API compatible with Platform.Data ILinks interface
import LinkDBService, { NULL_ADDRESS } from '../services/link-db-service.js';
import { isReference } from '../references.js';
import logger from '../utils/logger.js';

/**
 * Check whether a restriction element is a variable. clink writes variables
 * as `$name` (the universal read form is `((($i: $s $t)) (($i: $s $t)))`); a
 * variable matches any reference. Names starting with `$` cannot be stored, so
 * a variable never collides with a name.
 * @param {unknown} value - Restriction element
 * @returns {boolean} - True for variables
 */
export function isVariable(value) {
  return typeof value === 'string' && value.startsWith('$');
}

/**
 * Constants for ILinks operations
 *
 * - `Null` is address 0, which clink reads as "no link": it is never stored,
 *   so a restriction that contains it matches nothing.
 * - `Any` is a variable, as in clink queries; it matches any reference.
 */
class LinksConstants {
  constructor() {
    this.Continue = Symbol('Continue');
    this.Break = Symbol('Break');
    this.Null = NULL_ADDRESS;
    this.Any = '$any';
  }
}

/**
 * ILinks - Universal flat Turing complete API for Links
 * Compatible with https://github.com/linksplatform/Data/blob/main/csharp/Platform.Data/ILinks.cs
 *
 * Flat meaning it only works with a single link at a time. References are
 * names or addresses (see references.js); a restriction is `[id]`,
 * `[source, target]` or `[id, source, target]` where each element is a
 * reference or a variable such as `constants.Any`.
 */
class ILinks {
  /**
   * @param {string|null} [dbPath] - Database file
   * @param {object} [options] - Options passed to LinkDBService
   * @param {LinkDBService} [options.linkDB] - Link database to use instead
   */
  constructor(dbPath = null, options = {}) {
    this.db = options.linkDB ?? new LinkDBService(dbPath, options);
    this.constants = new LinksConstants();
  }

  /**
   * Get constants for this Links instance
   * @returns {LinksConstants} - Constants object
   */
  getConstants() {
    return this.constants;
  }

  /**
   * Count links matching the restriction
   * @param {Array<string|number>|null} restriction - Array [id], [source, target] or [id, source, target], null for all
   * @returns {Promise<number>} - Number of matching links
   */
  async count(restriction = null) {
    try {
      const allLinks = await this.db.readAllLinks();
      return this._filterLinks(allLinks, restriction).length;
    } catch (error) {
      logger.error({ error: error.message }, 'Failed to count links');
      throw error;
    }
  }

  /**
   * Iterate through links matching restriction, calling handler for each
   * @param {Array<string|number>|null} restriction - Array to filter links, null for all
   * @param {Function|null} handler - Callback function(link) that returns Continue or Break
   * @returns {Promise<Symbol>} - Continue if completed, Break if interrupted
   */
  async each(restriction = null, handler = null) {
    try {
      const allLinks = await this.db.readAllLinks();
      const filtered = this._filterLinks(allLinks, restriction);

      if (!handler) {
        return this.constants.Continue;
      }

      for (const link of filtered) {
        const result = await handler(link);
        if (result === this.constants.Break) {
          return this.constants.Break;
        }
      }

      return this.constants.Continue;
    } catch (error) {
      logger.error({ error: error.message }, 'Failed to iterate links');
      throw error;
    }
  }

  /**
   * Create a new link
   * @param {Array<string|number>|null} substitution - Array [source, target] or [id, source, target].
   *   A name in the id position creates a named link `(id: source target)`;
   *   `Any`, `Null`, null or undefined there lets clink assign an address.
   * @param {Function|null} handler - Callback function for changes
   * @returns {Promise<string|number>} - Name or address of the created link
   */
  async create(substitution = null, handler = null) {
    try {
      if (!substitution || substitution.length < 2) {
        throw new Error('Substitution must contain at least [source, target]');
      }

      const [id, source, target] = substitution.length === 2
        ? [null, substitution[0], substitution[1]]
        : substitution;
      let link;
      if (id === null || id === undefined || id === this.constants.Null || isVariable(id)) {
        link = await this.db.createLink(source, target);
      } else if (typeof id === 'string') {
        link = await this.db.createNamedLink(id, source, target);
      } else {
        throw new TypeError(`clink assigns addresses itself; use a name instead of address ${String(id)}`);
      }

      if (handler) {
        await handler({ before: null, after: link });
      }

      return link.id;
    } catch (error) {
      logger.error({ error: error.message }, 'Failed to create link');
      throw error;
    }
  }

  /**
   * Update existing links matching restriction
   * @param {Array<string|number>|null} restriction - Array to filter links to update
   * @param {Array<string|number>|null} substitution - New values [source, target] or [id, source, target]
   * @param {Function|null} handler - Callback function for changes
   * @returns {Promise<string|number>} - Name or address of the updated link. When
   *   another link already had the new pair, clink merges the two and the
   *   surviving link is reported.
   */
  async update(restriction = null, substitution = null, handler = null) {
    try {
      if (!restriction || restriction.length === 0) {
        throw new Error('Restriction required for update');
      }
      if (!substitution || substitution.length < 2) {
        throw new Error('Substitution must contain at least [source, target]');
      }

      const allLinks = await this.db.readAllLinks();
      const filtered = this._filterLinks(allLinks, restriction);

      if (filtered.length === 0) {
        throw new Error('No links found matching restriction');
      }

      // Update first matching link
      const linkToUpdate = filtered[0];
      const [newId, newSource, newTarget] = substitution.length === 2
        ? [null, substitution[0], substitution[1]]
        : substitution;
      if (newId !== null && newId !== undefined && newId !== this.constants.Null &&
          !isVariable(newId) && newId !== linkToUpdate.id) {
        throw new Error(`Cannot rename ${String(linkToUpdate.id)} to ${String(newId)}: update keeps the id, so pass Any, Null or the same id`);
      }

      const before = { ...linkToUpdate };
      const updated = await this.db.updateLink(linkToUpdate.id, newSource, newTarget);
      if (!updated) {
        throw new Error(`Link ${String(linkToUpdate.id)} disappeared before it could be updated`);
      }

      if (handler) {
        await handler({ before, after: updated });
      }

      return updated.id;
    } catch (error) {
      logger.error({ error: error.message }, 'Failed to update link');
      throw error;
    }
  }

  /**
   * Delete links matching restriction. clink also deletes the links that
   * refer to the deleted one.
   * @param {Array<string|number>|null} restriction - Array to filter links to delete
   * @param {Function|null} handler - Callback function for changes
   * @returns {Promise<string|number>} - Name or address of the deleted link
   */
  async delete(restriction = null, handler = null) {
    try {
      if (!restriction || restriction.length === 0) {
        throw new Error('Restriction required for delete');
      }

      const allLinks = await this.db.readAllLinks();
      const filtered = this._filterLinks(allLinks, restriction);

      if (filtered.length === 0) {
        throw new Error('No links found matching restriction');
      }

      // Delete first matching link
      const linkToDelete = filtered[0];
      const before = { ...linkToDelete };
      await this.db.deleteLink(linkToDelete.id);

      if (handler) {
        await handler({ before, after: null });
      }

      return linkToDelete.id;
    } catch (error) {
      logger.error({ error: error.message }, 'Failed to delete link');
      throw error;
    }
  }

  /**
   * Helper method to filter links based on restriction
   * @private
   * @param {Array<object>} links - All links
   * @param {Array<string|number>|null} restriction - Restriction array
   * @returns {Array<object>} - Filtered links
   */
  _filterLinks(links, restriction) {
    if (!restriction || restriction.length === 0) {
      return links;
    }
    for (const element of restriction) {
      if (!isVariable(element) && !isReference(element)) {
        throw new TypeError(`Restriction elements must be names, addresses or variables, got ${String(element)}`);
      }
    }

    const matches = (pattern, value) => isVariable(pattern) || pattern === value;

    return links.filter(link => {
      if (restriction.length === 1) {
        // [id] - match by ID
        return matches(restriction[0], link.id);
      } else if (restriction.length === 2) {
        // [source, target] - match by source and target
        return matches(restriction[0], link.source) && matches(restriction[1], link.target);
      }
      // [id, source, target] - match all three
      return matches(restriction[0], link.id) &&
             matches(restriction[1], link.source) &&
             matches(restriction[2], link.target);
    });
  }
}

export default ILinks;
