// AuthStorageService.js - Service for storing authentication data using link-cli
import fs from 'fs/promises';
import path from 'path';
import { fileURLToPath } from 'url';
import crypto from 'crypto';
import LinkDBService from './link-db-service.js';
import logger from '../utils/logger.js';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

// Data directories for storing authentication data
const DATA_DIR = path.join(__dirname, '../../../data/auth-data');

/** Type markers of the stored entities, defined in types.lino. */
export const USER_TYPE = 'user';
export const TOKEN_TYPE = 'token';
export const PASSWORD_TYPE = 'password';

/**
 * AuthStorageService - Store authentication data using link-cli
 *
 * Architecture:
 * - Link-cli stores entities and relationships between them
 * - File system stores the actual data (JSON files)
 * - Links are named after the entities they stand for
 *
 * Link schemas (names, not numbers; the markers come from types.lino):
 * 1. Users: (user_42: user user_42) - an instance of the `user` marker
 * 2. Tokens: (token_7: token token_7) and (token_7 user_42) - token belongs to user
 * 3. Passwords: (pwd_9: password pwd_9) and (pwd_9 user_42) - password belongs to user
 *
 * File storage:
 * - data/auth-data/users/{userId}.json - user profile data
 * - data/auth-data/tokens/{tokenId}.json - token data
 * - data/auth-data/passwords/{passwordId}.json - hashed password data
 */
class AuthStorageService {
  /**
   * @param {object} [options] - Options
   * @param {LinkDBService} [options.linkDB] - Link database to use
   * @param {string} [options.dataDir] - Directory for auth.links and the JSON files
   * @param {string} [options.dbPath] - Database file, defaults to {dataDir}/auth.links
   * @param {string} [options.typesPath] - .lino file with the type markers
   */
  constructor(options = {}) {
    this.dataDir = options.dataDir ?? DATA_DIR;
    this.usersDir = path.join(this.dataDir, 'users');
    this.tokensDir = path.join(this.dataDir, 'tokens');
    this.passwordsDir = path.join(this.dataDir, 'passwords');
    this.linkDB = options.linkDB ?? new LinkDBService(
      options.dbPath ?? path.join(this.dataDir, 'auth.links'),
      { typesPath: options.typesPath }
    );
    this.linkDB.requireTypes([USER_TYPE, TOKEN_TYPE, PASSWORD_TYPE]);
    this._directoriesReady = this.ensureDataDirectories();
    this._directoriesReady.catch(() => {});
  }

  /**
   * Ensure all data directories exist
   */
  async ensureDataDirectories() {
    const dirs = [this.dataDir, this.usersDir, this.tokensDir, this.passwordsDir];

    for (const dir of dirs) {
      try {
        await fs.access(dir);
      } catch (error) {
        await fs.mkdir(dir, { recursive: true });
        logger.info({ dir }, 'Created auth data directory');
      }
    }
  }

  /**
   * Generate a unique ID, used as the link name. Random bytes keep two equal
   * requests in the same millisecond apart: creating a named link that already
   * exists is a no-op, so they would share one entity otherwise.
   * @param {object} content - Content object
   * @param {string} prefix - ID prefix (e.g., 'user', 'token', 'pwd')
   * @returns {string} - Unique ID
   */
  generateId(content, prefix = '') {
    const contentStr = JSON.stringify(content) + Date.now() + crypto.randomBytes(8).toString('hex');
    const hash = crypto.createHash('sha256').update(contentStr).digest('hex');
    const numericId = parseInt(hash.substring(0, 12), 16);
    return prefix ? `${prefix}_${numericId}` : numericId.toString();
  }

  _dataFile(dir, id) {
    // Ids can come from requests: keep them inside the data directory
    return path.join(dir, `${encodeURIComponent(String(id))}.json`);
  }

  /**
   * Save data to file
   * @param {string} dir - Directory
   * @param {string} id - Item ID
   * @param {object} data - Data to save
   */
  async saveData(dir, id, data) {
    await this._directoriesReady;
    await fs.writeFile(this._dataFile(dir, id), JSON.stringify(data, null, 2), 'utf-8');
  }

  /**
   * Load data from file
   * @param {string} dir - Directory
   * @param {string} id - Item ID
   * @returns {Promise<object|null>} - Data or null
   */
  async loadData(dir, id) {
    try {
      const data = await fs.readFile(this._dataFile(dir, id), 'utf-8');
      return JSON.parse(data);
    } catch (error) {
      if (error.code === 'ENOENT') {
        return null;
      }
      throw error;
    }
  }

