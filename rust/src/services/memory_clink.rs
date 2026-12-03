//! An in-memory stand-in for clink 5.x, for tests and examples that must run
//! without clink.
//!
//! It understands the query forms [`LinkDBService`](crate::LinkDBService)
//! sends and copies the clink 5.6.0 behaviour that the JavaScript package's
//! emulator records (`js/tests/support/fake-clink.js`):
//! - links are unique doublets; names are kept next to addresses;
//! - address 0 is NULL: it matches nothing and cannot be stored;
//! - a missing *name* in the index position of a restriction matches every
//!   link, a missing *address* matches nothing;
//! - create with `--auto-create-missing-references` makes missing names points
//!   `(name: name name)`; without it a missing name is an error;
//! - a new name given to an existing pair renames that link, and a name
//!   already in use with another pair redefines that link;
//! - a batch registers its new names first, then defines them in order;
//! - an update to a pair that already exists merges the updated link into the
//!   link that has the pair;
//! - delete removes every link that refers to the deleted one, transitively;
//! - an unquoted `*` is "any link" (address 4294967292), never a name: it
//!   cannot be created or used as a value, and as an index it matches every
//!   link; a quoted `'*'` is an ordinary name, which clink prints unquoted.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::references::{node_reference, node_values, parse_notation, Node, Reference, ANY_TOKEN};
use crate::services::clink::{QueryFuture, QueryOptions, QueryRunner};
use crate::services::link_db_service::LinkDBError;

type Outcome<T> = Result<T, String>;

#[derive(Debug, Default)]
struct Store {
    /// address -> (source, target)
    links: BTreeMap<u64, (u64, u64)>,
    names: HashMap<String, u64>,
    name_of: HashMap<u64, String>,
    queries: Vec<String>,
}

/// What clink 5.6.0 says when asked to store its "any link" constant.
const ANY_ERROR: &str = "Query error: Cannot ensure unsupported link address 4294967292. Only non-zero internal references in the supported range can be created.";

fn is_variable(reference: &Reference) -> bool {
    reference.is_variable()
}

/// Whether the reference of a node is an unquoted `*`, which clink reads as
/// its "any link" constant, never as a name (verified with clink 5.6.0).
fn is_any_token(node: &Node) -> bool {
    node_reference(node).is_some_and(|reference| {
        reference.value == ANY_TOKEN
            && reference
                .raw
                .as_deref()
                .is_none_or(|raw| raw == reference.value)
    })
}

fn leaf_reference(node: &Node) -> Outcome<Reference> {
    if !node_values(node).is_empty() {
        return Err("MemoryClink supports only references as link values".to_string());
    }
    node_reference(node)
        .map(Reference::from_syntax)
        .ok_or_else(|| "MemoryClink does not support empty links as values".to_string())
}

impl Store {
    fn allocate(&self) -> u64 {
        let mut address = 1;
        while self.links.contains_key(&address) {
            address += 1;
        }
        address
    }

    fn print(&self, address: u64) -> String {
        self.name_of.get(&address).map_or_else(
            || address.to_string(),
            // clink prints the name `*` unquoted, although it reads an
            // unquoted `*` as "any link"
            |name| match name.as_str() {
                ANY_TOKEN => ANY_TOKEN.to_string(),
                name => Reference::name(name).to_string(),
            },
        )
    }

    fn print_with(&self, address: u64, source: u64, target: u64) -> String {
        format!(
            "({}: {} {})",
            self.print(address),
            self.print(source),
            self.print(target)
        )
    }

    fn print_link(&self, address: u64) -> String {
        let (source, target) = self.links[&address];
        self.print_with(address, source, target)
    }

    fn find_pair(&self, source: u64, target: u64) -> Option<u64> {
        self.links
            .iter()
            .find(|(_, pair)| **pair == (source, target))
            .map(|(address, _)| *address)
    }

    fn set_name(&mut self, address: u64, name: &str) {
        if let Some(previous) = self.name_of.remove(&address) {
            self.names.remove(&previous);
        }
        self.names.insert(name.to_string(), address);
        self.name_of.insert(address, name.to_string());
    }

    fn clear_name(&mut self, address: u64) {
        if let Some(name) = self.name_of.remove(&address) {
            self.names.remove(&name);
        }
    }

