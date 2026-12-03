//! `LinkDBService` - wrapper for link-cli (clink) database operations.
//!
//! Links are doublets `(id: source target)`. Every reference is name-first:
//! a name such as `menu-item`, or the address clink assigned to an anonymous
//! link (see [`Reference`]). Type markers are loaded from a `.lino` file (see
//! [`crate::types`]) instead of being numbers in code.
//!
//! clink silently rewrites data in some cases (a name used again with another
//! pair redefines that link, a pair used again under another name renames
//! that link, ...). The service refuses these cases with an error instead, the
//! same way the JavaScript and Python packages do.

use std::collections::{HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::Mutex;
use tracing::{debug, error};

use crate::js_json;
use crate::references::{parse_changes, parse_links, InvalidReference, Link, Reference};
use crate::services::clink::{ClinkRunner, QueryOptions, QueryRunner};
use crate::services::memory_clink::MemoryClink;
use crate::types::{self, TypesError, DEFAULT_TYPES_ORIGIN, MENU_ITEM_TYPE};

/// Address 0 is NULL ("no link") in clink: it is never a wildcard and cannot be created.
pub const NULL_ADDRESS: u64 = 0;

/// Default database file.
pub const DEFAULT_DB_FILE: &str = "data/linkdb.links";

/// Database path used by [`LinkDBService::in_memory`].
pub const MEMORY_DB_FILE: &str = "memory.links";

/// The universal read query: every link, printed as it is.
pub const READ_ALL_QUERY: &str = "((($i: $s $t)) (($i: $s $t)))";

/// Errors that can occur when using `LinkDBService`
#[derive(Error, Debug)]
pub enum LinkDBError {
    /// clink is not installed or not on `PATH`
    #[error("LinkDB not available: clink command not found. Please install link-cli.")]
    ClinkNotFound,

    /// clink rejected the query
    #[error("LinkDB query failed: {0}")]
    QueryFailed(String),

    /// clink output could not be understood
    #[error("Failed to parse link output: {0}")]
    ParseError(String),

    /// Reading or writing a file failed
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),

    /// A reference that cannot be stored or written into a query
    #[error("{0}")]
    InvalidReference(String),

    /// An operation clink would carry out by silently rewriting other links
    #[error("{0}")]
    Refused(String),

    /// Type markers that cannot be read, are missing or conflict with the database
    #[error("{0}")]
    Types(String),
}

impl From<InvalidReference> for LinkDBError {
    fn from(error: InvalidReference) -> Self {
        Self::InvalidReference(error.0)
    }
}

impl From<TypesError> for LinkDBError {
    fn from(error: TypesError) -> Self {
        Self::Types(error.0)
    }
}

/// A link to create: named `(id: source target)` or anonymous `(source target)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLink {
    /// Name of the link; None lets clink assign an address
    pub id: Option<Reference>,
    /// Source reference
    pub source: Reference,
    /// Target reference
    pub target: Reference,
}

impl NewLink {
    /// A named link `(id: source target)`.
    pub fn named(
        id: impl Into<Reference>,
        source: impl Into<Reference>,
        target: impl Into<Reference>,
    ) -> Self {
        Self {
            id: Some(id.into()),
            source: source.into(),
            target: target.into(),
        }
    }

    /// An anonymous link `(source target)`; clink assigns its address.
    pub fn anonymous(source: impl Into<Reference>, target: impl Into<Reference>) -> Self {
        Self {
            id: None,
            source: source.into(),
            target: target.into(),
        }
    }

    fn display(&self) -> String {
        self.id.as_ref().map_or_else(
            || format!("({} {})", self.source, self.target),
            |id| format!("({id}: {} {})", self.source, self.target),
        )
    }
}

impl From<Link> for NewLink {
    fn from(link: Link) -> Self {
        Self {
            id: Some(link.id),
            source: link.source,
            target: link.target,
        }
    }
}

impl From<&Link> for NewLink {
    fn from(link: &Link) -> Self {
        Self::from(link.clone())
    }
}

/// Fields to match in [`LinkDBService::find_links`]; None matches anything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkFilter {
    /// Link name or address
    pub id: Option<Reference>,
    /// Source reference
    pub source: Option<Reference>,
    /// Target reference
    pub target: Option<Reference>,
}

impl LinkFilter {
    /// Links with this source and target.
    pub fn pair(source: impl Into<Reference>, target: impl Into<Reference>) -> Self {
        Self {
            id: None,
            source: Some(source.into()),
            target: Some(target.into()),
        }
    }

    /// Whether the link matches (fields are compared exactly).
    pub fn matches(&self, link: &Link) -> bool {
        [
            (&self.id, &link.id),
            (&self.source, &link.source),
            (&self.target, &link.target),
        ]
        .into_iter()
        .all(|(expected, actual)| expected.as_ref().is_none_or(|expected| expected == actual))
    }
}

