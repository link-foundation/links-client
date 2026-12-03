/**
 * A reference to a link: a name such as `menu-item` or `user_42`, or the
 * numeric address clink assigned to an anonymous link. Names made of digits
 * (`'2'`) are names, not addresses.
 */
export type Reference = string | number;

/** A doublet `(id: source target)`. */
export interface Link {
  id: Reference;
  source: Reference;
  target: Reference;
}

/** A link to create: named when `id` is given, anonymous otherwise. */
export interface LinkSpec {
  id?: string | null;
  source: Reference;
  target: Reference;
}

export interface LinkChange { before: Link | null; after: Link | null }

export interface QueryOptions {
  before?: boolean;
  changes?: boolean;
  after?: boolean;
  trace?: boolean;
  autoCreateMissingReferences?: boolean;
}

export interface LinkDBServiceOptions {
  /** Let create and update create missing references as point links (default: true). */
  autoCreateMissingReferences?: boolean;
  /** .lino file with the type markers (default: the packaged types.lino). */
  typesPath?: string;
  /** clink executable (default: `clink`). */
  clinkPath?: string;
}

/** Address 0: NULL ("no link") in clink. It is never a wildcard and cannot be stored. */
export const NULL_ADDRESS: 0;
export const DEFAULT_DB_FILE: string;
export const DEFAULT_TYPES_PATH: string;

export function contentName(prefix: string, content: unknown): string;
export function databaseFiles(dbPath: string): string[];
export function checkNamedLinks(links: readonly LinkSpec[], existing: readonly Link[]): Link[];

export function isAddress(value: unknown): boolean;
export function isReference(value: unknown): boolean;
export function formatReference(reference: Reference): string;
export function formatLink(link: Link): string;
export function parseLinks(output: string): Link[];
export function parseChanges(output: string): LinkChange[];

export function parseTypes(text: string, origin?: string): Link[];
export function loadTypes(typesPath?: string): Link[];
export function requireTypes(types: readonly Link[], required: readonly string[], origin?: string): void;

export class LinkDBService {
  constructor(dbPath?: string | null, options?: LinkDBServiceOptions);
  dbPath: string;
  typesPath: string;
  types: Link[];
  autoCreateMissingReferences: boolean;
  clinkPath: string;
  executeQuery(query: string, options?: QueryOptions): Promise<string>;
  parseLinks(output: string): Link[];
  parseChanges(output: string): LinkChange[];
  createLink(source: Reference, target: Reference): Promise<Link>;
  createNamedLink(name: string, source: Reference, target: Reference): Promise<Link>;
  createLinks(links: readonly LinkSpec[], options?: { existing?: readonly Link[] }): Promise<Array<Link | null>>;
  readAllLinks(): Promise<Link[]>;
  readLink(id: Reference): Promise<Link | null>;
  /** Map addresses of named links to their names; rejects addresses that do not exist. */
  resolveAddresses(references: readonly Reference[], existing?: readonly Link[] | null): Promise<Map<number, Reference>>;
  findLinks(restriction?: Partial<Link>): Promise<Link[]>;
  updateLink(id: Reference, newSource: Reference, newTarget: Reference): Promise<Link | null>;
  deleteLink(id: Reference): Promise<boolean>;
  ensureTypes(options?: { force?: boolean }): Promise<Array<Link | null>>;
  requireTypes(names: readonly string[]): void;
  createInstance(type: string, name: string): Promise<Link>;
  getInstances(type: string, links?: readonly Link[] | null): Promise<Link[]>;
  storeMenuItem(menuItem: MenuItem): Promise<string>;
  getAllMenuItems(): Promise<Link[]>;
  deleteMenuItem(linkId: Reference): Promise<boolean>;
  removeDatabase(): Promise<void>;
  clearDatabase(): Promise<boolean>;
}

export interface MenuItem {
  label?: string;
  icon?: string;
  to?: string;
  items?: MenuItem[];
  [key: string]: unknown;
}

export interface StoredMenuItem extends MenuItem {
  /** The item name for a root item, otherwise the relation link `(child parent)`. */
  _linkId: Reference;
  /** The item name, e.g. `menu-item-3f2a9c1b7d4e`. */
  _itemId: string;
  _parentId?: string | null;
  /** Set on an item that was already listed higher up (a cycle or a second parent). */
  _ref?: true;
  items?: StoredMenuItem[];
}

