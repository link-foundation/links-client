// MenuStorageService.js - Service for storing menu configuration using link-cli
import fs from 'fs/promises';
import path from 'path';
import { fileURLToPath } from 'url';
import LinkDBService, { contentName, NULL_ADDRESS } from './link-db-service.js';
import logger from '../utils/logger.js';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

// Data directory for storing menu item content
const DATA_DIR = path.join(__dirname, '../../../data/menu-items');

/** Type marker of menu items, defined in types.lino. */
export const MENU_ITEM_TYPE = 'menu-item';

function isRoot(parentId) {
  return parentId === undefined || parentId === null || parentId === NULL_ADDRESS;
}

/**
 * Read the menu graph out of a list of links.
 *
 * - an item is an instance of the marker: `(name: menu-item name)`
 * - a parent relation is an anonymous doublet `(child parent)` between items
 *
 * Any shape is accepted, including an item that is its own parent and cycles.
 *
 * @param {Array<object>} links - All links
 * @returns {{items: Array<string|number>, relations: Array<object>, children: Map, parents: Map}} - Graph
 */
export function readMenuGraph(links) {
  const items = links
    .filter(link => link.source === MENU_ITEM_TYPE && link.target === link.id)
    .map(link => link.id);
  const itemSet = new Set(items);
  const relations = links.filter(link =>
    !itemSet.has(link.id) && itemSet.has(link.source) && itemSet.has(link.target)
  );
  const children = new Map();
  const parents = new Map();
  for (const relation of relations) {
    if (!children.has(relation.target)) children.set(relation.target, []);
    children.get(relation.target).push(relation);
    if (!parents.has(relation.source)) parents.set(relation.source, []);
    parents.get(relation.source).push(relation);
  }
  return { items, relations, children, parents };
}

/**
 * MenuStorageService - Store menu configurations using link-cli
 *
 * Architecture:
 * - Link-cli stores the items and the relations between them
 * - File system stores the actual menu item data (JSON files)
 *
 * Link schema (names, not numbers):
 * - `(menu-item: type menu-item)` is the type marker, loaded from types.lino
 * - `(menu-item-3f2a9c1b7d4e: menu-item menu-item-3f2a9c1b7d4e)` is an item;
 *   the name is derived from the item content
 * - `(child parent)` places an item under a parent; items without a parent
 *   are root items
 *
 * Menus are graphs: an item may have several parents, be its own parent, or
 * be part of a cycle. Traversals use a worklist and a visited set, so they
 * always terminate.
 */
class MenuStorageService {
  /**
   * @param {object} [options] - Options
   * @param {LinkDBService} [options.linkDB] - Link database to use
   * @param {string} [options.dbPath] - Database file when linkDB is not given
   * @param {string} [options.typesPath] - .lino file with the type markers
   * @param {string} [options.dataDir] - Directory for the item JSON files
   */
  constructor(options = {}) {
    this.linkDB = options.linkDB ?? new LinkDBService(options.dbPath, { typesPath: options.typesPath });
    this.linkDB.requireTypes([MENU_ITEM_TYPE]);
    this.dataDir = options.dataDir ?? DATA_DIR;
    this._dataDirReady = this.ensureDataDirectory();
    this._dataDirReady.catch(() => {});
  }

  /**
   * Ensure data directory exists
   */
  async ensureDataDirectory() {
    try {
      await fs.access(this.dataDir);
    } catch (error) {
      await fs.mkdir(this.dataDir, { recursive: true });
      logger.info('Created menu items data directory');
    }
  }

  /**
   * Generate a stable name from menu item content
   * @param {object} item - Menu item
   * @returns {string} - Item name, e.g. `menu-item-3f2a9c1b7d4e`
   */
  generateItemId(item) {
    return contentName(MENU_ITEM_TYPE, item);
  }

  _dataFile(itemId) {
    // encodeURIComponent keeps generated names as they are and stops a
    // name taken from a request from escaping the data directory.
    return path.join(this.dataDir, `${encodeURIComponent(String(itemId))}.json`);
  }

  /**
   * Save menu item data to file
   * @param {string} itemId - Item name
   * @param {object} item - Menu item data
   */
  async saveItemData(itemId, item) {
    await this._dataDirReady;
    await fs.writeFile(this._dataFile(itemId), JSON.stringify(item, null, 2), 'utf-8');
  }

  /**
   * Load menu item data from file
   * @param {string} itemId - Item name
   * @returns {Promise<object|null>} - Menu item or null
   */
  async loadItemData(itemId) {
    try {
      const data = await fs.readFile(this._dataFile(itemId), 'utf-8');
      return JSON.parse(data);
    } catch (error) {
      if (error.code === 'ENOENT') {
        return null;
      }
      throw error;
    }
  }