/// Build a link name from content, e.g. `menu-item-d6f506b022f3`.
///
/// The name is the prefix and the first 12 hex digits of the SHA-256 of the
/// content serialized exactly like `JSON.stringify` (see [`crate::js_json`]),
/// so the JavaScript, Python and Rust clients derive the same name for the
/// same item. Keys keep their insertion order, except that keys such as `"1"`
/// come first, as in JavaScript.
pub fn content_name(prefix: &str, content: &serde_json::Value) -> String {
    let digest = Sha256::digest(js_json::stringify(content).as_bytes());
    let mut name = format!("{prefix}-");
    for byte in &digest[..6] {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

/// Files clink keeps for a database: the links file, its lock file and the
/// names file `<directory>/<stem>.names.links`.
pub fn database_files(db_path: &Path) -> [PathBuf; 3] {
    let mut lock = db_path.as_os_str().to_os_string();
    lock.push(".lock");
    let stem = db_path.file_stem().unwrap_or_default();
    let mut names = stem.to_os_string();
    names.push(".names.links");
    [
        db_path.to_path_buf(),
        PathBuf::from(lock),
        db_path.with_file_name(names),
    ]
}

/// Check a reference used as source, target or id, and format it for a query.
pub fn check_reference(reference: &Reference, role: &str) -> Result<String, LinkDBError> {
    match reference {
        Reference::Address(NULL_ADDRESS) => Err(LinkDBError::InvalidReference(format!(
            "{role} 0 is NULL (\"no link\") in clink and cannot be stored; use a name or an existing address"
        ))),
        Reference::Name(name) if name.is_empty() => Err(LinkDBError::InvalidReference(format!(
            "{role} must be a link name or address, got an empty name"
        ))),
        _ => Ok(reference.to_query()?),
    }
}

/// Check a link name: clink assigns addresses itself, so a name is required.
pub fn check_name(reference: &Reference) -> Result<String, LinkDBError> {
    if let Reference::Address(address) = reference {
        return Err(LinkDBError::InvalidReference(format!(
            "clink assigns addresses itself; use a name instead of address {address}"
        )));
    }
    check_reference(reference, "name")
}

/// Check named links against the stored links before they are created.
///
/// clink silently rewrites data in these cases, so they are errors here:
/// - the name is in use with another pair: clink would redefine that link;
/// - the pair is in use under another id: doublets are unique, so clink would
///   rename that link (the old name or address stops printing);
/// - the link is `(n: r r)` and `r` is neither stored nor defined earlier in
///   the batch: clink first makes `r` the point `(r: r r)`, which owns the
///   pair, and then renames that point to `n` instead of storing `(n: r r)`.
///
/// Returns the named links that already exist and need no query.
pub fn check_named_links(links: &[NewLink], existing: &[Link]) -> Result<Vec<Link>, LinkDBError> {
    let by_id: HashMap<&Reference, &Link> = existing.iter().map(|link| (&link.id, link)).collect();
    let mut by_pair: HashMap<(&Reference, &Reference), String> = existing
        .iter()
        .map(|link| ((&link.source, &link.target), link.to_string()))
        .collect();
    let mut owners: HashMap<(&Reference, &Reference), &Reference> = existing
        .iter()
        .map(|link| ((&link.source, &link.target), &link.id))
        .collect();
    let mut present = Vec::new();
    let mut defined: HashSet<&Reference> = HashSet::new();
    for link in links {
        let Some(id) = &link.id else {
            continue;
        };
        if let Some(current) = by_id.get(id) {
            if !current.has_pair(&link.source, &link.target) {
                return Err(LinkDBError::Refused(format!(
                    "Link name {id} is already used by {current}"
                )));
            }
            present.push((*current).clone());
            defined.insert(id);
            continue;
        }
        if link.source == link.target
            && &link.source != id
            && link.source.as_name().is_some()
            && !by_id.contains_key(&link.source)
            && !defined.contains(&link.source)
        {
            let source = &link.source;
            return Err(LinkDBError::Refused(format!(
                "Cannot create {}: {source} is not stored yet, so clink would create the point ({source}: {source} {source}) first, and doublets are unique, so clink would rename that point instead; create {source} first",
                link.display()
            )));
        }
        defined.insert(id);
        let key = (&link.source, &link.target);
        if let Some(owner) = owners.get(&key) {
            if *owner != id {
                return Err(LinkDBError::Refused(format!(
                    "Cannot create {}: the pair already belongs to {}, and doublets are unique, so clink would rename that link",
                    link.display(),
                    by_pair[&key]
                )));
            }
        }
        by_pair.insert(key, link.display());
        owners.insert(key, id);
    }
    Ok(present)
}

/// The instances of a type marker among `links`: links `(name: type name)`.
pub fn instances_of(type_name: &str, links: &[Link]) -> Vec<Link> {
    links
        .iter()
        .filter(|link| link.source == type_name && link.target == link.id)
        .cloned()
        .collect()
}

fn resolve(aliases: &HashMap<u64, Reference>, reference: &Reference) -> Reference {
    reference
        .as_address()
        .and_then(|address| aliases.get(&address))
        .unwrap_or(reference)
        .clone()
}

/// `LinkDBService` - Wrapper for link-cli database operations.
pub struct LinkDBService {
    db_path: PathBuf,
    runner: Arc<dyn QueryRunner>,
    auto_create_missing_references: bool,
    types: Vec<Link>,
    types_origin: String,
    types_ready: Mutex<Option<Vec<Option<Link>>>>,
}

impl fmt::Debug for LinkDBService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkDBService")
            .field("db_path", &self.db_path)
            .field(
                "auto_create_missing_references",
                &self.auto_create_missing_references,
            )
            .field("types_origin", &self.types_origin)
            .finish_non_exhaustive()
    }
}