  async _removeFile(dir, id, kind) {
    try {
      await fs.unlink(this._dataFile(dir, id));
      logger.info({ [kind]: id }, `${kind} deleted`);
    } catch (error) {
      logger.warn({ [kind]: id, error: error.message }, `Failed to delete ${kind} data file`);
    }
  }

  /**
   * Store an instance `(id: type id)` and, when owned, the relation `(id owner)`.
   * @param {string} type - Type marker
   * @param {string} id - Instance name
   * @param {string|null} owner - Owning user, if any
   */
  async _storeEntity(type, id, owner = null) {
    await this.linkDB.ensureTypes();
    if (owner !== null) {
      const user = await this.linkDB.readLink(owner);
      if (!user || user.source !== USER_TYPE || user.target !== owner) {
        throw new Error(`User ${owner} not found`);
      }
    }
    const links = [{ id, source: type, target: id }];
    if (owner !== null) links.push({ source: id, target: owner });
    await this.linkDB.createLinks(links);
  }

  /**
   * Whether `id` is an instance `(id: type id)` of `type`.
   * @param {string} type - Type marker
   * @param {string} id - Entity name
   * @returns {Promise<boolean>}
   */
  async _isInstance(type, id) {
    const link = await this.linkDB.readLink(id);
    return Boolean(link && link.source === type && link.target === id);
  }

  /**
   * Delete an instance of `type` and the relations that refer to it.
   * Deletes nothing when `id` is not an instance of `type`: clink deletes
   * cascade, so deleting a type marker such as `user` would delete every
   * user, and `type` every marker.
   * @param {string} type - Type marker
   * @param {string} id - Entity name
   * @returns {Promise<boolean>} - false when `id` is not an instance of `type`
   */
  async _deleteEntity(type, id) {
    if (!(await this._isInstance(type, id))) {
      return false;
    }
    // clink deletes the links that refer to a deleted link; sweep any left over
    await this.linkDB.deleteLink(id);
    const leftovers = (await this.linkDB.readAllLinks()).filter(link => link.source === id || link.target === id);
    for (const link of leftovers) {
      await this.linkDB.deleteLink(link.id);
    }
    return true;
  }

  /**
   * Names of the instances of `type` that belong to `owner`.
   * @param {string} type - Type marker
   * @param {string} owner - User name
   * @returns {Promise<Array<string>>} - Entity names
   */
  async _ownedBy(type, owner) {
    const links = await this.linkDB.readAllLinks();
    const instances = new Set((await this.linkDB.getInstances(type, links)).map(link => link.id));
    return links
      .filter(link => link.target === owner && instances.has(link.source) && link.id !== link.source)
      .map(link => link.source);
  }

  // ==================== USER OPERATIONS ====================

  /**
   * Create a new user
   * @param {object} userData - User data (username, email, profile, etc.)
   * @returns {Promise<object>} - Created user with ID
   */
  async createUser(userData) {
    const userId = this.generateId(userData, 'user');

    // Save user data to file
    const userDataWithId = { ...userData, userId, createdAt: new Date().toISOString() };
    await this.saveData(this.usersDir, userId, userDataWithId);

    // Create link: (userId: user userId)
    try {
      await this._storeEntity(USER_TYPE, userId);
      logger.info({ userId }, 'User created in link database');
    } catch (error) {
      logger.error({ userId, error: error.message }, 'Failed to create user link');
      await this._removeFile(this.usersDir, userId, 'userId');
      throw error;
    }

    return userDataWithId;
  }

  /**
   * Get user by ID
   * @param {string} userId - User ID
   * @returns {Promise<object|null>} - User data or null
   */
  async getUser(userId) {
    return await this.loadData(this.usersDir, userId);
  }

  /**
   * Get all users: one entry per `user` instance in the link database
   * @returns {Promise<Array<object>>} - Array of users
   */
  async getAllUsers() {
    const userLinks = await this.linkDB.getInstances(USER_TYPE);

    const users = [];
    for (const link of userLinks) {
      const userData = await this.loadData(this.usersDir, link.id);
      if (userData) {
        users.push(userData);
      }
    }

    return users;
  }

  /**
   * Update user data
   * @param {string} userId - User ID
   * @param {object} updates - Data to update
   * @returns {Promise<object>} - Updated user data
   */
  async updateUser(userId, updates) {
    const existingUser = await this.getUser(userId);
    if (!existingUser) {
      throw new Error(`User ${userId} not found`);
    }

    const updatedUser = {
      ...existingUser,
      ...updates,
      userId, // Preserve userId
      updatedAt: new Date().toISOString()
    };

    await this.saveData(this.usersDir, userId, updatedUser);
    logger.info({ userId }, 'User updated');

    return updatedUser;
  }

