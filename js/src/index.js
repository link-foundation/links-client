// Main export file for @link-foundation/links-client

export {
  default as LinkDBService,
  NULL_ADDRESS,
  DEFAULT_DB_FILE,
  checkNamedLinks,
  contentName,
  databaseFiles
} from './services/link-db-service.js';
export {
  default as AuthStorageService,
  USER_TYPE,
  TOKEN_TYPE,
  PASSWORD_TYPE
} from './services/auth-storage-service.js';
export {
  default as MenuStorageService,
  MENU_ITEM_TYPE,
  readMenuGraph
} from './services/menu-storage-service.js';

// Name-first references and type markers
export {
  isAddress,
  isReference,
  formatReference,
  formatLink,
  parseLinks,
  parseChanges
} from './references.js';
export { DEFAULT_TYPES_PATH, loadTypes, parseTypes, requireTypes } from './types.js';

// Re-export utilities
export { default as logger } from './utils/logger.js';

// Re-export universal recursive API
export { default as ILinks, isVariable } from './api/ilinks.js';
export { default as RecursiveLinks, SEQUENCE_TYPE, sequenceElementName } from './api/recursive-links.js';

// Re-export API routes (optional, for Express integration)
export { default as menuConfigRoutes } from './api/menu-config-routes.js';
export { default as authDataRoutes } from './api/auth-data-routes.js';