impl Default for LinkDBService {
    fn default() -> Self {
        Self::new(None)
    }
}

impl LinkDBService {
    /// A service for the database file `db_path` (default
    /// `data/linkdb.links`) that runs the `clink` executable and uses the
    /// embedded type markers.
    pub fn new(db_path: Option<PathBuf>) -> Self {
        Self {
            db_path: db_path.unwrap_or_else(|| PathBuf::from(DEFAULT_DB_FILE)),
            runner: Arc::new(ClinkRunner::default()),
            auto_create_missing_references: true,
            types: types::default_types(),
            types_origin: DEFAULT_TYPES_ORIGIN.to_string(),
            types_ready: Mutex::new(None),
        }
    }

    /// A service backed by an in-memory clink emulator ([`MemoryClink`]),
    /// for tests and examples that must run without clink.
    pub fn in_memory() -> Self {
        Self::new(Some(PathBuf::from(MEMORY_DB_FILE))).with_runner(Arc::new(MemoryClink::new()))
    }

    /// Run queries with another runner.
    #[must_use]
    pub fn with_runner(mut self, runner: Arc<dyn QueryRunner>) -> Self {
        self.runner = runner;
        self
    }

    /// Run another clink executable.
    #[must_use]
    pub fn with_clink_path(self, program: impl Into<PathBuf>) -> Self {
        self.with_runner(Arc::new(ClinkRunner::new(program)))
    }

    /// Load the type markers from a `.lino` file instead of the embedded ones.
    pub fn with_types_file(mut self, path: impl AsRef<Path>) -> Result<Self, LinkDBError> {
        let path = path.as_ref();
        self.types = types::load_types(path)?;
        self.types_origin = path.display().to_string();
        *self.types_ready.get_mut() = None;
        Ok(self)
    }

    /// Let create and update make missing names points `(name: name name)`
    /// (clink's `--auto-create-missing-references`, on by default).
    #[must_use]
    pub const fn with_auto_create_missing_references(mut self, enabled: bool) -> Self {
        self.auto_create_missing_references = enabled;
        self
    }

    /// The database file.
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// The type markers.
    pub fn types(&self) -> &[Link] {
        &self.types
    }

    /// Where the type markers come from (a path, or `types.lino` for the embedded ones).
    pub fn types_origin(&self) -> &str {
        &self.types_origin
    }

    /// The runner that executes queries.
    pub fn runner(&self) -> &Arc<dyn QueryRunner> {
        &self.runner
    }

    const fn create_options(&self) -> QueryOptions {
        QueryOptions::changes().auto_create(self.auto_create_missing_references)
    }

    /// Execute a clink query and return its trimmed output.
    pub async fn execute_query(
        &self,
        query: &str,
        options: QueryOptions,
    ) -> Result<String, LinkDBError> {
        debug!(db = %self.db_path.display(), query, ?options, "Executing clink query");
        self.runner.run(&self.db_path, query, options).await
    }

    /// Create an anonymous link `(source target)`. Doublets are unique, so
    /// creating an existing pair returns the existing link.
    pub async fn create_link(
        &self,
        source: impl Into<Reference>,
        target: impl Into<Reference>,
    ) -> Result<Link, LinkDBError> {
        let (source, target) = (source.into(), target.into());
        check_reference(&source, "source")?;
        check_reference(&target, "target")?;
        // An address that belongs to a named link is printed as that name.
        let aliases = self
            .resolve_addresses(&[source.clone(), target.clone()], None)
            .await?;
        let from = resolve(&aliases, &source);
        let to = resolve(&aliases, &target);
        let query = format!("() (({} {}))", from.to_query()?, to.to_query()?);
        let output = self.execute_query(&query, self.create_options()).await?;
        // With auto-create clink also reports the point links it created for
        // missing references, and not necessarily in query order.
        parse_changes(&output)
            .into_iter()
            .filter_map(|change| change.after)
            .find(|link| link.has_pair(&from, &to))
            .ok_or_else(|| LinkDBError::ParseError("Failed to parse created link".to_string()))
    }

