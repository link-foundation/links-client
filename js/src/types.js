// types.js - Type markers loaded from a links-notation (.lino) file
import { readFileSync } from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';
import { parseNotation, referenceOfNode, isLeafNode, formatReference } from './references.js';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

/** Path of the type markers shipped with the package. */
export const DEFAULT_TYPES_PATH = path.join(__dirname, 'types.lino');

/**
 * Parse type marker definitions written in links notation.
 *
 * Every top-level entry must be a named doublet `name: source target`, for
 * example `menu-item: type menu-item`. Anything else is rejected so that a
 * typo cannot silently drop a marker.
 *
 * @param {string} text - Links notation
 * @param {string} [origin] - File name used in error messages
 * @returns {Array<{id: string|number, source: string|number, target: string|number}>} - Marker links
 */
export function parseTypes(text, origin = 'types') {
  const links = [];
  for (const node of parseNotation(text)) {
    const values = node.values || [];
    if (node.id === null || node.id === undefined || values.length !== 2 || !values.every(isLeafNode)) {
      throw new Error(`${origin}: every type marker must be a doublet "name: source target"`);
    }
    const link = {
      id: referenceOfNode(node),
      source: referenceOfNode(values[0]),
      target: referenceOfNode(values[1])
    };
    // formatReference rejects names clink cannot store safely ("$x", empty)
    formatReference(link.id);
    formatReference(link.source);
    formatReference(link.target);
    links.push(link);
  }
  return links;
}

/**
 * Load type marker definitions from a .lino file.
 * @param {string} [typesPath] - Path to the file, defaults to the packaged types.lino
 * @returns {Array<{id: string|number, source: string|number, target: string|number}>} - Marker links
 */
export function loadTypes(typesPath = DEFAULT_TYPES_PATH) {
  const file = typesPath ?? DEFAULT_TYPES_PATH;
  return parseTypes(readFileSync(file, 'utf8'), file);
}

/**
 * Check that the markers a service needs are defined.
 * @param {Array<{id: string|number}>} types - Loaded markers
 * @param {Array<string>} required - Marker names
 * @param {string} [origin] - Where the markers came from, for the error message
 */
export function requireTypes(types, required, origin = 'types') {
  const names = new Set(types.map(link => link.id));
  const missing = required.filter(name => !names.has(name));
  if (missing.length > 0) {
    throw new Error(`${origin}: missing type marker(s) ${missing.join(', ')}`);
  }
}