  /**
   * Write item instances and parent relations with one clink query.
   * @param {Array<string>} itemIds - Item names
   * @param {Array<{child: string, parent: string|number}>} relations - Parent relations
   */
  async _storeLinks(itemIds, relations) {
    await this.linkDB.ensureTypes();
    const links = await this.linkDB.readAllLinks();
    const known = new Set([...readMenuGraph(links).items, ...itemIds]);
    for (const { parent } of relations) {
      if (!known.has(parent)) {
        throw new Error(`Parent menu item ${String(parent)} does not exist`);
      }
    }
    const unique = [...new Set(itemIds)];
    // createLinks refuses names that are used by other links
    await this.linkDB.createLinks([
      ...unique.map(itemId => ({ id: itemId, source: MENU_ITEM_TYPE, target: itemId })),
      ...relations.map(({ child, parent }) => ({ source: child, target: parent }))
    ], { existing: links });
  }

  /**
   * Store a menu item with its parent relationship
   * @param {object} item - Menu item (must have label, icon, to/items)
   * @param {string|null} [parentId] - Parent item name; null, undefined or 0 for a root item
   * @returns {Promise<string>} - Item name
   */
  async storeMenuItem(item, parentId = null) {
    const itemId = this.generateItemId(item);

    // Create the item and, below a parent, the relation (itemId parentId);
    // the data file is written only once the links are accepted
    await this._storeLinks([itemId], isRoot(parentId) ? [] : [{ child: itemId, parent: parentId }]);
    await this.saveItemData(itemId, item);
    logger.info({ itemId, parentId }, 'Menu item stored in link database');

    return itemId;
  }

  /**
   * Store a complete menu structure. The input is walked with a worklist; an
   * item object that contains itself is stored once and linked again.
   * @param {Array<object>} menuItems - Menu items array
   * @param {string|null} [parentId] - Parent item name; null, undefined or 0 for root items
   * @returns {Promise<Array<string>>} - Names of the top-level items
   */
  async storeMenuStructure(menuItems, parentId = null) {
    const itemIds = [];
    const itemData = [];
    const relations = [];
    const topLevel = [];
    const seen = new WeakMap();
    const parent = isRoot(parentId) ? null : parentId;
    const stack = [...menuItems].reverse().map(item => ({ item, parent, top: true }));

    while (stack.length > 0) {
      const { item, parent: itemParent, top } = stack.pop();
      let itemId = item !== null && typeof item === 'object' ? seen.get(item) : undefined;
      const firstVisit = itemId === undefined;

      if (firstVisit) {
        // Create a copy without nested items for the link
        const itemWithoutChildren = { ...item };
        delete itemWithoutChildren.items;
        itemId = this.generateItemId(itemWithoutChildren);
        if (item !== null && typeof item === 'object') seen.set(item, itemId);
        itemIds.push(itemId);
        itemData.push(itemWithoutChildren);
      }

      if (top) topLevel.push(itemId);
      if (itemParent !== null) relations.push({ child: itemId, parent: itemParent });

      const children = item && Array.isArray(item.items) ? item.items : [];
      if (firstVisit) {
        for (let index = children.length - 1; index >= 0; index--) {
          stack.push({ item: children[index], parent: itemId, top: false });
        }
      }
    }

    // Data files are written only once the links are accepted
    await this._storeLinks(itemIds, relations);
    for (let index = 0; index < itemIds.length; index++) {
      await this.saveItemData(itemIds[index], itemData[index]);
    }
    return topLevel;
  }

  /**
   * Retrieve menu structure by building from links.
   *
   * Items are expanded depth-first in link order. An item reached again (it
   * has several parents or is part of a cycle) is listed as a reference with
   * `_ref: true` and without `items`. Without a parent, items that are only
   * reachable through a cycle are listed at the top level as well.
   *
   * @param {string|null} [parentId] - Parent item name; null, undefined or 0 for root items
   * @returns {Promise<Array<object>>} - Menu items
   */
  async getMenuStructure(parentId = null) {
    const graph = readMenuGraph(await this.linkDB.readAllLinks());
    const result = [];
    const visited = new Set();
    const nodes = [];
    const stack = [];

    const expand = (entries, into) => {
      for (let index = entries.length - 1; index >= 0; index--) {
        stack.push({ ...entries[index], into });
      }
    };
    const drain = async () => {
      while (stack.length > 0) {
        const { itemId, linkId, into } = stack.pop();
        const itemData = await this.loadItemData(itemId);
        if (!itemData) continue;
        const menuItem = { ...itemData, _linkId: linkId, _itemId: itemId };
        into.push(menuItem);
        if (visited.has(itemId)) {
          menuItem._ref = true;
          continue;
        }
        visited.add(itemId);
        const children = graph.children.get(itemId) || [];
        if (children.length > 0) {
          menuItem.items = [];
          nodes.push(menuItem);
          expand(children.map(link => ({ itemId: link.source, linkId: link.id })), menuItem.items);
        }
      }
    };

    if (isRoot(parentId)) {
      const roots = graph.items.filter(itemId => !graph.parents.has(itemId));
      expand(roots.map(itemId => ({ itemId, linkId: itemId })), result);
      await drain();
      // Items that only cycles lead to have no root above them
      for (const itemId of graph.items) {
        if (!visited.has(itemId)) {
          expand([{ itemId, linkId: itemId }], result);
          await drain();
        }
      }
    } else {
      visited.add(parentId);
      const children = graph.children.get(parentId) || [];
      expand(children.map(link => ({ itemId: link.source, linkId: link.id })), result);
      await drain();
    }

    // Children without data files are skipped, which can leave empty lists
    for (const node of nodes) {
      if (node.items.length === 0) delete node.items;
    }

    return result;
  }