  /**
   * Delete user and all associated data (tokens, passwords)
   * @param {string} userId - User ID
   * @returns {Promise<boolean>} - false (nothing deleted) when `userId` is not a user
   */
  async deleteUser(userId) {
    if (!(await this._isInstance(USER_TYPE, userId))) {
      return false;
    }

    // Delete user's tokens
    const userTokens = await this.getUserTokens(userId);
    for (const token of userTokens) {
      await this.deleteToken(token.tokenId);
    }

    // Delete user's passwords
    const userPasswords = await this.getUserPasswords(userId);
    for (const pwd of userPasswords) {
      await this.deletePassword(pwd.passwordId);
    }

    // Delete user link
    await this._deleteEntity(USER_TYPE, userId);

    // Delete user data file
    await this._removeFile(this.usersDir, userId, 'userId');

    return true;
  }

  // ==================== TOKEN OPERATIONS ====================

  /**
   * Create a new token for a user
   * @param {string} userId - User ID
   * @param {object} tokenData - Token data (apiKey, permissions, expiresAt, etc.)
   * @returns {Promise<object>} - Created token with ID
   */
  async createToken(userId, tokenData) {
    const tokenId = this.generateId(tokenData, 'token');

    // Save token data to file
    const tokenDataWithId = {
      ...tokenData,
      tokenId,
      userId,
      createdAt: new Date().toISOString()
    };
    await this.saveData(this.tokensDir, tokenId, tokenDataWithId);

    // Create links: (tokenId: token tokenId) and (tokenId userId)
    try {
      await this._storeEntity(TOKEN_TYPE, tokenId, userId);
      logger.info({ tokenId, userId }, 'Token created in link database');
    } catch (error) {
      logger.error({ tokenId, userId, error: error.message }, 'Failed to create token link');
      await this._removeFile(this.tokensDir, tokenId, 'tokenId');
      throw error;
    }

    return tokenDataWithId;
  }

  /**
   * Get token by ID
   * @param {string} tokenId - Token ID
   * @returns {Promise<object|null>} - Token data or null
   */
  async getToken(tokenId) {
    return await this.loadData(this.tokensDir, tokenId);
  }

  /**
   * Get all tokens for a user: tokens linked to the user by `(tokenId userId)`
   * @param {string} userId - User ID
   * @returns {Promise<Array<object>>} - Array of tokens
   */
  async getUserTokens(userId) {
    const tokens = [];
    for (const tokenId of await this._ownedBy(TOKEN_TYPE, userId)) {
      const tokenData = await this.loadData(this.tokensDir, tokenId);
      if (tokenData) {
        tokens.push(tokenData);
      }
    }
    return tokens;
  }

  /**
   * Delete a token
   * @param {string} tokenId - Token ID
   * @returns {Promise<boolean>} - false (nothing deleted) when `tokenId` is not a token
   */
  async deleteToken(tokenId) {
    // Delete token links
    if (!(await this._deleteEntity(TOKEN_TYPE, tokenId))) {
      return false;
    }

    // Delete token data file
    await this._removeFile(this.tokensDir, tokenId, 'tokenId');

    return true;
  }

  // ==================== PASSWORD OPERATIONS ====================

  /**
   * Create/update password for a user
   * @param {string} userId - User ID
   * @param {object} passwordData - Password data (hash, salt, algorithm)
   * @returns {Promise<object>} - Created/updated password with ID
   */
  async setPassword(userId, passwordData) {
    // First, delete existing passwords for this user
    const existingPasswords = await this.getUserPasswords(userId);
    for (const pwd of existingPasswords) {
      await this.deletePassword(pwd.passwordId);
    }

    // Create new password
    const passwordId = this.generateId(passwordData, 'pwd');

    // Save password data to file
    const passwordDataWithId = {
      ...passwordData,
      passwordId,
      userId,
      createdAt: new Date().toISOString()
    };
    await this.saveData(this.passwordsDir, passwordId, passwordDataWithId);

    // Create links: (passwordId: password passwordId) and (passwordId userId)
    try {
      await this._storeEntity(PASSWORD_TYPE, passwordId, userId);
      logger.info({ passwordId, userId }, 'Password created in link database');
    } catch (error) {
      logger.error({ passwordId, userId, error: error.message }, 'Failed to create password link');
      await this._removeFile(this.passwordsDir, passwordId, 'passwordId');
      throw error;
    }

    return passwordDataWithId;
  }