export interface MenuGraph {
  items: Reference[];
  relations: Link[];
  children: Map<Reference, Link[]>;
  parents: Map<Reference, Link[]>;
}

export const MENU_ITEM_TYPE: 'menu-item';
export function readMenuGraph(links: readonly Link[]): MenuGraph;

export interface MenuStorageServiceOptions {
  linkDB?: LinkDBService;
  dbPath?: string;
  typesPath?: string;
  dataDir?: string;
}

/** A root parent: null, undefined or the NULL address 0. */
export type MenuParent = string | null | undefined | 0;

export class MenuStorageService {
  constructor(options?: MenuStorageServiceOptions);
  linkDB: LinkDBService;
  dataDir: string;
  ensureDataDirectory(): Promise<void>;
  generateItemId(item: MenuItem): string;
  saveItemData(itemId: string, item: MenuItem): Promise<void>;
  loadItemData(itemId: string): Promise<MenuItem | null>;
  storeMenuItem(item: MenuItem, parentId?: MenuParent): Promise<string>;
  storeMenuStructure(menuItems: MenuItem[], parentId?: MenuParent): Promise<string[]>;
  getMenuStructure(parentId?: MenuParent): Promise<StoredMenuItem[]>;
  getAllMenuItems(): Promise<StoredMenuItem[]>;
  deleteMenuItem(itemId: string): Promise<boolean>;
  clearAllMenus(): Promise<boolean>;
  getStatistics(): Promise<{ totalLinks: number; totalFiles: number; rootItems: number }>;
}

export interface UserData {
  username?: string;
  email?: string;
  profile?: Record<string, unknown>;
  [key: string]: unknown;
}

export interface StoredUser extends UserData {
  userId: string;
  createdAt: string;
  updatedAt?: string;
}

export interface TokenData {
  apiKey?: string;
  permissions?: string[];
  expiresAt?: string;
  [key: string]: unknown;
}

export interface StoredToken extends TokenData {
  tokenId: string;
  userId: string;
  createdAt: string;
}

export interface PasswordData {
  hash: string;
  salt: string;
  algorithm?: string;
  iterations?: number;
  [key: string]: unknown;
}

export interface StoredPassword extends PasswordData {
  passwordId: string;
  userId: string;
  createdAt: string;
}

export interface StorageStatistics {
  totalLinks: number;
  users: { links: number; files: number };
  tokens: { links: number; files: number };
  passwords: { links: number; files: number };
}

export const USER_TYPE: 'user';
export const TOKEN_TYPE: 'token';
export const PASSWORD_TYPE: 'password';

export interface AuthStorageServiceOptions {
  linkDB?: LinkDBService;
  /** Directory for auth.links and the JSON files. */
  dataDir?: string;
  /** Database file (default: `{dataDir}/auth.links`). */
  dbPath?: string;
  typesPath?: string;
}

export class AuthStorageService {
  constructor(options?: AuthStorageServiceOptions);
  linkDB: LinkDBService;
  dataDir: string;
  ensureDataDirectories(): Promise<void>;
  generateId(content: object, prefix?: string): string;
  saveData(dir: string, id: string, data: object): Promise<void>;
  loadData(dir: string, id: string): Promise<Record<string, unknown> | null>;
  createUser(userData: UserData): Promise<StoredUser>;
  getUser(userId: string): Promise<StoredUser | null>;
  getAllUsers(): Promise<StoredUser[]>;
  updateUser(userId: string, updates: Partial<UserData>): Promise<StoredUser>;
  /** Resolves to false and deletes nothing when the name is not a user. */
  deleteUser(userId: string): Promise<boolean>;
  createToken(userId: string, tokenData: TokenData): Promise<StoredToken>;
  getToken(tokenId: string): Promise<StoredToken | null>;
  getUserTokens(userId: string): Promise<StoredToken[]>;
  /** Resolves to false and deletes nothing when the name is not a token. */
  deleteToken(tokenId: string): Promise<boolean>;
  setPassword(userId: string, passwordData: PasswordData): Promise<StoredPassword>;
  getUserPassword(userId: string): Promise<StoredPassword | null>;
  getUserPasswords(userId: string): Promise<StoredPassword[]>;
  /** Resolves to false and deletes nothing when the name is not a password. */
  deletePassword(passwordId: string): Promise<boolean>;
  getStatistics(): Promise<StorageStatistics>;
  clearAllAuthData(): Promise<boolean>;
  findUserByUsername(username: string): Promise<StoredUser | null>;
  findUserByEmail(email: string): Promise<StoredUser | null>;
  findTokenByApiKey(apiKey: string): Promise<StoredToken | null>;
}