  /**
   * Get all menu items (flat list): one entry per placement, so an item with
   * two parents is listed twice. Root items have `_parentId: null`.
   * @returns {Promise<Array<object>>} - All menu items
   */
  async getAllMenuItems() {
    const graph = readMenuGraph(await this.linkDB.readAllLinks());
    const items = [];

    for (const itemId of graph.items) {
      const itemData = await this.loadItemData(itemId);
      if (!itemData) continue;
      const placements = graph.parents.get(itemId) || [];
      if (placements.length === 0) {
        items.push({ ...itemData, _linkId: itemId, _itemId: itemId, _parentId: null });
      }
      for (const link of placements) {
        items.push({ ...itemData, _linkId: link.id, _itemId: itemId, _parentId: link.target });
      }
    }

    return items;
  }

  /**
   * Delete a menu item and everything below it. Cycles are followed once.
   *
   * Only menu items are deleted: for any other name (such as a type marker,
   * whose deletion would cascade to every instance) nothing is deleted.
   *
   * @param {string} itemId - Item name
   * @returns {Promise<boolean>} - false when itemId is not a menu item
   */
  async deleteMenuItem(itemId) {
    const graph = readMenuGraph(await this.linkDB.readAllLinks());
    if (!graph.items.includes(itemId)) {
      return false;
    }

    // Collect the item and its descendants with a worklist and a visited set
    const toDelete = [];
    const visited = new Set([itemId]);
    const worklist = [itemId];
    while (worklist.length > 0) {
      const current = worklist.pop();
      toDelete.push(current);
      for (const link of graph.children.get(current) || []) {
        if (!visited.has(link.source)) {
          visited.add(link.source);
          worklist.push(link.source);
        }
      }
    }

    // Deleting an item also deletes the relations that refer to it (clink
    // removes links that refer to a deleted link); sweep any that are left.
    for (const current of toDelete) {
      await this.linkDB.deleteLink(current);
    }
    const deleted = new Set(toDelete);
    const leftovers = (await this.linkDB.readAllLinks()).filter(link =>
      deleted.has(link.source) || deleted.has(link.target)
    );
    for (const link of leftovers) {
      await this.linkDB.deleteLink(link.id);
    }

    // Delete item data files
    for (const current of toDelete) {
      try {
        await fs.unlink(this._dataFile(current));
      } catch (error) {
        logger.warn({ itemId: current, error: error.message }, 'Failed to delete item data file');
      }
    }

    return true;
  }

  /**
   * Clear all menu data
   * @returns {Promise<boolean>} - Success
   */
  async clearAllMenus() {
    // Clear link database
    await this.linkDB.clearDatabase();

    // Clear all menu item files
    try {
      const files = await fs.readdir(this.dataDir);
      for (const file of files) {
        if (file.endsWith('.json')) {
          await fs.unlink(path.join(this.dataDir, file));
        }
      }
    } catch (error) {
      logger.warn({ error: error.message }, 'Failed to clear menu data files');
    }

    return true;
  }

  /**
   * Get statistics about stored menu data
   * @returns {Promise<object>} - Statistics
   */
  async getStatistics() {
    await this._dataDirReady;
    const allLinks = await this.linkDB.readAllLinks();
    const graph = readMenuGraph(allLinks);
    const files = await fs.readdir(this.dataDir);
    const jsonFiles = files.filter(f => f.endsWith('.json'));

    return {
      totalLinks: allLinks.length,
      totalFiles: jsonFiles.length,
      rootItems: graph.items.filter(itemId => !graph.parents.has(itemId)).length
    };
  }
}

export default MenuStorageService;
