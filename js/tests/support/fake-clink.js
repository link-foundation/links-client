// fake-clink.js - In-memory stand-in for clink 5.x, for tests that must run without clink.
//
// It understands the query forms LinkDBService sends and copies the clink 5.6.0
// behaviour recorded in experiments/evidence (see the README there):
// - links are unique doublets; names are kept next to addresses;
// - address 0 is NULL: it matches nothing and cannot be stored;
// - a missing *name* in the index position of a restriction matches every link,
//   a missing *address* matches nothing;
// - create with --auto-create-missing-references makes missing names points
//   `(name: name name)`;
// - a new name given to an existing pair renames that link, and a name already
//   in use with another pair redefines that link;
// - a batch registers its new names first as points, then defines them in
//   order; `(n: r r)` with r missing is created as the point r renamed to n;
// - update to a pair that already exists merges the updated link into the
//   link that has the pair (see _merge);
// - delete removes every link that refers to the deleted one, transitively.
import { Parser } from 'links-notation';
import { formatReference, referenceFromText } from '../../src/references.js';
import LinkDBService from '../../src/services/link-db-service.js';

const isVariable = text => typeof text === 'string' && text.startsWith('$');
// clink reads an unquoted `*` as its Any constant (4294967292), never as a name
// (verified with clink 5.6.0); quoted, `'*'` is an ordinary name.
const isAnyToken = node => node.id === '*' && !node.quote;
const ANY_ERROR = 'Cannot ensure unsupported link address 4294967292';

export class FakeClink {
  constructor() {
    this.links = new Map(); // address -> {source, target} (addresses)
    this.names = new Map(); // name -> address
    this.nameOf = new Map(); // address -> name
    this.queries = [];
  }

  _allocate() {
    let address = 1;
    while (this.links.has(address)) address += 1;
    return address;
  }

  _print(address) {
    return formatReference(this.nameOf.get(address) ?? address);
  }

  _printLink(address, link = this.links.get(address)) {
    return `(${this._print(address)}: ${this._print(link.source)} ${this._print(link.target)})`;
  }

  _findPair(source, target) {
    for (const [address, link] of this.links) {
      if (link.source === source && link.target === target) return address;
    }
    return null;
  }

  _setName(address, name) {
    const previous = this.nameOf.get(address);
    if (previous !== undefined) this.names.delete(previous);
    this.names.set(name, address);
    this.nameOf.set(address, name);
  }

  /** Resolve a reference node of a substitution to an address, creating points when allowed. */
  _resolve(node, autoCreate, out) {
    if (isAnyToken(node)) throw new Error(ANY_ERROR);
    const reference = referenceFromText(node.id, node.quote);
    if (typeof reference === 'number') {
      if (reference === 0) throw new Error('0 is the null link and cannot be used in a substitution');
      if (!this.links.has(reference)) throw new Error(`Link ${reference} does not exist`);
      return reference;
    }
    if (isVariable(reference)) throw new Error(`Unbound variable ${reference}`);
    if (this.names.has(reference)) return this.names.get(reference);
    if (!autoCreate) throw new Error(`Reference ${reference} does not exist`);
    const address = this._allocate();
    this.links.set(address, { source: address, target: address });
    this._setName(address, reference);
    out.push(`() (${this._printLink(address)})`);
    return address;
  }

  /** Addresses a restriction `(index: $s $t)` matches. */
  _match(node) {
    const reference = referenceFromText(node.id, node.quote);
    if (typeof reference === 'number') {
      return this.links.has(reference) ? [reference] : [];
    }
    if (isAnyToken(node) || isVariable(reference) || !this.names.has(reference)) {
      // A missing name acts like a variable here (verified with clink 5.6.0)
      return [...this.links.keys()];
    }
    return [this.names.get(reference)];
  }

  _nameOfNode(node) {
    if (node.id === null || node.id === undefined) return null;
    if (isAnyToken(node)) throw new Error(ANY_ERROR);
    const name = referenceFromText(node.id, node.quote);
    if (typeof name === 'number') throw new Error('clink assigns addresses itself');
    return name;
  }

  /** Create a batch `() ((a: s t) (s t) ...)`. Names defined in the batch may refer to each other. */
  _createBatch(nodes, autoCreate, out) {
    // clink registers the new names of a batch first, so they are not
    // auto-created as points when an earlier link refers to them.
    const fresh = new Set();
    for (const node of nodes) {
      const name = this._nameOfNode(node);
      if (name !== null && !this.names.has(name)) {
        const address = this._allocate();
        this.links.set(address, { source: address, target: address });
        this._setName(address, name);
        fresh.add(address);
      }
    }
    for (const node of nodes) {
      const name = this._nameOfNode(node);
      const source = this._resolve(node.values[0], autoCreate, out);
      const target = this._resolve(node.values[1], autoCreate, out);
      const address = name === null ? null : this.names.get(name);
      const owner = this._findPair(source, target);
      if (owner !== null && owner !== address && fresh.has(owner)) {
        // (a: b b) before b is defined: b is still a point here. clink 5.6.0
        // then loses one of the links in ways this emulator does not copy
        // (experiments/evidence/probe-points-560.txt); LinkDBService refuses it.
        throw new Error(`FakeClink does not emulate ${node.toString()} colliding with the point ${this._printLink(owner)}`);
      }
      if (address === null) {
        if (owner !== null) {
          out.push(`(${this._printLink(owner)}) (${this._printLink(owner)})`);
          continue;
        }
        const created = this._allocate();
        this.links.set(created, { source, target });
        out.push(`() (${this._printLink(created)})`);
        continue;
      }
      if (fresh.has(address)) {
        fresh.delete(address);
        if (owner !== null && owner !== address) {
          // A new name for an existing pair renames that link
          this.links.delete(address);
          this.names.delete(name);
          this.nameOf.delete(address);
          this._setName(owner, name);
          out.push(`(${this._printLink(owner)}) (${this._printLink(owner)})`);
          continue;
        }
        this.links.set(address, { source, target });
        out.push(`() (${this._printLink(address)})`);
        continue;
      }
      const link = this.links.get(address);
      if (link.source === source && link.target === target) {
        out.push(`(${this._printLink(address)}) (${this._printLink(address)})`);
      } else if (owner !== null) {
        this._merge(address, owner, out);
      } else {
        // A name in use with another pair: the link is redefined
        const before = this._printLink(address);
        this.links.set(address, { source, target });
        out.push(`(${before}) (${this._printLink(address)})`);
      }
    }
  }