    /// Map the addresses among `references` that belong to named links to
    /// those names, since clink prints such links by name. Addresses of
    /// anonymous links are left out.
    ///
    /// An address that does not exist is an error: clink assigns addresses
    /// itself, and with auto-create it would make a missing address the point
    /// `(5: 5 5)`, or give the new link that address. Links that do not exist
    /// yet are referred to by name.
    pub async fn resolve_addresses(
        &self,
        references: &[Reference],
        existing: Option<&[Link]>,
    ) -> Result<HashMap<u64, Reference>, LinkDBError> {
        let known: HashSet<&Reference> = existing
            .unwrap_or_default()
            .iter()
            .map(|link| &link.id)
            .collect();
        let mut aliases = HashMap::new();
        let mut seen = HashSet::new();
        for reference in references {
            let Some(address) = reference.as_address() else {
                continue;
            };
            if address == NULL_ADDRESS || known.contains(reference) || !seen.insert(address) {
                continue;
            }
            let Some(link) = self.read_link(address).await? else {
                return Err(LinkDBError::Refused(format!(
                    "Address {address} does not exist; clink assigns addresses itself and would turn it into the point ({address}: {address} {address}) or into the address of the new link, so refer to links that do not exist yet by name"
                )));
            };
            if link.id != *reference {
                aliases.insert(address, link.id);
            }
        }
        Ok(aliases)
    }

    /// Replace addresses of named links by their names, then check the links
    /// with [`check_named_links`]. Returns the resolved links and the named
    /// links that already exist.
    async fn prepare_links(
        &self,
        links: &[NewLink],
        existing: &[Link],
    ) -> Result<(Vec<NewLink>, Vec<Link>), LinkDBError> {
        let references: Vec<Reference> = links
            .iter()
            .flat_map(|link| [link.source.clone(), link.target.clone()])
            .collect();
        let aliases = self.resolve_addresses(&references, Some(existing)).await?;
        let resolved: Vec<NewLink> = links
            .iter()
            .map(|link| NewLink {
                id: link.id.clone(),
                source: resolve(&aliases, &link.source),
                target: resolve(&aliases, &link.target),
            })
            .collect();
        let present = check_named_links(&resolved, existing)?;
        Ok((resolved, present))
    }

    /// Create a named link `(name: source target)`, for example
    /// `(home: menu-item home)`. Creating it again is a no-op. A name that is
    /// already used with another pair, or a pair that already belongs to
    /// another link, is an error, because clink would redefine or rename that link.
    pub async fn create_named_link(
        &self,
        name: impl Into<Reference>,
        source: impl Into<Reference>,
        target: impl Into<Reference>,
    ) -> Result<Link, LinkDBError> {
        let link = NewLink::named(name, source, target);
        let id = check_name(link.id.as_ref().expect("named link"))?;
        check_reference(&link.source, "source")?;
        check_reference(&link.target, "target")?;
        let existing = self.read_all_links().await?;
        let (resolved, present) = self
            .prepare_links(std::slice::from_ref(&link), &existing)
            .await?;
        if let Some(existing) = present.into_iter().next() {
            return Ok(existing);
        }
        let link = &resolved[0];
        let query = format!(
            "() (({id}: {} {}))",
            link.source.to_query()?,
            link.target.to_query()?
        );
        let output = self.execute_query(&query, self.create_options()).await?;
        parse_changes(&output)
            .into_iter()
            .filter_map(|change| change.after)
            .find(|after| Some(&after.id) == link.id.as_ref())
            .ok_or_else(|| LinkDBError::ParseError("Failed to parse created link".to_string()))
    }

    /// Create several links in one query. Names may refer to each other in
    /// any order. Named links are checked like in
    /// [`create_named_link`](Self::create_named_link) first. Pass the stored
    /// links as `existing` when they were just read.
    ///
    /// Returns the resulting links in input order (None when clink did not
    /// report a link).
    pub async fn create_links(
        &self,
        links: &[NewLink],
        existing: Option<&[Link]>,
    ) -> Result<Vec<Option<Link>>, LinkDBError> {
        if links.is_empty() {
            return Ok(Vec::new());
        }
        for link in links {
            check_reference(&link.source, "source")?;
            check_reference(&link.target, "target")?;
            if let Some(id) = &link.id {
                check_name(id)?;
            }
        }
        let stored;
        let existing = if let Some(existing) = existing {
            existing
        } else {
            stored = self.read_all_links().await?;
            &stored
        };
        let (links, _) = self.prepare_links(links, existing).await?;
        let mut parts = Vec::with_capacity(links.len());
        for link in &links {
            let pair = format!("{} {}", link.source.to_query()?, link.target.to_query()?);
            parts.push(match &link.id {
                Some(id) => format!("({}: {pair})", id.to_query()?),
                None => format!("({pair})"),
            });
        }
        let query = format!("() ({})", parts.join(" "));
        let output = self.execute_query(&query, self.create_options()).await?;
        let created: Vec<Link> = parse_changes(&output)
            .into_iter()
            .filter_map(|change| change.after)
            .collect();
        Ok(links
            .iter()
            .map(|link| {
                link.id
                    .as_ref()
                    .and_then(|id| created.iter().find(|after| &after.id == id))
                    .or_else(|| {
                        created
                            .iter()
                            .find(|after| after.has_pair(&link.source, &link.target))
                    })
                    .cloned()
            })
            .collect())
    }