  /**
   * Get password for a user
   * @param {string} userId - User ID
   * @returns {Promise<object|null>} - Password data or null
   */
  async getUserPassword(userId) {
    const passwords = await this.getUserPasswords(userId);
    // Return the most recent password (should only be one)
    return passwords.length > 0 ? passwords[0] : null;
  }

  /**
   * Get all passwords for a user (for migration/history)
   * @param {string} userId - User ID
   * @returns {Promise<Array<object>>} - Array of passwords
   */
  async getUserPasswords(userId) {
    const passwords = [];
    for (const passwordId of await this._ownedBy(PASSWORD_TYPE, userId)) {
      const passwordData = await this.loadData(this.passwordsDir, passwordId);
      if (passwordData) {
        passwords.push(passwordData);
      }
    }
    return passwords;
  }

  /**
   * Delete a password
   * @param {string} passwordId - Password ID
   * @returns {Promise<boolean>} - false (nothing deleted) when `passwordId` is not a password
   */
  async deletePassword(passwordId) {
    // Delete password links
    if (!(await this._deleteEntity(PASSWORD_TYPE, passwordId))) {
      return false;
    }

    // Delete password data file
    await this._removeFile(this.passwordsDir, passwordId, 'passwordId');

    return true;
  }

  // ==================== STATISTICS & UTILITIES ====================

  /**
   * Get statistics about stored authentication data
   * @returns {Promise<object>} - Statistics
   */
  async getStatistics() {
    const allLinks = await this.linkDB.readAllLinks();
    const count = async type => (await this.linkDB.getInstances(type, allLinks)).length;

    const jsonFiles = dir => fs.readdir(dir).then(files => files.filter(f => f.endsWith('.json'))).catch(() => []);
    const userFiles = await jsonFiles(this.usersDir);
    const tokenFiles = await jsonFiles(this.tokensDir);
    const passwordFiles = await jsonFiles(this.passwordsDir);

    return {
      totalLinks: allLinks.length,
      users: {
        links: await count(USER_TYPE),
        files: userFiles.length
      },
      tokens: {
        links: await count(TOKEN_TYPE),
        files: tokenFiles.length
      },
      passwords: {
        links: await count(PASSWORD_TYPE),
        files: passwordFiles.length
      }
    };
  }

  /**
   * Clear all authentication data (DANGEROUS - use with caution)
   * @returns {Promise<boolean>} - Success
   */
  async clearAllAuthData() {
    logger.warn('Clearing ALL authentication data - this is irreversible!');

    // Clear link database
    await this.linkDB.clearDatabase();

    // Clear all data files
    const dirs = [this.usersDir, this.tokensDir, this.passwordsDir];

    for (const dir of dirs) {
      try {
        const files = await fs.readdir(dir);
        for (const file of files) {
          if (file.endsWith('.json')) {
            await fs.unlink(path.join(dir, file));
          }
        }
        logger.info({ dir }, 'Cleared auth data directory');
      } catch (error) {
        logger.warn({ dir, error: error.message }, 'Failed to clear auth data directory');
      }
    }

    return true;
  }

  /**
   * Find user by username (requires scanning all users)
   * @param {string} username - Username to search for
   * @returns {Promise<object|null>} - User data or null
   */
  async findUserByUsername(username) {
    const allUsers = await this.getAllUsers();
    return allUsers.find(user => user.username === username) || null;
  }

  /**
   * Find user by email (requires scanning all users)
   * @param {string} email - Email to search for
   * @returns {Promise<object|null>} - User data or null
   */
  async findUserByEmail(email) {
    const allUsers = await this.getAllUsers();
    return allUsers.find(user => user.email === email) || null;
  }

  /**
   * Find token by API key (requires scanning all tokens)
   * @param {string} apiKey - API key to search for
   * @returns {Promise<object|null>} - Token data or null
   */
  async findTokenByApiKey(apiKey) {
    try {
      for (const link of await this.linkDB.getInstances(TOKEN_TYPE)) {
        const tokenData = await this.loadData(this.tokensDir, link.id);
        if (tokenData && tokenData.apiKey === apiKey) {
          return tokenData;
        }
      }
    } catch (error) {
      logger.warn({ error: error.message }, 'Error searching for token by API key');
    }

    return null;
  }
}

export default AuthStorageService;
