// RecursiveLinks.js - Recursive API wrapper for nested arrays and objects
import ILinks from './ilinks.js';
import { contentName } from '../services/link-db-service.js';
import {
  formatReference,
  isReference,
  parseNotation,
  referenceOfNode
} from '../references.js';
import logger from '../utils/logger.js';

/** Type marker of sequences, defined in types.lino. */
export const SEQUENCE_TYPE = 'sequence';

/**
 * Name of the link that holds element `position` (1-based) of a sequence.
 * @param {string} sequence - Sequence name
 * @param {number} position - Element position, starting at 1
 * @returns {string} - Element link name, e.g. `colors.2`
 */
export function sequenceElementName(sequence, position) {
  return `${sequence}.${position}`;
}

function isPlainObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

/**
 * RecursiveLinks - Recursive wrapper for ILinks that supports nested structures
 *
 * Converts between JavaScript nested arrays/objects and links:
 * - `[[1, 2], [3, 4]]` creates the doublets `(1 2)` and `(3 4)`
 * - `{ colors: ['red', 'green', 'blue'] }` creates the sequence `colors`
 * - `{ "1": [1, { "2": [5, 6] }, 3, 4] }` is `('1': 1 ('2': 5 6) 3 4)`
 *
 * Every reference is a name (string) or an address (number). An array with
 * exactly two elements is a doublet. Longer arrays become explicit sequences:
 *
 *     (colors: sequence colors)    the sequence is an instance of `sequence`
 *     (colors.1: colors red)       element 1
 *     (colors.2: colors.1 green)   element 2 follows element 1
 *     (colors.3: colors.2 blue)    element 3 follows element 2
 *
 * Anonymous n-ary arrays get a name derived from their content (`seq-…`).
 */
class RecursiveLinks {
  /**
   * @param {string|null} [dbPath] - Database file
   * @param {object} [options] - Options passed to ILinks
   */
  constructor(dbPath = null, options = {}) {
    this.links = new ILinks(dbPath, options);
    this.db = this.links.db;
  }

  /**
   * Get the underlying ILinks instance
   * @returns {ILinks} - ILinks instance
   */
  getLinks() {
    return this.links;
  }

  /**
   * Create links from nested array structure
   * [[1, 2], [3, 4]] represents two links: (1 2) and (3 4)
   *
   * @param {Array} nestedArray - Nested array structure
   * @returns {Promise<Array<string|number>>} - References of the created links:
   *   addresses for doublets, names for sequences
   */
  async createFromNestedArray(nestedArray) {
    try {
      const references = [];

      for (const item of nestedArray) {
        if (Array.isArray(item)) {
          if (item.length < 2) {
            throw new Error('Array items must have at least 2 elements [source, target]');
          }
          references.push(await this._createValue(item, {}, new Set()));
        } else {
          logger.warn({ item }, 'Skipping non-array item in nested array');
        }
      }

      return references;
    } catch (error) {
      logger.error({ error: error.message }, 'Failed to create from nested array');
      throw error;
    }
  }

  /**
   * Create links from nested object structure with references
   * { "1": [1, { "2": [5, 6] }, 3, 4] } represents ('1': 1 ('2': 5 6) 3 4)
   *
   * Keys are names. A value with two elements is a named doublet, any other
   * length is a named sequence.
   *
   * @param {object} nestedObject - Nested object structure with named links
   * @returns {Promise<object>} - Map of names to the created links' names
   */
  async createFromNestedObject(nestedObject) {
    try {
      const referenceMap = {};
      await this._createEntries(nestedObject, referenceMap, new Set());
      return referenceMap;
    } catch (error) {
      logger.error({ error: error.message }, 'Failed to create from nested object');
      throw error;
    }
  }

  async _createEntries(object, referenceMap, active) {
    const references = [];
    for (const [name, value] of Object.entries(object)) {
      if (!Array.isArray(value)) {
        logger.warn({ name, value }, 'Skipping non-array value in nested object');
        continue;
      }
      const reference = await this._createValue(value, referenceMap, active, name);
      referenceMap[name] = reference;
      references.push(reference);
    }
    return references;
  }

  /**
   * Turn the elements of an array into references, creating nested links first.
   * A nested object contributes one element per entry, as in links notation.
   */
  async _elements(array, referenceMap, active) {
    const elements = [];
    for (const element of array) {
      if (Array.isArray(element)) {
        elements.push(await this._createValue(element, referenceMap, active));
      } else if (isPlainObject(element)) {
        elements.push(...await this._createEntries(element, referenceMap, active));
      } else if (isReference(element)) {
        elements.push(element);
      } else {
        throw new TypeError(`Elements must be names, addresses, arrays or objects, got ${String(element)}`);
      }
    }
    return elements;
  }