    /// Read all links from the database.
    pub async fn read_all_links(&self) -> Result<Vec<Link>, LinkDBError> {
        let output = self
            .execute_query(READ_ALL_QUERY, QueryOptions::after())
            .await?;
        Ok(parse_links(&output))
    }

    /// Read a link by name or address. Returns None for NULL, for names
    /// clink cannot store and for links that do not exist.
    pub async fn read_link(&self, id: impl Into<Reference>) -> Result<Option<Link>, LinkDBError> {
        let id = id.into();
        if id.is_null() {
            return Ok(None);
        }
        let Ok(reference) = id.to_query() else {
            return Ok(None);
        };
        let query = format!("((({reference}: $s $t)) (({reference}: $s $t)))");
        let output = self.execute_query(&query, QueryOptions::changes()).await?;
        // clink treats a name that does not exist like a variable in this
        // position and matches every link, so keep only the requested one.
        let mut matched: Vec<Link> = parse_changes(&output)
            .into_iter()
            .filter_map(|change| change.after)
            .collect();
        if let Some(position) = matched.iter().position(|link| link.id == id) {
            return Ok(Some(matched.swap_remove(position)));
        }
        // An address matches at most one link; a named link prints its name.
        if id.as_address().is_some() && matched.len() == 1 {
            return Ok(matched.pop());
        }
        Ok(None)
    }

    /// Find links by any combination of id, source and target (compared exactly).
    pub async fn find_links(&self, filter: &LinkFilter) -> Result<Vec<Link>, LinkDBError> {
        let mut links = self.read_all_links().await?;
        links.retain(|link| filter.matches(link));
        Ok(links)
    }

    /// Update a link to `(id: new_source new_target)`.
    ///
    /// Returns None when the link does not exist. If another link already has
    /// the new pair, clink merges the two (links that referred to the updated
    /// link now refer to the other one, and a link that thereby duplicates
    /// another pair is merged too) and the surviving link is returned.
    pub async fn update_link(
        &self,
        id: impl Into<Reference>,
        new_source: impl Into<Reference>,
        new_target: impl Into<Reference>,
    ) -> Result<Option<Link>, LinkDBError> {
        let (id, new_source, new_target) = (id.into(), new_source.into(), new_target.into());
        check_reference(&id, "id")?;
        check_reference(&new_source, "source")?;
        check_reference(&new_target, "target")?;
        let Some(existing) = self.read_link(id).await? else {
            return Ok(None);
        };
        let aliases = self
            .resolve_addresses(&[new_source.clone(), new_target.clone()], None)
            .await?;
        let source = resolve(&aliases, &new_source);
        let target = resolve(&aliases, &new_target);
        let substitution = format!("{} {}", source.to_query()?, target.to_query()?);
        if source == target
            && source.as_name().is_some()
            && source != existing.id
            && self.read_link(source.clone()).await?.is_none()
        {
            // clink would create the point (r: r r), which owns the new pair,
            // and merge the updated link into it.
            return Err(LinkDBError::Refused(format!(
                "Cannot update {existing} to ({source} {target}): {source} does not exist, so clink would create the point ({source}: {source} {source}) and merge the link into it; create {source} first"
            )));
        }
        let reference = existing.id.to_query()?;
        let query = format!("((({reference}: $s $t)) (({reference}: {substitution})))");
        let output = self.execute_query(&query, self.create_options()).await?;
        let changes = parse_changes(&output);
        // An update lists links by name: check the markers again if it
        // changed or merged one
        if changes
            .iter()
            .flat_map(|change| change.before.iter().chain(change.after.iter()))
            .any(|link| self.types.iter().any(|marker| marker.id == link.id))
        {
            self.forget_types().await;
        }
        let change = changes.into_iter().find(|change| {
            change
                .before
                .as_ref()
                .is_some_and(|before| before.id == existing.id)
        });
        if let Some(after) = change.and_then(|change| change.after) {
            return Ok(Some(after));
        }
        Ok(self
            .find_links(&LinkFilter::pair(source, target))
            .await?
            .into_iter()
            .next())
    }

    /// Delete a link. clink also deletes every link that refers to it.
    ///
    /// Returns true if the link existed and was deleted.
    pub async fn delete_link(&self, id: impl Into<Reference>) -> Result<bool, LinkDBError> {
        let Some(existing) = self.read_link(id).await? else {
            return Ok(false);
        };
        let reference = existing.id.to_query()?;
        let output = self
            .execute_query(
                &format!("((({reference}: $s $t)) ())"),
                QueryOptions::changes(),
            )
            .await?;
        // clink lists deleted links by address, so a marker deleted along
        // with the link cannot be recognised by name: check the markers
        // again after any delete that took more than the link itself
        let cascaded = parse_changes(&output).len() > 1;
        if cascaded || self.types.iter().any(|link| link.id == existing.id) {
            self.forget_types().await;
        }
        Ok(true)
    }