/** A clink variable such as `$any`: it matches any reference. */
export type Variable = `$${string}`;

export function isVariable(value: unknown): value is Variable;

export interface LinksConstants {
  Continue: symbol;
  Break: symbol;
  /** Address 0, "no link": a restriction that contains it matches nothing. */
  Null: 0;
  /** A variable that matches any reference. */
  Any: '$any';
}

export type RestrictionElement = Reference | Variable;
export type LinkRestriction =
  | readonly [RestrictionElement]
  | readonly [RestrictionElement, RestrictionElement]
  | readonly [RestrictionElement, RestrictionElement, RestrictionElement];
/** `[source, target]`, or `[id, source, target]` where `id` is a name, `Any`, `Null` or null. */
export type LinkSubstitution =
  | readonly [Reference, Reference]
  | readonly [string | 0 | null, Reference, Reference];
export type LinkHandler = (link: Link) => symbol | void | Promise<symbol | void>;
export type LinkChangeHandler = (change: LinkChange) => void | Promise<void>;

export interface ILinksOptions extends LinkDBServiceOptions {
  linkDB?: LinkDBService;
}

export class ILinks {
  constructor(dbPath?: string | null, options?: ILinksOptions);
  db: LinkDBService;
  constants: LinksConstants;
  getConstants(): LinksConstants;
  count(restriction?: LinkRestriction | null): Promise<number>;
  each(restriction?: LinkRestriction | null, handler?: LinkHandler | null): Promise<symbol>;
  create(substitution: LinkSubstitution, handler?: LinkChangeHandler | null): Promise<Reference>;
  update(restriction: LinkRestriction, substitution: LinkSubstitution, handler?: LinkChangeHandler | null): Promise<Reference>;
  delete(restriction: LinkRestriction, handler?: LinkChangeHandler | null): Promise<Reference>;
}

export type NestedLinkValue = Reference | NestedLinkArray | NestedLinkObject;
export type NestedLinkArray = NestedLinkValue[];
export type NestedLinkObject = { [reference: string]: NestedLinkArray };
/** What a stored reference reads back as: a reference, a doublet `[s, t]` or a sequence. */
export type NestedReadValue = Reference | NestedReadValue[];

export const SEQUENCE_TYPE: 'sequence';
export function sequenceElementName(sequence: string, position: number): string;

export class RecursiveLinks {
  constructor(dbPath?: string | null, options?: ILinksOptions);
  links: ILinks;
  db: LinkDBService;
  getLinks(): ILinks;
  /** Doublets become anonymous links (their addresses are returned), longer arrays sequences (their names). */
  createFromNestedArray(nestedArray: NestedLinkArray[]): Promise<Reference[]>;
  /** Each key names a doublet or a sequence; returns key to reference. */
  createFromNestedObject(nestedObject: NestedLinkObject): Promise<Record<string, Reference>>;
  createSequence(elements: readonly Reference[], name?: string | null): Promise<string>;
  readSequence(sequence: string, links?: readonly Link[] | null): Promise<Reference[] | null>;
  /** Expands each link once; a repeat is the same value as its first expansion, a cycle stays a reference. */
  readAsNested(reference: Reference): Promise<NestedReadValue>;
  readAsNestedArray(restriction?: LinkRestriction | null): Promise<Reference[][]>;
  toLinksNotation(input: NestedLinkArray | NestedLinkObject | Reference): string;
  parseLinksNotation(notation: string): NestedLinkValue;
}

export interface Logger {
  debug(contextOrMessage: unknown, message?: string): void;
  info(contextOrMessage: unknown, message?: string): void;
  warn(contextOrMessage: unknown, message?: string): void;
  error(contextOrMessage: unknown, message?: string): void;
}

export const logger: Logger;

/** Express router factory. The return type is structural to avoid requiring @types/express. */
export function menuConfigRoutes(): { use: (...args: unknown[]) => unknown };
export const authDataRoutes: { use: (...args: unknown[]) => unknown };