  /**
   * Merge `address` into `survivor`, as clink does when a link is updated or
   * redefined to a pair that already exists: links that referred to it now
   * refer to the survivor, and a link that thereby duplicates another pair is
   * merged into that one in turn.
   */
  _merge(address, survivor, out, { clearNameFirst = false } = {}) {
    const queue = [[address, survivor]];
    while (queue.length > 0) {
      const [gone, keep] = queue.shift();
      if (gone === keep || !this.links.has(gone)) continue;
      const name = this.nameOf.get(gone);
      if (clearNameFirst && name !== undefined) {
        this.names.delete(name);
        this.nameOf.delete(gone);
      }
      const before = this._printLink(gone);
      for (const [other, link] of this.links) {
        if (other === gone || (link.source !== gone && link.target !== gone)) continue;
        const source = link.source === gone ? keep : link.source;
        const target = link.target === gone ? keep : link.target;
        const owner = this._findPair(source, target);
        if (owner !== null && owner !== other) {
          queue.push([other, owner]);
          continue;
        }
        const previous = this._printLink(other);
        link.source = source;
        link.target = target;
        out.push(`(${previous}) (${this._printLink(other)})`);
      }
      out.push(`(${before}) ()`);
      this.links.delete(gone);
      const left = this.nameOf.get(gone);
      if (left !== undefined) {
        this.names.delete(left);
        this.nameOf.delete(gone);
      }
    }
  }

  _delete(addresses, out) {
    const doomed = new Set();
    const work = [...addresses];
    while (work.length > 0) {
      const address = work.pop();
      if (doomed.has(address) || !this.links.has(address)) continue;
      doomed.add(address);
      for (const [other, link] of this.links) {
        if (!doomed.has(other) && (link.source === address || link.target === address)) work.push(other);
      }
    }
    // clink clears the names of deleted links before it prints them
    const print = address => (doomed.has(address) ? String(address) : this._print(address));
    for (const address of doomed) {
      const link = this.links.get(address);
      out.push(`((${address}: ${print(link.source)} ${print(link.target)})) ()`);
    }
    for (const address of doomed) {
      this.links.delete(address);
      const name = this.nameOf.get(address);
      if (name !== undefined) {
        this.names.delete(name);
        this.nameOf.delete(address);
      }
    }
  }

  _update(index, substitution, autoCreate, out) {
    for (const address of index) {
      if (!this.links.has(address)) continue;
      const [sourceNode, targetNode] = substitution.values;
      const source = this._resolve(sourceNode, autoCreate, out);
      const target = this._resolve(targetNode, autoCreate, out);
      const owner = this._findPair(source, target);
      if (owner !== null && owner !== address) {
        this._merge(address, owner, out, { clearNameFirst: true });
        continue;
      }
      const before = this._printLink(address);
      this.links.set(address, { source, target });
      out.push(`(${before}) (${this._printLink(address)})`);
    }
  }

  /**
   * Run a query like `clink <query> --db <db> [flags]`.
   * @param {string} query - LiNo query
   * @param {object} [options] - Same flags as LinkDBService#executeQuery
   * @returns {string} - Output
   */
  run(query, options = {}) {
    this.queries.push({ query, options });
    const { before = false, changes = false, after = false, autoCreateMissingReferences = false } = options;
    const lines = [];
    if (before) lines.push(...this.dump());
    const out = [];
    const nodes = query.trim() ? new Parser().parse(query) : [];
    for (const node of nodes) {
      const [restriction, substitution] = node.values || [];
      if (!restriction || !substitution || node.values.length !== 2) {
        throw new Error(`Unsupported query: ${query}`);
      }
      const restricted = restriction.values || [];
      const substituted = substitution.values || [];
      if (restricted.length === 0) {
        this._createBatch(substituted, autoCreateMissingReferences, out);
        continue;
      }
      if (restricted.length !== 1) throw new Error(`Unsupported restriction: ${query}`);
      const index = this._match(restricted[0]);
      if (substituted.length === 0) {
        this._delete(index, out);
      } else if (substituted[0].values.every(item => isVariable(item.id))) {
        for (const address of index) out.push(`(${this._printLink(address)}) (${this._printLink(address)})`);
      } else {
        this._update(index, substituted[0], autoCreateMissingReferences, out);
      }
    }
    if (changes) lines.push(...out);
    if (after) lines.push(...this.dump());
    return lines.join('\n');
  }

  /** The database as clink prints it with --after. */
  dump() {
    return [...this.links.keys()].sort((a, b) => a - b).map(address => this._printLink(address));
  }
}

/**
 * LinkDBService over a FakeClink: the real query building and output parsing,
 * without starting clink.
 */
export class MemoryLinkDB extends LinkDBService {
  constructor(options = {}) {
    super('memory.links', options);
    this.clink = new FakeClink();
  }

  async executeQuery(query, options = {}) {
    return this.clink.run(query, options);
  }

  async removeDatabase() {
    this.clink = new FakeClink();
    this._typesReady = null;
  }
}