  /**
   * Create the link for one array: a doublet for two elements, otherwise a sequence.
   * @param {Array} array - Array to store
   * @param {object} referenceMap - Names created so far
   * @param {Set} active - Arrays being created (to reject cyclic input)
   * @param {string|null} [name] - Name of the link, if any
   * @returns {Promise<string|number>} - Reference of the created link
   */
  async _createValue(array, referenceMap, active, name = null) {
    if (active.has(array)) {
      throw new TypeError('Cannot store a JavaScript array that contains itself; name the link and refer to the name instead');
    }
    if (array.length === 0) {
      throw new Error('Cannot create sequence from empty array');
    }
    active.add(array);
    try {
      const elements = await this._elements(array, referenceMap, active);
      if (elements.length === 2) {
        const [source, target] = elements;
        const link = name === null
          ? await this.db.createLink(source, target)
          : await this.db.createNamedLink(name, source, target);
        return link.id;
      }
      return await this.createSequence(elements, name);
    } finally {
      active.delete(array);
    }
  }

  /**
   * Store references as an explicit sequence: `(name: sequence name)` and one
   * named link per element, each pointing at the previous one.
   * @param {Array<string|number>} elements - Element references
   * @param {string|null} [name] - Sequence name, derived from the content by default
   * @returns {Promise<string>} - Sequence name
   */
  async createSequence(elements, name = null) {
    if (!Array.isArray(elements) || elements.length === 0) {
      throw new Error('Cannot create sequence from empty array');
    }
    elements.forEach(element => formatReference(element));
    const sequence = name ?? contentName('seq', elements);
    this.db.requireTypes([SEQUENCE_TYPE]);
    await this.db.ensureTypes();

    const stored = await this.db.readAllLinks();
    // Addresses of named links are printed as names; missing addresses are refused
    const aliases = await this.db.resolveAddresses(elements, stored);
    const resolved = elements.map(element => aliases.get(element) ?? element);
    const current = await this.readSequence(sequence, stored);
    if (current !== null) {
      if (current.length === resolved.length && current.every((element, index) => element === resolved[index])) {
        return sequence;
      }
      throw new Error(`Sequence ${formatReference(sequence)} already holds (${current.map(formatReference).join(' ')})`);
    }

    const links = [{ id: sequence, source: SEQUENCE_TYPE, target: sequence }];
    resolved.forEach((element, index) => {
      links.push({
        id: sequenceElementName(sequence, index + 1),
        source: index === 0 ? sequence : sequenceElementName(sequence, index),
        target: element
      });
    });

    // createLinks refuses names that are used by other links
    await this.db.createLinks(links, { existing: stored });
    return sequence;
  }

  /**
   * Read the elements of a sequence created by createSequence.
   * @param {string} sequence - Sequence name
   * @param {Array<object>} [links] - Links to search instead of reading the database
   * @returns {Promise<Array<string|number>|null>} - Element references, or null when
   *   `sequence` is not a sequence
   */
  async readSequence(sequence, links = null) {
    const byId = new Map((links ?? await this.db.readAllLinks()).map(link => [link.id, link]));
    const head = byId.get(sequence);
    if (!head || head.source !== SEQUENCE_TYPE || head.target !== sequence) {
      return null;
    }
    const elements = [];
    let previous = sequence;
    // Every step consumes a distinct link, so the walk ends even on bad data
    for (let position = 1; position <= byId.size; position++) {
      const link = byId.get(sequenceElementName(sequence, position));
      if (!link || link.source !== previous) break;
      elements.push(link.target);
      previous = link.id;
    }
    return elements;
  }

  /**
   * Expand a reference into nested arrays: a sequence becomes the array of its
   * elements, a doublet `[source, target]`, and a point (a link whose source
   * and target are itself, such as `(1: 1 1)`) or an unknown reference stays a
   * reference. Each link is expanded once: a reference that occurs inside its
   * own expansion (a cycle) is returned as the reference itself, and any other
   * repeat reuses the value expanded first, so shared structure is read in
   * linear time. The walk uses an explicit stack.
   *
   * @param {string|number} reference - Name or address
   * @returns {Promise<Array|string|number>} - Nested structure
   */
  async readAsNested(reference) {
    const links = await this.db.readAllLinks();
    const byId = new Map(links.map(link => [link.id, link]));
    const sequences = new Map();
    for (const link of links) {
      if (link.source === SEQUENCE_TYPE && link.target === link.id) {
        sequences.set(link.id, await this.readSequence(link.id, links));
      }
    }

    const childrenOf = (ref) => {
      if (sequences.has(ref)) return sequences.get(ref);
      const link = byId.get(ref);
      if (!link || (link.source === ref && link.target === ref)) return null;
      return [link.source, link.target];
    };

    // Iterative depth-first expansion; `onPath` holds the references being
    // expanded and `expanded` the value of each reference expanded so far
    const root = { reference, children: childrenOf(reference), result: [], next: 0 };
    if (root.children === null) return reference;
    const stack = [root];
    const onPath = new Set([reference]);
    const expanded = new Map();
    while (stack.length > 0) {
      const frame = stack[stack.length - 1];
      if (frame.next === frame.children.length) {
        stack.pop();
        onPath.delete(frame.reference);
        expanded.set(frame.reference, frame.result);
        if (stack.length > 0) stack[stack.length - 1].result.push(frame.result);
        continue;
      }
      const child = frame.children[frame.next++];
      if (expanded.has(child)) {
        frame.result.push(expanded.get(child));
        continue;
      }
      const grandChildren = onPath.has(child) ? null : childrenOf(child);
      if (grandChildren === null) {
        frame.result.push(child);
      } else {
        onPath.add(child);
        stack.push({ reference: child, children: grandChildren, result: [], next: 0 });
      }
    }
    return root.result;
  }