    /// Resolve a value of a substitution to an address, creating points when allowed.
    fn resolve(&mut self, node: &Node, auto_create: bool, out: &mut Vec<String>) -> Outcome<u64> {
        let reference = leaf_reference(node)?;
        if is_any_token(node) {
            return Err(ANY_ERROR.to_string());
        }
        match reference {
            Reference::Address(0) => {
                Err("0 is the null link and cannot be used in a substitution".to_string())
            }
            Reference::Address(address) => {
                if self.links.contains_key(&address) {
                    Ok(address)
                } else {
                    Err(format!("Link {address} does not exist"))
                }
            }
            reference @ Reference::Name(_) if is_variable(&reference) => {
                Err(format!("Unbound variable {reference}"))
            }
            Reference::Name(name) => {
                if let Some(address) = self.names.get(&name) {
                    return Ok(*address);
                }
                if !auto_create {
                    let shown = Reference::name(name.clone());
                    return Err(format!(
                        "Query error: Invalid reference to non-existent link '{name}' in substitution pattern. Link '{name}' does not exist and will not be created by this operation. Use --auto-create-missing-references to create missing references as point links. ({shown})"
                    ));
                }
                let address = self.allocate();
                self.links.insert(address, (address, address));
                self.set_name(address, &name);
                out.push(format!("() ({})", self.print_link(address)));
                Ok(address)
            }
        }
    }

    /// Addresses a restriction `(index: $s $t)` matches.
    fn match_index(&self, node: &Node) -> Outcome<Vec<u64>> {
        for value in node_values(node) {
            if !is_variable(&leaf_reference(value)?) {
                return Err(
                    "MemoryClink supports only variables as source and target of a restriction"
                        .to_string(),
                );
            }
        }
        let reference = node_reference(node)
            .map(Reference::from_syntax)
            .ok_or_else(|| "MemoryClink needs an index in a restriction".to_string())?;
        if is_any_token(node) {
            // "Any link" matches every link, even when a link is named `*`
            return Ok(self.links.keys().copied().collect());
        }
        Ok(match reference {
            Reference::Address(address) => {
                if self.links.contains_key(&address) {
                    vec![address]
                } else {
                    Vec::new()
                }
            }
            Reference::Name(name) => match self.names.get(&name) {
                // A variable, or a missing name: both match every link
                // (verified with clink 5.6.0)
                Some(address) if !name.starts_with('$') => vec![*address],
                _ => self.links.keys().copied().collect(),
            },
        })
    }

    fn name_of_node(node: &Node) -> Outcome<Option<String>> {
        if is_any_token(node) {
            return Err(ANY_ERROR.to_string());
        }
        match node_reference(node).map(Reference::from_syntax) {
            None => Ok(None),
            Some(Reference::Name(name)) => Ok(Some(name)),
            Some(Reference::Address(_)) => Err("clink assigns addresses itself".to_string()),
        }
    }

    /// Create a batch `() ((a: s t) (s t) ...)`. Names defined in the batch may
    /// refer to each other.
    fn create_batch(
        &mut self,
        nodes: &[Node],
        auto_create: bool,
        out: &mut Vec<String>,
    ) -> Outcome<()> {
        // clink registers the new names of a batch first, so they are not
        // auto-created as points when an earlier link refers to them.
        let mut fresh = BTreeSet::new();
        for node in nodes {
            if let Some(name) = Self::name_of_node(node)? {
                if !self.names.contains_key(&name) {
                    let address = self.allocate();
                    self.links.insert(address, (address, address));
                    self.set_name(address, &name);
                    fresh.insert(address);
                }
            }
        }
        for node in nodes {
            let [source_node, target_node] = node_values(node) else {
                return Err("MemoryClink supports only doublets".to_string());
            };
            let name = Self::name_of_node(node)?;
            let source = self.resolve(source_node, auto_create, out)?;
            let target = self.resolve(target_node, auto_create, out)?;
            let address = name.as_ref().map(|name| self.names[name]);
            let owner = self.find_pair(source, target);
            if let Some(owner) = owner {
                if Some(owner) != address && fresh.contains(&owner) {
                    // (a: b b) before b is defined: b is still a point here.
                    // clink 5.6.0 then loses one of the links in ways this
                    // emulator does not copy; LinkDBService refuses it.
                    return Err(format!(
                        "MemoryClink does not emulate a link colliding with the point {}",
                        self.print_link(owner)
                    ));
                }
            }
            let Some(address) = address else {
                if let Some(owner) = owner {
                    let printed = self.print_link(owner);
                    out.push(format!("({printed}) ({printed})"));
                } else {
                    let created = self.allocate();
                    self.links.insert(created, (source, target));
                    out.push(format!("() ({})", self.print_link(created)));
                }
                continue;
            };
            if fresh.remove(&address) {
                if let Some(owner) = owner.filter(|owner| *owner != address) {
                    // A new name for an existing pair renames that link
                    self.links.remove(&address);
                    self.clear_name(address);
                    if let Some(name) = &name {
                        self.set_name(owner, name);
                    }
                    let printed = self.print_link(owner);
                    out.push(format!("({printed}) ({printed})"));
                    continue;
                }
                self.links.insert(address, (source, target));
                out.push(format!("() ({})", self.print_link(address)));
                continue;
            }
            if self.links[&address] == (source, target) {
                let printed = self.print_link(address);
                out.push(format!("({printed}) ({printed})"));
            } else if let Some(owner) = owner {
                self.merge(address, owner, false, out);
            } else {
                // A name in use with another pair: the link is redefined
                let before = self.print_link(address);
                self.links.insert(address, (source, target));
                out.push(format!("({before}) ({})", self.print_link(address)));
            }
        }
        Ok(())
    }