    /// Forget that the type markers are loaded, so the next
    /// [`LinkDBService::ensure_types`] checks the database again.
    async fn forget_types(&self) {
        *self.types_ready.lock().await = None;
    }

    /// Make sure the type markers exist in the database. The first call
    /// writes them with one query; later calls reuse the result unless
    /// `force` is set.
    pub async fn ensure_types(&self, force: bool) -> Result<Vec<Option<Link>>, LinkDBError> {
        let mut ready = self.types_ready.lock().await;
        if let (Some(links), false) = (ready.as_ref(), force) {
            return Ok(links.clone());
        }
        *ready = None;
        let existing = self.read_all_links().await?;
        let markers: Vec<NewLink> = self.types.iter().map(NewLink::from).collect();
        check_named_links(&markers, &existing).map_err(|error| {
            LinkDBError::Types(format!(
                "Type markers from {} conflict with the database: {error}",
                self.types_origin
            ))
        })?;
        let links = self.create_links(&markers, Some(&existing)).await?;
        *ready = Some(links.clone());
        drop(ready);
        Ok(links)
    }

    /// Check that the given markers are defined in the types file.
    pub fn require_types(&self, names: &[&str]) -> Result<(), LinkDBError> {
        Ok(types::require_types(
            &self.types,
            names,
            &self.types_origin,
        )?)
    }

    /// Create an instance of a type marker, `(name: type name)`.
    pub async fn create_instance(
        &self,
        type_name: &str,
        name: impl Into<Reference>,
    ) -> Result<Link, LinkDBError> {
        self.require_types(&[type_name])?;
        self.ensure_types(false).await?;
        let name = name.into();
        self.create_named_link(name.clone(), type_name, name).await
    }

    /// List the instances of a type marker: links `(name: type name)`.
    pub async fn get_instances(&self, type_name: &str) -> Result<Vec<Link>, LinkDBError> {
        Ok(instances_of(type_name, &self.read_all_links().await?))
    }

    /// Store menu item data as an instance of the `menu-item` marker. The
    /// name is derived from the item content.
    pub async fn store_menu_item(
        &self,
        menu_item: &serde_json::Value,
    ) -> Result<Reference, LinkDBError> {
        let name = content_name(MENU_ITEM_TYPE, menu_item);
        Ok(self.create_instance(MENU_ITEM_TYPE, name).await?.id)
    }

    /// All menu item links `(name: menu-item name)`.
    pub async fn get_all_menu_items(&self) -> Result<Vec<Link>, LinkDBError> {
        self.get_instances(MENU_ITEM_TYPE).await
    }

    /// Delete a menu item, `(id: menu-item id)`, and the links that refer to it.
    ///
    /// Anything else (a type marker such as `menu-item` or `type`, a user, an
    /// anonymous link) is left alone and false is returned: deleting a marker
    /// would make clink delete every instance of it.
    pub async fn delete_menu_item(&self, id: impl Into<Reference>) -> Result<bool, LinkDBError> {
        let Some(link) = self.read_link(id).await? else {
            return Ok(false);
        };
        if link.source != MENU_ITEM_TYPE || link.target != link.id {
            return Ok(false);
        }
        self.delete_link(link.id).await
    }