  /**
   * Read links and convert to nested array structure
   * @param {Array<string|number>|null} restriction - Filter for links
   * @returns {Promise<Array>} - Nested array structure
   */
  async readAsNestedArray(restriction = null) {
    try {
      const result = [];
      const visited = new Set();

      await this.links.each(restriction, async (link) => {
        if (!visited.has(link.id)) {
          visited.add(link.id);
          result.push([link.source, link.target]);
        }
        return this.links.constants.Continue;
      });

      return result;
    } catch (error) {
      logger.error({ error: error.message }, 'Failed to read as nested array');
      throw error;
    }
  }

  /**
   * Convert nested array or object to Links notation string
   * Universal function that handles both nested arrays and objects with references:
   * - [[1, 2], [3, 4]] -> "((1 2) (3 4))"
   * - { "1": [1, { "2": [5, 6] }, 3, 4] } -> "(('1': 1 ('2': 5 6) 3 4))"
   *
   * Numbers are addresses and strings are names; names made of digits are
   * quoted so that they are not read back as addresses.
   *
   * @param {Array|object} input - Nested array or object structure
   * @returns {string} - Links notation string
   */
  toLinksNotation(input) {
    const active = new Set();
    const convert = (item, refName = null) => {
      if (item !== null && typeof item === 'object') {
        if (active.has(item)) {
          throw new TypeError('Cannot convert a structure that contains itself to links notation');
        }
        active.add(item);
        try {
          if (Array.isArray(item)) {
            const inner = item.map(el => convert(el)).join(' ');
            return refName !== null ? `(${formatReference(refName)}: ${inner})` : `(${inner})`;
          }
          // Nested object with its own references
          return Object.entries(item)
            .map(([ref, val]) => convert(val, ref))
            .join(' ');
        } finally {
          active.delete(item);
        }
      }
      return formatReference(item);
    };

    // Handle array input
    if (Array.isArray(input)) {
      return convert(input);
    }

    // Handle object input
    if (isPlainObject(input)) {
      return `(${convert(input)})`;
    }

    // Fallback for primitive values
    return formatReference(input);
  }

  /**
   * Parse Links notation string to nested array with the links-notation parser
   * "((1 2) (3 4))" -> [[1, 2], [3, 4]]
   * "(a: b c)" -> [{ a: ['b', 'c'] }]
   *
   * Unquoted digits are addresses (numbers); everything else is a name.
   *
   * @param {string} notation - Links notation string
   * @returns {Array} - Nested array structure
   */
  parseLinksNotation(notation) {
    const nodes = parseNotation(notation);
    // Explicit stack instead of recursion, so deep input cannot overflow it
    const convert = (top) => {
      const root = { node: top, out: [], next: 0 };
      const stack = [root];
      while (stack.length > 0) {
        const frame = stack[stack.length - 1];
        const values = frame.node.values || [];
        if (frame.next === values.length) {
          stack.pop();
          if (stack.length > 0) {
            const node = frame.node;
            const value = node.id !== null && node.id !== undefined
              ? { [node.id]: frame.out }
              : frame.out;
            stack[stack.length - 1].out.push(value);
          }
          continue;
        }
        const child = values[frame.next++];
        if (!child.values || child.values.length === 0) {
          frame.out.push(child.id === null || child.id === undefined ? [] : referenceOfNode(child));
        } else {
          stack.push({ node: child, out: [], next: 0 });
        }
      }
      return top.id !== null && top.id !== undefined ? [{ [top.id]: root.out }] : root.out;
    };

    if (nodes.length === 1) {
      return convert(nodes[0]);
    }
    return nodes.map(node => {
      const converted = convert(node);
      return node.id !== null && node.id !== undefined ? converted[0] : converted;
    });
  }
}

export default RecursiveLinks;