    /// Merge `address` into `survivor`, as clink does when a link is updated
    /// or redefined to a pair that already exists: links that referred to it
    /// now refer to the survivor, and a link that thereby duplicates another
    /// pair is merged into that one in turn.
    ///
    /// Like clink 5.6.0, a referrer that is merged in turn is reported before
    /// the link it referred to (verified: updating `c` of `(c: a b)`,
    /// `(d: c a)` to `(a a)` prints `((4: 3 a)) ()` and then `((3: a b)) ()`).
    fn merge(
        &mut self,
        address: u64,
        survivor: u64,
        clear_name_first: bool,
        out: &mut Vec<String>,
    ) {
        let mut merging = BTreeSet::new();
        self.merge_into(address, survivor, clear_name_first, &mut merging, out);
    }

    fn merge_into(
        &mut self,
        gone: u64,
        keep: u64,
        clear_name_first: bool,
        merging: &mut BTreeSet<u64>,
        out: &mut Vec<String>,
    ) {
        if gone == keep || !self.links.contains_key(&gone) || !merging.insert(gone) {
            return;
        }
        if clear_name_first {
            self.clear_name(gone);
        }
        let before = self.print_link(gone);
        let referrers: Vec<u64> = self
            .links
            .iter()
            .filter(|(other, (source, target))| {
                **other != gone && !merging.contains(*other) && (*source == gone || *target == gone)
            })
            .map(|(other, _)| *other)
            .collect();
        for other in referrers {
            let Some(&(old_source, old_target)) = self.links.get(&other) else {
                continue;
            };
            let source = if old_source == gone { keep } else { old_source };
            let target = if old_target == gone { keep } else { old_target };
            if let Some(owner) = self
                .find_pair(source, target)
                .filter(|owner| *owner != other)
            {
                self.merge_into(other, owner, clear_name_first, merging, out);
                continue;
            }
            let previous = self.print_link(other);
            self.links.insert(other, (source, target));
            out.push(format!("({previous}) ({})", self.print_link(other)));
        }
        out.push(format!("({before}) ()"));
        self.links.remove(&gone);
        self.clear_name(gone);
    }

    fn delete(&mut self, addresses: &[u64], out: &mut Vec<String>) {
        let mut doomed = BTreeSet::new();
        let mut order = Vec::new();
        let mut work: Vec<u64> = addresses.to_vec();
        while let Some(address) = work.pop() {
            if doomed.contains(&address) || !self.links.contains_key(&address) {
                continue;
            }
            doomed.insert(address);
            order.push(address);
            for (other, (source, target)) in &self.links {
                if !doomed.contains(other) && (*source == address || *target == address) {
                    work.push(*other);
                }
            }
        }
        // clink clears the names of deleted links before it prints them
        let print = |store: &Self, address: u64| {
            if doomed.contains(&address) {
                address.to_string()
            } else {
                store.print(address)
            }
        };
        for address in &order {
            let (source, target) = self.links[address];
            out.push(format!(
                "(({address}: {} {})) ()",
                print(self, source),
                print(self, target)
            ));
        }
        for address in order {
            self.links.remove(&address);
            self.clear_name(address);
        }
    }

