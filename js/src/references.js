// references.js - Name-first references and parsing of clink output with links-notation
import { Parser, escapeReference } from 'links-notation';

/**
 * A reference points at a link. It is either a name (a string such as
 * `menu-item` or `'Главное меню'`) or, for anonymous links, the address clink
 * assigned (a positive integer). Names come first: a reference is only an
 * address when clink printed it without quotes and it consists of digits.
 *
 * @typedef {string|number} Reference
 */

const DIGITS = /^\d+$/;

/** clink reads an unquoted `*` as "any link" (address 4294967292), never as a name. */
const ANY_TOKEN = '*';

/**
 * Check whether a value is a link address (a non-negative safe integer).
 * @param {unknown} value - Value to check
 * @returns {boolean} - True for addresses
 */
export function isAddress(value) {
  return Number.isSafeInteger(value) && value >= 0;
}

/**
 * Check whether a value can be used as a reference.
 * @param {unknown} value - Value to check
 * @returns {boolean} - True for addresses and non-empty names
 */
export function isReference(value) {
  return isAddress(value) || (typeof value === 'string' && value.length > 0);
}

/**
 * Format a reference for a clink query.
 *
 * Names are quoted when links-notation needs it. Names made only of digits are
 * always quoted, so `'1'` stays the name "1" and is never read as address 1.
 * The name `*` is always quoted too: unquoted, clink reads it as "any link", so
 * deleting `*` would delete the first link in the database.
 * Names starting with `$` are rejected because clink prints them unquoted and
 * would read them back as variables.
 *
 * @param {Reference} reference - Name or address
 * @returns {string} - Reference text for a query
 */
export function formatReference(reference) {
  if (isAddress(reference)) {
    return String(reference);
  }
  if (typeof reference !== 'string' || reference.length === 0) {
    throw new TypeError(`Invalid link reference: ${String(reference)}`);
  }
  if (reference.startsWith('$')) {
    throw new TypeError(`Link names must not start with "$" (clink reads them as variables): ${reference}`);
  }
  if (DIGITS.test(reference) || reference === ANY_TOKEN) {
    return `'${reference}'`;
  }
  return escapeReference(reference);
}

/**
 * Read a reference from a parsed links-notation node.
 * @param {string} id - Reference text without quotes
 * @param {string|null} quote - Quote character the text was written with
 * @returns {Reference} - Address for unquoted digits, otherwise a name
 */
export function referenceFromText(id, quote = null) {
  if (!quote && DIGITS.test(id)) {
    const address = Number(id);
    if (Number.isSafeInteger(address)) {
      return address;
    }
  }
  return id;
}

function referenceOf(node) {
  return referenceFromText(node.id, node.quote);
}

function isLeaf(node) {
  return node.id !== null && node.id !== undefined && (!node.values || node.values.length === 0);
}

/**
 * Convert a parsed node into a doublet when it has the form `(id: source target)`.
 * @param {object} node - links-notation Link
 * @returns {{id: Reference, source: Reference, target: Reference}|null} - Link or null
 */
function toDoublet(node) {
  if (node.id === null || node.id === undefined || !node.values || node.values.length !== 2) {
    return null;
  }
  const [source, target] = node.values;
  if (!isLeaf(source) || !isLeaf(target)) {
    return null;
  }
  return { id: referenceOf(node), source: referenceOf(source), target: referenceOf(target) };
}

/**
 * Read one side of a change: `()` or `((id: source target))`.
 * @param {object} node - links-notation Link without an id
 * @returns {{matched: boolean, link: object|null}} - Whether the node is a side, and its link
 */
function changeSide(node) {
  if (node.id !== null && node.id !== undefined) {
    return { matched: false, link: null };
  }
  const values = node.values || [];
  if (values.length === 0) {
    return { matched: true, link: null };
  }
  if (values.length === 1) {
    const link = toDoublet(values[0]);
    return { matched: link !== null, link };
  }
  return { matched: false, link: null };
}

function parseDocument(output) {
  const parser = new Parser();
  try {
    return parser.parse(output);
  } catch (error) {
    // Fall back to reading line by line so that one unexpected line (a
    // warning, a stack trace) does not hide the links on the other lines.
    const nodes = [];
    for (const line of output.split('\n')) {
      if (!line.trim()) continue;
      try {
        nodes.push(...parser.parse(line));
      } catch (lineError) {
        // Not links notation: skip the line
      }
    }
    return nodes;
  }
}

/**
 * Parse the change records clink prints with `--changes`:
 * `() ((id: s t))` for a creation, `((id: s t)) ((id: s t))` for an update or a
 * match, and `((id: s t)) ()` for a deletion.
 *
 * @param {string} output - Raw clink output
 * @returns {Array<{before: object|null, after: object|null}>} - Changes in output order
 */
export function parseChanges(output) {
  if (!output || !output.trim()) {
    return [];
  }
  const changes = [];
  for (const node of parseDocument(output)) {
    if ((node.id === null || node.id === undefined) && node.values && node.values.length === 2) {
      const before = changeSide(node.values[0]);
      const after = changeSide(node.values[1]);
      if (before.matched && after.matched && (before.link || after.link)) {
        changes.push({ before: before.link, after: after.link });
      }
    }
  }
  return changes;
}

/**
 * Parse links from clink output.
 *
 * Plain lines `(id: source target)` (printed with `--after` or `--before`) are
 * returned as they are. A change record contributes the link it leaves behind,
 * or the deleted link for a deletion. Lines that are not links are skipped.
 *
 * @param {string} output - Raw clink output
 * @returns {Array<{id: Reference, source: Reference, target: Reference}>} - Parsed links
 */
export function parseLinks(output) {
  if (!output || !output.trim()) {
    return [];
  }
  const links = [];
  for (const node of parseDocument(output)) {
    const doublet = toDoublet(node);
    if (doublet) {
      links.push(doublet);
      continue;
    }
    if ((node.id === null || node.id === undefined) && node.values && node.values.length === 2) {
      const before = changeSide(node.values[0]);
      const after = changeSide(node.values[1]);
      if (before.matched && after.matched) {
        const link = after.link || before.link;
        if (link) links.push(link);
      }
    }
  }
  return links;
}

/**
 * Format a link as links notation, `(id: source target)`.
 * @param {{id: Reference, source: Reference, target: Reference}} link - Link
 * @returns {string} - Links notation
 */
export function formatLink(link) {
  return `(${formatReference(link.id)}: ${formatReference(link.source)} ${formatReference(link.target)})`;
}

/**
 * Parse a links-notation document into nodes (a thin wrapper over the parser).
 * @param {string} text - Links notation
 * @returns {Array<object>} - links-notation Link objects
 */
export function parseNotation(text) {
  return new Parser().parse(text);
}

export { referenceOf as referenceOfNode, isLeaf as isLeafNode };