    /// Remove the database files (links, names and lock files).
    pub async fn remove_database(&self) -> Result<(), LinkDBError> {
        if self.runner.stores_files() {
            for file in database_files(&self.db_path) {
                match tokio::fs::remove_file(&file).await {
                    Ok(()) => {}
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        self.runner.forget(&self.db_path);
        self.forget_types().await;
        Ok(())
    }

    /// Clear all data from the database (type markers included).
    pub async fn clear_database(&self) -> Result<bool, LinkDBError> {
        match self
            .execute_query("((($i: $s $t)) ())", QueryOptions::changes())
            .await
        {
            Ok(_) => {
                self.forget_types().await;
                Ok(true)
            }
            Err(err) => {
                error!(error = %err, "Failed to clear database");
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn refused(result: Result<impl fmt::Debug, LinkDBError>) -> String {
        match result {
            Err(error @ (LinkDBError::Refused(_) | LinkDBError::InvalidReference(_))) => {
                error.to_string()
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn creates_anonymous_and_named_links() {
        let db = LinkDBService::in_memory();
        let link = db.create_link("a", "b").await.unwrap();
        assert!(link.id.as_address().is_some());
        assert_eq!(
            (link.source.clone(), link.target.clone()),
            ("a".into(), "b".into())
        );
        // Doublets are unique
        assert_eq!(db.create_link("a", "b").await.unwrap(), link);

        let named = db.create_named_link("ab", "b", "a").await.unwrap();
        assert_eq!(named, Link::new("ab", "b", "a"));
        assert_eq!(db.create_named_link("ab", "b", "a").await.unwrap(), named);

        // An anonymous link keeps its address as a reference
        let via_address = db.create_link(link.id.clone(), "ab").await.unwrap();
        assert_eq!(via_address.source, link.id);
        assert_eq!(via_address.target, "ab");
        // The address of a named link is written as its name: in memory the
        // points a and b get 1 and 2, (a b) gets 3 and ab gets 4
        assert_eq!(link.id, 3_u64);
        let via_alias = db.create_link(4, "a").await.unwrap();
        assert_eq!(
            (via_alias.source, via_alias.target),
            ("ab".into(), "a".into())
        );
        assert_eq!(db.read_all_links().await.unwrap().len(), 6);
    }

    #[tokio::test]
    async fn refuses_what_clink_would_rewrite() {
        let db = LinkDBService::in_memory();
        db.create_named_link("a", "a", "a").await.unwrap();
        db.create_named_link("b", "b", "b").await.unwrap();
        let ab = db.create_named_link("ab", "a", "b").await.unwrap();
        let before = db.read_all_links().await.unwrap();

        let error = refused(db.create_link(0, "a").await);
        assert!(error.starts_with("source 0 is NULL"), "{error}");
        let error = refused(db.create_named_link("x", "a", 0).await);
        assert!(error.starts_with("target 0 is NULL"), "{error}");
        let error = refused(db.create_link(42, "a").await);
        assert!(error.starts_with("Address 42 does not exist"), "{error}");
        let error = refused(db.create_named_link(7, "a", "b").await);
        assert!(error.contains("use a name instead of address 7"), "{error}");
        let error = refused(db.create_named_link("ab", "b", "a").await);
        assert_eq!(error, "Link name ab is already used by (ab: a b)");
        let error = refused(db.create_named_link("other", "a", "b").await);
        assert!(
            error.contains("the pair already belongs to (ab: a b)"),
            "{error}"
        );
        let error = refused(db.create_named_link("n", "r", "r").await);
        assert!(error.contains("r is not stored yet"), "{error}");
        let error = refused(db.update_link("ab", "r", "r").await);
        assert!(
            error.starts_with("Cannot update (ab: a b) to (r r): r does not exist"),
            "{error}"
        );
        let error = refused(db.update_link(0, "a", "a").await);
        assert!(error.starts_with("id 0 is NULL"), "{error}");
        let error = refused(db.create_named_link("$x", "a", "b").await);
        assert!(error.contains("must not start with \"$\""), "{error}");
        let error = refused(db.create_link("", "a").await);
        assert!(error.contains("got an empty name"), "{error}");

        assert_eq!(db.read_all_links().await.unwrap(), before);
        assert_eq!(db.read_link("ab").await.unwrap(), Some(ab));
    }

    #[tokio::test]
    async fn batches_may_refer_forward_and_to_themselves() {
        let db = LinkDBService::in_memory();
        let created = db
            .create_links(
                &[
                    NewLink::named("x", "x", "n"),
                    NewLink::named("n", "n", "r"),
                    NewLink::named("r", "r", "r"),
                    NewLink::anonymous("x", "r"),
                ],
                None,
            )
            .await
            .unwrap();
        assert_eq!(created[0], Some(Link::new("x", "x", "n")));
        assert_eq!(created[1], Some(Link::new("n", "n", "r")));
        assert_eq!(created[2], Some(Link::new("r", "r", "r")));
        let anonymous = created[3].clone().unwrap();
        assert!(anonymous.has_pair(&"x".into(), &"r".into()));
        assert!(anonymous.id.as_address().is_some());
        let error = refused(
            db.create_links(
                &[NewLink::named("p", "q", "q"), NewLink::named("s", "q", "q")],
                None,
            )
            .await,
        );
        assert!(error.contains("q is not stored yet"), "{error}");
    }

    #[tokio::test]
    async fn reads_filter_to_the_exact_id() {
        let db = LinkDBService::in_memory();
        db.create_named_link("a", "a", "a").await.unwrap();
        let anonymous = db.create_link("a", "a2").await.unwrap();
        // A missing name matches every link in clink; read_link filters it
        assert_eq!(db.read_link("missing").await.unwrap(), None);
        assert_eq!(db.read_link(0).await.unwrap(), None);
        assert_eq!(db.read_link(99).await.unwrap(), None);
        assert_eq!(db.read_link("$i").await.unwrap(), None);
        assert_eq!(
            db.read_link(anonymous.id.clone()).await.unwrap(),
            Some(anonymous)
        );
        assert!(!db.delete_link("missing").await.unwrap());
        assert_eq!(db.update_link("missing", "a", "a").await.unwrap(), None);
        assert_eq!(db.read_all_links().await.unwrap().len(), 3);
        let found = db.find_links(&LinkFilter::pair("a", "a")).await.unwrap();
        assert_eq!(found, vec![Link::new("a", "a", "a")]);
    }

    #[tokio::test]
    async fn updates_merge_and_deletes_cascade() {
        let db = LinkDBService::in_memory();
        db.create_links(
            &[
                NewLink::named("a", "a", "a"),
                NewLink::named("b", "b", "b"),
                NewLink::named("c", "a", "b"),
                NewLink::named("d", "c", "a"),
            ],
            None,
        )
        .await
        .unwrap();
        let updated = db.update_link("c", "b", "a").await.unwrap();
        assert_eq!(updated, Some(Link::new("c", "b", "a")));
        // The pair (b a) was free, so c was simply updated; updating d to
        // the same pair merges d into c
        let merged = db.update_link("d", "b", "a").await.unwrap();
        assert_eq!(merged, Some(Link::new("c", "b", "a")));
        assert_eq!(db.read_link("d").await.unwrap(), None);

        assert!(db.delete_link("a").await.unwrap());
        assert_eq!(
            db.read_all_links().await.unwrap(),
            vec![Link::new("b", "b", "b")]
        );
    }

    #[tokio::test]
    async fn writes_type_markers_once() {
        let db = LinkDBService::in_memory();
        let markers = db.ensure_types(false).await.unwrap();
        assert_eq!(markers.len(), db.types().len());
        assert!(markers.iter().all(Option::is_some));
        assert_eq!(db.read_all_links().await.unwrap().len(), db.types().len());
        assert_eq!(db.ensure_types(true).await.unwrap(), markers);

        let item = db.create_instance("user", "alice").await.unwrap();
        assert_eq!(item, Link::new("alice", "user", "alice"));
        assert_eq!(db.get_instances("user").await.unwrap(), vec![item]);
        let error = db.create_instance("unknown", "x").await.unwrap_err();
        assert_eq!(
            error.to_string(),
            "types.lino: missing type marker(s) unknown"
        );
    }

    #[tokio::test]
    async fn reports_markers_that_conflict_with_the_database() {
        let db = LinkDBService::in_memory();
        db.create_named_link("user", "user", "user").await.unwrap();
        let error = db.ensure_types(false).await.unwrap_err();
        assert!(matches!(error, LinkDBError::Types(_)));
        assert_eq!(
            error.to_string(),
            "Type markers from types.lino conflict with the database: Link name user is already used by (user: user user)"
        );
    }

    #[tokio::test]
    async fn custom_types_files_rename_markers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("types.lino");
        std::fs::write(&path, "type: type type\nperson: type person\n").unwrap();
        let db = LinkDBService::in_memory().with_types_file(&path).unwrap();
        assert_eq!(db.types_origin(), path.display().to_string());
        let link = db.create_instance("person", "bob").await.unwrap();
        assert_eq!(link, Link::new("bob", "person", "bob"));
        let error = db.create_instance("user", "alice").await.unwrap_err();
        assert!(error.to_string().ends_with("missing type marker(s) user"));
    }

    #[tokio::test]
    async fn stores_and_deletes_only_menu_items() {
        let db = LinkDBService::in_memory();
        let item = json!({"label": "Home", "to": "/"});
        let name = db.store_menu_item(&item).await.unwrap();
        assert_eq!(name, Reference::name(content_name("menu-item", &item)));
        assert_eq!(db.store_menu_item(&item).await.unwrap(), name);
        db.create_instance("user", "alice").await.unwrap();
        let before = db.read_all_links().await.unwrap();
        for id in ["menu-item", "type", "user", "alice", "missing"] {
            assert!(!db.delete_menu_item(id).await.unwrap(), "{id}");
        }
        assert_eq!(db.read_all_links().await.unwrap(), before);
        assert_eq!(db.get_all_menu_items().await.unwrap().len(), 1);
        assert!(db.delete_menu_item(name).await.unwrap());
        assert_eq!(db.get_all_menu_items().await.unwrap(), Vec::<Link>::new());
    }

    #[test]
    fn content_names_match_the_javascript_package() {
        // contentName('menu-item', { label: 'Home', to: '/' }) in js/src
        let name = content_name("menu-item", &json!({"label": "Home", "to": "/"}));
        assert_eq!(name, "menu-item-d6f506b022f3");
        // Keys keep their order, like JSON.stringify
        assert_ne!(
            name,
            content_name("menu-item", &json!({"to": "/", "label": "Home"}))
        );
    }

    #[test]
    fn lists_the_database_files() {
        let files = database_files(Path::new("/data/db.links"));
        assert_eq!(files[0], PathBuf::from("/data/db.links"));
        assert_eq!(files[1], PathBuf::from("/data/db.links.lock"));
        assert_eq!(files[2], PathBuf::from("/data/db.names.links"));
    }

    #[tokio::test]
    async fn clears_and_removes_databases() {
        let db = LinkDBService::in_memory();
        db.ensure_types(false).await.unwrap();
        assert!(db.clear_database().await.unwrap());
        assert_eq!(db.read_all_links().await.unwrap(), Vec::<Link>::new());
        db.ensure_types(false).await.unwrap();
        db.remove_database().await.unwrap();
        assert_eq!(db.read_all_links().await.unwrap(), Vec::<Link>::new());
    }
}