    fn update(
        &mut self,
        index: &[u64],
        substitution: &Node,
        auto_create: bool,
        out: &mut Vec<String>,
    ) -> Outcome<()> {
        let [source_node, target_node] = node_values(substitution) else {
            return Err("MemoryClink supports only doublets in substitutions".to_string());
        };
        for &address in index {
            if !self.links.contains_key(&address) {
                continue;
            }
            let source = self.resolve(source_node, auto_create, out)?;
            let target = self.resolve(target_node, auto_create, out)?;
            if let Some(owner) = self
                .find_pair(source, target)
                .filter(|owner| *owner != address)
            {
                self.merge(address, owner, true, out);
                continue;
            }
            let before = self.print_link(address);
            self.links.insert(address, (source, target));
            out.push(format!("({before}) ({})", self.print_link(address)));
        }
        Ok(())
    }

    fn dump(&self) -> Vec<String> {
        self.links
            .keys()
            .map(|address| self.print_link(*address))
            .collect()
    }

    fn run(&mut self, query: &str, options: QueryOptions) -> Outcome<String> {
        self.queries.push(query.to_string());
        let mut lines = Vec::new();
        if options.before {
            lines.extend(self.dump());
        }
        let mut out = Vec::new();
        let unsupported = || format!("MemoryClink does not support the query {query}");
        for node in parse_notation(query)? {
            let [restriction, substitution] = node_values(&node) else {
                return Err(unsupported());
            };
            if node_reference(&node).is_some() || node_reference(restriction).is_some() {
                return Err(unsupported());
            }
            let auto_create = options.auto_create_missing_references;
            match node_values(restriction) {
                [] => self.create_batch(node_values(substitution), auto_create, &mut out)?,
                [pattern] => {
                    let index = self.match_index(pattern)?;
                    match node_values(substitution) {
                        [] => self.delete(&index, &mut out),
                        [replacement] => {
                            let read = node_values(replacement)
                                .iter()
                                .all(|value| leaf_reference(value).is_ok_and(|r| is_variable(&r)));
                            if read {
                                for address in index {
                                    let printed = self.print_link(address);
                                    out.push(format!("({printed}) ({printed})"));
                                }
                            } else {
                                self.update(&index, replacement, auto_create, &mut out)?;
                            }
                        }
                        _ => return Err(unsupported()),
                    }
                }
                _ => return Err(unsupported()),
            }
        }
        if options.changes {
            lines.extend(out);
        }
        if options.after {
            lines.extend(self.dump());
        }
        Ok(lines.join("\n"))
    }
}

/// An in-memory clink 5.x emulator that keeps one database per path.
#[derive(Debug, Default)]
pub struct MemoryClink {
    stores: Mutex<HashMap<PathBuf, Store>>,
}

impl MemoryClink {
    /// An empty emulator.
    pub fn new() -> Self {
        Self::default()
    }

    /// Run a query synchronously, like `clink <query> --db <db> [flags]`.
    pub fn execute(
        &self,
        db: &Path,
        query: &str,
        options: QueryOptions,
    ) -> Result<String, LinkDBError> {
        let mut stores = self.stores.lock().unwrap_or_else(PoisonError::into_inner);
        stores
            .entry(db.to_path_buf())
            .or_default()
            .run(query, options)
            .map_err(LinkDBError::QueryFailed)
    }

    /// The queries sent to a database so far.
    pub fn queries(&self, db: &Path) -> Vec<String> {
        let stores = self.stores.lock().unwrap_or_else(PoisonError::into_inner);
        stores
            .get(db)
            .map(|store| store.queries.clone())
            .unwrap_or_default()
    }

    /// The database as clink prints it with `--after`.
    pub fn dump(&self, db: &Path) -> Vec<String> {
        let stores = self.stores.lock().unwrap_or_else(PoisonError::into_inner);
        stores.get(db).map(Store::dump).unwrap_or_default()
    }
}

impl QueryRunner for MemoryClink {
    fn run<'a>(&'a self, db: &'a Path, query: &'a str, options: QueryOptions) -> QueryFuture<'a> {
        let result = self.execute(db, query, options);
        Box::pin(async move { result })
    }

    fn forget(&self, db: &Path) {
        let mut stores = self.stores.lock().unwrap_or_else(PoisonError::into_inner);
        stores.remove(db);
    }

    fn stores_files(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(clink: &MemoryClink, query: &str, options: QueryOptions) -> String {
        clink.execute(Path::new("t.links"), query, options).unwrap()
    }

    #[test]
    fn creates_reads_and_prints_like_clink() {
        let clink = MemoryClink::new();
        let auto = QueryOptions::changes().auto_create(true);
        assert_eq!(
            run(&clink, "() ((type: type type))", auto),
            "() ((type: type type))"
        );
        assert_eq!(
            run(&clink, "() ((a b))", auto),
            "() ((a: a a))\n() ((b: b b))\n() ((4: a b))"
        );
        assert_eq!(run(&clink, "() ((a b))", auto), "((4: a b)) ((4: a b))");
        assert_eq!(
            run(
                &clink,
                "((($i: $s $t)) (($i: $s $t)))",
                QueryOptions::after()
            ),
            "(type: type type)\n(a: a a)\n(b: b b)\n(4: a b)"
        );
        // A missing name matches every link, a missing address none
        assert_eq!(
            run(
                &clink,
                "(((zz: $s $t)) ((zz: $s $t)))",
                QueryOptions::changes()
            )
            .lines()
            .count(),
            4
        );
        assert_eq!(
            run(
                &clink,
                "(((9: $s $t)) ((9: $s $t)))",
                QueryOptions::changes()
            ),
            ""
        );
        assert_eq!(
            run(
                &clink,
                "(((0: $s $t)) ((0: $s $t)))",
                QueryOptions::changes()
            ),
            ""
        );
    }

    #[test]
    fn refuses_missing_names_without_auto_create() {
        let clink = MemoryClink::new();
        let error = clink
            .execute(Path::new("t.links"), "() ((a b))", QueryOptions::changes())
            .unwrap_err();
        assert!(error.to_string().contains("non-existent link 'a'"));
    }

    #[test]
    fn reads_an_unquoted_star_as_any_link_like_clink_5_6() {
        // experiments/evidence/probe-star-560.txt
        let clink = MemoryClink::new();
        let changes = QueryOptions::changes();
        run(
            &clink,
            "() ((type: type type) (user: type user) (alice: user alice))",
            changes,
        );
        let error = clink
            .execute(Path::new("t.links"), "() ((*: user *))", changes)
            .unwrap_err();
        assert!(error
            .to_string()
            .contains("Cannot ensure unsupported link address 4294967292"));
        assert_eq!(
            run(&clink, "() (('*': user '*'))", changes),
            "() ((*: user *))"
        );
        assert_eq!(
            run(&clink, "((('*': $s $t)) (('*': $s $t)))", changes),
            "((*: user *)) ((*: user *))"
        );
        let all = run(&clink, "(((*: $s $t)) ((*: $s $t)))", changes);
        assert_eq!(all.lines().count(), 4, "{all}");
        assert_eq!(
            run(&clink, "((('*': $s $t)) ())", changes),
            "((4: user 4)) ()"
        );
        let deleted = run(&clink, "(((*: $s $t)) ())", changes);
        assert_eq!(deleted.lines().count(), 3, "{deleted}");
        assert_eq!(
            run(
                &clink,
                "((($i: $s $t)) (($i: $s $t)))",
                QueryOptions::after()
            ),
            ""
        );
    }

    #[test]
    fn merges_and_cascades_like_clink_5_6() {
        let clink = MemoryClink::new();
        let auto = QueryOptions::changes().auto_create(true);
        run(&clink, "() ((a: a a) (b: b b) (c: a b) (d: c a))", auto);
        assert_eq!(
            run(&clink, "(((c: $s $t)) ((c: a a)))", auto),
            "((4: 3 a)) ()\n((3: a b)) ()"
        );
        run(&clink, "() ((c: a b) (d: c a) (e: d d))", auto);
        assert_eq!(
            run(&clink, "(((c: $s $t)) ((c: b a)))", auto),
            "((c: a b)) ((c: b a))"
        );
        assert_eq!(
            run(&clink, "(((a: $s $t)) ())", QueryOptions::changes())
                .lines()
                .count(),
            4
        );
        assert_eq!(
            run(
                &clink,
                "((($i: $s $t)) (($i: $s $t)))",
                QueryOptions::after()
            ),
            "(b: b b)"
        );
    }
}
