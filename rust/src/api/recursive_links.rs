//! `RecursiveLinks` - nested values stored as name-first links, and traversals
//! that terminate on cyclic links.
//!
//! A [`Nested`] value is what JavaScript writes as nested arrays and objects:
//!
//! - `[[1, 2], [3, 4]]` creates the doublets `(1 2)` and `(3 4)`;
//! - `{ colors: [red, green, blue] }` creates the sequence `colors`;
//! - `{ "1": [1, { "2": [5, 6] }, 3, 4] }` is `('1': 1 ('2': 5 6) 3 4)`.
//!
//! A list with two elements is a doublet. Any other list is an explicit
//! sequence:
//!
//! ```text
//! (colors: sequence colors)    the sequence is an instance of `sequence`
//! (colors.1: colors red)       element 1
//! (colors.2: colors.1 green)   element 2 follows element 1
//! (colors.3: colors.2 blue)    element 3 follows element 2
//! ```
//!
//! Anonymous sequences get a name derived from their content (`seq-…`).
//! Links may refer to each other in cycles; every traversal here keeps a
//! visited set (or the set of references being expanded) and an explicit
//! stack or queue, so it ends on self-loops and cycles and does not grow the
//! call stack with the depth of the data.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use thiserror::Error;
use tracing::{error, warn};

use crate::api::ilinks::{ILinks, ILinksError, LinkConstants};
use crate::references::{node_reference, node_values, parse_notation, Link, Node, Reference};
use crate::services::link_db_service::{
    check_reference, content_name, LinkDBError, LinkDBService, NewLink,
};
use crate::types::SEQUENCE_TYPE;

/// Errors that can occur in recursive operations
#[derive(Error, Debug)]
pub enum RecursiveLinksError {
    /// The database refused or failed the operation
    #[error(transparent)]
    LinkDB(#[from] LinkDBError),

    /// An `ILinks` operation failed
    #[error(transparent)]
    ILinks(#[from] ILinksError),

    /// Input that cannot be stored
    #[error("{0}")]
    InvalidInput(String),

    /// An operation that would silently change stored links
    #[error("{0}")]
    Refused(String),

    /// Text that is not valid links notation
    #[error("Failed to parse links notation: {0}")]
    Notation(String),
}

/// A nested value: a reference, a list or named entries.
///
/// Lists are shared (`Arc`), so cloning a value is cheap and
/// [`RecursiveLinks::read_as_nested`] returns the same list for every
/// occurrence of a link. A `Nested` cannot contain itself; a cycle is stored by
/// naming a link and referring to the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nested {
    /// A name or an address
    Ref(Reference),
    /// A list: two elements are a doublet, any other number a sequence
    List(Arc<[Nested]>),
    /// Named entries, like a JavaScript object. Each entry is the named link
    /// `(name: elements…)`; inside a list every entry is one element.
    Object(Vec<(String, Vec<Nested>)>),
}

impl Nested {
    /// A list of values.
    pub fn list<T: Into<Self>>(items: impl IntoIterator<Item = T>) -> Self {
        Self::List(items.into_iter().map(Into::into).collect())
    }

    /// An object with one entry, `(name: items…)`.
    pub fn named<T: Into<Self>>(
        name: impl Into<String>,
        items: impl IntoIterator<Item = T>,
    ) -> Self {
        Self::Object(vec![(
            name.into(),
            items.into_iter().map(Into::into).collect(),
        )])
    }
}

impl From<Reference> for Nested {
    fn from(reference: Reference) -> Self {
        Self::Ref(reference)
    }
}

impl From<&str> for Nested {
    fn from(name: &str) -> Self {
        Self::Ref(name.into())
    }
}

impl From<u64> for Nested {
    fn from(address: u64) -> Self {
        Self::Ref(address.into())
    }
}

impl From<Vec<Self>> for Nested {
    fn from(items: Vec<Self>) -> Self {
        Self::List(items.into())
    }
}

/// Name of the link that holds element `position` (1-based) of a sequence,
/// e.g. `colors.2`.
pub fn sequence_element_name(sequence: &str, position: usize) -> String {
    format!("{sequence}.{position}")
}

/// Read the elements of the sequence `sequence` among `links`.
///
/// See [`RecursiveLinks::create_sequence`]. Returns None when `sequence` is
/// not a sequence. The walk stops at the first element that does not follow
/// the previous one.
pub fn sequence_elements(sequence: &str, links: &[Link]) -> Option<Vec<Reference>> {
    walk_sequence(sequence, &links_by_id(links))
}

fn links_by_id(links: &[Link]) -> HashMap<&Reference, &Link> {
    links.iter().map(|link| (&link.id, link)).collect()
}

fn walk_sequence(sequence: &str, by_id: &HashMap<&Reference, &Link>) -> Option<Vec<Reference>> {
    let head_id = Reference::name(sequence);
    let head = by_id.get(&head_id)?;
    if head.source != SEQUENCE_TYPE || head.target != head_id {
        return None;
    }
    let mut elements = Vec::new();
    let mut previous = head_id;
    // Every step consumes a distinct link, so the walk ends even on bad data
    for position in 1..=by_id.len() {
        let Some(link) = by_id.get(&Reference::Name(sequence_element_name(sequence, position)))
        else {
            break;
        };
        if link.source != previous {
            break;
        }
        elements.push(link.target.clone());
        previous = link.id.clone();
    }
    Some(elements)
}

/// Expand `reference` among `links` into nested lists (see
/// [`RecursiveLinks::read_as_nested`]).
pub fn expand_nested(reference: &Reference, links: &[Link]) -> Nested {
    struct Frame {
        reference: Reference,
        children: Vec<Reference>,
        result: Vec<Nested>,
        next: usize,
    }

    let by_id = links_by_id(links);
    let sequences: HashMap<&Reference, Vec<Reference>> = links
        .iter()
        .filter(|link| link.source == SEQUENCE_TYPE && link.target == link.id)
        .filter_map(|link| {
            let elements = walk_sequence(link.id.as_name()?, &by_id)?;
            Some((&link.id, elements))
        })
        .collect();
    let children_of = |reference: &Reference| -> Option<Vec<Reference>> {
        if let Some(elements) = sequences.get(reference) {
            return Some(elements.clone());
        }
        let link = by_id.get(reference)?;
        if link.is_point() {
            return None;
        }
        Some(vec![link.source.clone(), link.target.clone()])
    };

    let Some(children) = children_of(reference) else {
        return Nested::Ref(reference.clone());
    };
    // Iterative depth-first expansion; `on_path` holds the references being
    // expanded and `expanded` the value of each reference expanded so far
    let mut on_path = HashSet::from([reference.clone()]);
    let mut expanded: HashMap<Reference, Nested> = HashMap::new();
    let mut stack = vec![Frame {
        reference: reference.clone(),
        children,
        result: Vec::new(),
        next: 0,
    }];
    loop {
        let frame = stack.last_mut().expect("the root frame is popped last");
        if frame.next == frame.children.len() {
            let done = stack.pop().expect("a frame is on the stack");
            on_path.remove(&done.reference);
            let value = Nested::List(done.result.into());
            match stack.last_mut() {
                Some(parent) => {
                    parent.result.push(value.clone());
                    expanded.insert(done.reference, value);
                }
                None => return value,
            }
            continue;
        }
        let child = frame.children[frame.next].clone();
        frame.next += 1;
        if let Some(value) = expanded.get(&child) {
            frame.result.push(value.clone());
            continue;
        }
        let grandchildren = if on_path.contains(&child) {
            None
        } else {
            children_of(&child)
        };
        match grandchildren {
            None => frame.result.push(Nested::Ref(child)),
            Some(children) => {
                on_path.insert(child.clone());
                stack.push(Frame {
                    reference: child,
                    children,
                    result: Vec::new(),
                    next: 0,
                });
            }
        }
    }
}

/// The links reachable from `root` through children (links whose source is
/// the parent), root first, each link once.
pub fn reachable_links(root: &Reference, links: &[Link]) -> Vec<Link> {
    let Some(root) = links.iter().find(|link| link.id == *root) else {
        return Vec::new();
    };
    let mut children: HashMap<&Reference, Vec<&Link>> = HashMap::new();
    for link in links {
        children.entry(&link.source).or_default().push(link);
    }
    let mut visited = HashSet::from([&root.id]);
    let mut queue = VecDeque::from([root]);
    let mut reached = Vec::new();
    while let Some(link) = queue.pop_front() {
        reached.push(link.clone());
        for child in children.get(&link.id).into_iter().flatten() {
            if visited.insert(&child.id) {
                queue.push_back(child);
            }
        }
    }
    reached
}

/// One part of a list being stored: a reference, or a list to store first
/// (named when it comes from an object entry).
#[derive(Clone, Copy)]
enum Part<'a> {
    Ref(&'a Reference),
    Value(Option<&'a str>, &'a [Nested]),
}

/// A list being stored by [`RecursiveLinks::create_value`].
struct CreateFrame<'a> {
    name: Option<&'a str>,
    parts: Vec<Part<'a>>,
    next: usize,
    elements: Vec<Reference>,
}

impl<'a> CreateFrame<'a> {
    fn new(name: Option<&'a str>, items: &'a [Nested]) -> Result<Self, RecursiveLinksError> {
        if items.is_empty() {
            return Err(RecursiveLinksError::InvalidInput(
                "Cannot create sequence from empty array".to_string(),
            ));
        }
        let mut parts = Vec::with_capacity(items.len());
        for item in items {
            match item {
                Nested::Ref(reference) => parts.push(Part::Ref(reference)),
                Nested::List(list) => parts.push(Part::Value(None, list)),
                // An object contributes one element per entry, as in links notation
                Nested::Object(entries) => parts.extend(
                    entries
                        .iter()
                        .map(|(name, list)| Part::Value(Some(name.as_str()), list.as_slice())),
                ),
            }
        }
        Ok(Self {
            name,
            parts,
            next: 0,
            elements: Vec::new(),
        })
    }
}

/// A piece of links notation still to be written by [`RecursiveLinks::to_links_notation`].
enum Piece<'a> {
    Text(&'static str),
    Ref(&'a Reference),
    Items(Option<&'a str>, &'a [Nested]),
    Entries(&'a [(String, Vec<Nested>)]),
}

impl<'a> Piece<'a> {
    fn of(item: &'a Nested) -> Self {
        match item {
            Nested::Ref(reference) => Self::Ref(reference),
            Nested::List(items) => Self::Items(None, items),
            Nested::Object(entries) => Self::Entries(entries.as_slice()),
        }
    }
}

/// Push `parts` so that they are popped in order, separated by spaces.
fn push_joined<'a>(pieces: &mut Vec<Piece<'a>>, parts: Vec<Piece<'a>>) {
    for (index, part) in parts.into_iter().enumerate().rev() {
        pieces.push(part);
        if index > 0 {
            pieces.push(Piece::Text(" "));
        }
    }
}

/// `RecursiveLinks` - Recursive wrapper for `ILinks` that supports nested
/// values and cycle-safe traversals.
#[derive(Debug, Default)]
pub struct RecursiveLinks {
    links: ILinks,
}

impl RecursiveLinks {
    /// `RecursiveLinks` for the database file `db_path` (default `data/linkdb.links`).
    pub fn new(db_path: Option<PathBuf>) -> Self {
        Self::from_links(ILinks::new(db_path))
    }

    /// `RecursiveLinks` backed by the in-memory clink emulator.
    pub fn in_memory() -> Self {
        Self::from_links(ILinks::in_memory())
    }

    /// `RecursiveLinks` over an existing `ILinks`.
    pub const fn from_links(links: ILinks) -> Self {
        Self { links }
    }

    /// The underlying `ILinks` (it shares the database).
    pub const fn links(&self) -> &ILinks {
        &self.links
    }

    /// The underlying database service.
    pub const fn db(&self) -> &LinkDBService {
        self.links.db()
    }

    /// Get all links from the database.
    pub async fn get_all_links(&self) -> Result<Vec<Link>, RecursiveLinksError> {
        Ok(self.db().read_all_links().await?)
    }

    /// The links whose source is `parent`.
    pub async fn get_children(
        &self,
        parent: impl Into<Reference>,
    ) -> Result<Vec<Link>, RecursiveLinksError> {
        let parent = parent.into();
        let mut links = self.get_all_links().await?;
        links.retain(|link| link.source == parent);
        Ok(links)
    }

    /// The links whose target is `child`.
    pub async fn get_parents(
        &self,
        child: impl Into<Reference>,
    ) -> Result<Vec<Link>, RecursiveLinksError> {
        let child = child.into();
        let mut links = self.get_all_links().await?;
        links.retain(|link| link.target == child);
        Ok(links)
    }

    /// The link `root` and every link reachable from it through children
    /// (links whose source is the parent), root first. Each link appears
    /// once, so self-loops and cycles end the walk instead of repeating it.
    /// Empty when `root` does not exist.
    pub async fn tree_links(
        &self,
        root: impl Into<Reference>,
    ) -> Result<Vec<Link>, RecursiveLinksError> {
        let root = root.into();
        Ok(reachable_links(&root, &self.get_all_links().await?))
    }

    /// Count the links in the tree of `root` (see [`tree_links`](Self::tree_links)).
    pub async fn count_tree(
        &self,
        root: impl Into<Reference>,
    ) -> Result<usize, RecursiveLinksError> {
        Ok(self.tree_links(root).await?.len())
    }

    /// Create an anonymous link `(source target)`.
    pub async fn create_link(
        &self,
        source: impl Into<Reference>,
        target: impl Into<Reference>,
    ) -> Result<Link, RecursiveLinksError> {
        Ok(self.db().create_link(source, target).await?)
    }

    /// Delete a link. With `recursive`, the links of its tree (see
    /// [`tree_links`](Self::tree_links)) are deleted too, the deepest first.
    /// clink also deletes every link that refers to a deleted one.
    ///
    /// Returns true if the link existed.
    pub async fn delete_link(
        &self,
        id: impl Into<Reference>,
        recursive: bool,
    ) -> Result<bool, RecursiveLinksError> {
        let id = id.into();
        if !recursive {
            return Ok(self.db().delete_link(id).await?);
        }
        let tree = self.tree_links(id).await?;
        if tree.is_empty() {
            return Ok(false);
        }
        for link in tree.iter().rev() {
            // A link that clink already deleted with another one is skipped
            self.db().delete_link(link.id.clone()).await?;
        }
        Ok(true)
    }

    /// Create links from nested lists: `[[1, 2], [3, 4]]` creates `(1 2)` and
    /// `(3 4)`. Every list item needs at least two elements; an object item
    /// creates its named entries. Plain references are skipped.
    ///
    /// Returns the references of the created links: addresses for anonymous
    /// doublets, names for sequences and named links.
    pub async fn create_from_nested_array(
        &self,
        items: &[Nested],
    ) -> Result<Vec<Reference>, RecursiveLinksError> {
        let mut names = BTreeMap::new();
        let mut references = Vec::new();
        let result: Result<(), RecursiveLinksError> = async {
            for item in items {
                match item {
                    Nested::List(list) => {
                        if list.len() < 2 {
                            return Err(RecursiveLinksError::InvalidInput(
                                "Array items must have at least 2 elements [source, target]"
                                    .to_string(),
                            ));
                        }
                        references.push(self.create_value(None, list, &mut names).await?);
                    }
                    Nested::Object(entries) => {
                        for (name, list) in entries {
                            references.push(self.create_value(Some(name), list, &mut names).await?);
                        }
                    }
                    Nested::Ref(reference) => {
                        warn!(%reference, "Skipping non-array item in nested array");
                    }
                }
            }
            Ok(())
        }
        .await;
        result.inspect_err(|err| error!(error = %err, "Failed to create from nested array"))?;
        Ok(references)
    }

    /// Create links from named entries: `{ "1": [1, { "2": [5, 6] }, 3, 4] }`
    /// is `('1': 1 ('2': 5 6) 3 4)`. An entry with two elements is a named
    /// doublet, any other number a named sequence.
    ///
    /// Returns every name created, nested ones included, with its reference.
    pub async fn create_from_nested_object(
        &self,
        entries: &[(String, Vec<Nested>)],
    ) -> Result<BTreeMap<String, Reference>, RecursiveLinksError> {
        let mut names = BTreeMap::new();
        let result: Result<(), RecursiveLinksError> = async {
            for (name, list) in entries {
                self.create_value(Some(name), list, &mut names).await?;
            }
            Ok(())
        }
        .await;
        result.inspect_err(|err| error!(error = %err, "Failed to create from nested object"))?;
        Ok(names)
    }

    /// Store one list, its nested lists first: a doublet for two elements,
    /// otherwise a sequence. Uses an explicit stack, so deep input does not
    /// grow the call stack.
    async fn create_value(
        &self,
        name: Option<&str>,
        items: &[Nested],
        names: &mut BTreeMap<String, Reference>,
    ) -> Result<Reference, RecursiveLinksError> {
        let mut stack = vec![CreateFrame::new(name, items)?];
        loop {
            let frame = stack.last_mut().expect("the first frame is popped last");
            if frame.next == frame.parts.len() {
                let done = stack.pop().expect("a frame is on the stack");
                let reference = self.store_elements(done.elements, done.name).await?;
                if let Some(name) = done.name {
                    names.insert(name.to_string(), reference.clone());
                }
                match stack.last_mut() {
                    Some(parent) => parent.elements.push(reference),
                    None => return Ok(reference),
                }
                continue;
            }
            let part = frame.parts[frame.next];
            frame.next += 1;
            match part {
                Part::Ref(reference) => frame.elements.push(reference.clone()),
                Part::Value(name, list) => stack.push(CreateFrame::new(name, list)?),
            }
        }
    }

    async fn store_elements(
        &self,
        elements: Vec<Reference>,
        name: Option<&str>,
    ) -> Result<Reference, RecursiveLinksError> {
        if let [source, target] = elements.as_slice() {
            let link = match name {
                None => {
                    self.db()
                        .create_link(source.clone(), target.clone())
                        .await?
                }
                Some(name) => {
                    self.db()
                        .create_named_link(name, source.clone(), target.clone())
                        .await?
                }
            };
            return Ok(link.id);
        }
        self.create_sequence(&elements, name).await
    }

    /// Store references as an explicit sequence: `(name: sequence name)` and
    /// one named link per element, each pointing at the previous one. The
    /// name defaults to one derived from the content.
    ///
    /// Storing the same elements again returns the name; a name that already
    /// holds other elements or another link is an error.
    pub async fn create_sequence(
        &self,
        elements: &[Reference],
        name: Option<&str>,
    ) -> Result<Reference, RecursiveLinksError> {
        if elements.is_empty() {
            return Err(RecursiveLinksError::InvalidInput(
                "Cannot create sequence from empty array".to_string(),
            ));
        }
        for element in elements {
            check_reference(element, "element")?;
        }
        let sequence = name.map_or_else(
            || {
                let content = elements.iter().map(Reference::to_json).collect();
                content_name("seq", &serde_json::Value::Array(content))
            },
            str::to_string,
        );
        let db = self.db();
        db.require_types(&[SEQUENCE_TYPE])?;
        db.ensure_types(false).await?;

        let stored = db.read_all_links().await?;
        // Addresses of named links are printed as names; missing addresses are refused
        let aliases = db.resolve_addresses(elements, Some(&stored)).await?;
        let resolved: Vec<Reference> = elements
            .iter()
            .map(|element| {
                element
                    .as_address()
                    .and_then(|address| aliases.get(&address))
                    .unwrap_or(element)
                    .clone()
            })
            .collect();
        if let Some(current) = sequence_elements(&sequence, &stored) {
            if current == resolved {
                return Ok(Reference::Name(sequence));
            }
            let held: Vec<String> = current.iter().map(ToString::to_string).collect();
            return Err(RecursiveLinksError::Refused(format!(
                "Sequence {} already holds ({})",
                Reference::name(sequence),
                held.join(" ")
            )));
        }

        let mut links = vec![NewLink::named(
            sequence.as_str(),
            SEQUENCE_TYPE,
            sequence.as_str(),
        )];
        let mut previous = sequence.clone();
        for (index, element) in resolved.into_iter().enumerate() {
            let id = sequence_element_name(&sequence, index + 1);
            links.push(NewLink::named(id.as_str(), previous, element));
            previous = id;
        }
        // create_links refuses names that are used by other links
        db.create_links(&links, Some(&stored)).await?;
        Ok(Reference::Name(sequence))
    }

    /// Read the elements of a sequence created by
    /// [`create_sequence`](Self::create_sequence). Returns None when
    /// `sequence` is not a sequence.
    pub async fn read_sequence(
        &self,
        sequence: &str,
    ) -> Result<Option<Vec<Reference>>, RecursiveLinksError> {
        Ok(sequence_elements(sequence, &self.get_all_links().await?))
    }

    /// Expand a reference into nested lists: a sequence becomes the list of
    /// its elements, a doublet `[source, target]`, and a point (a link whose
    /// source and target are itself, such as `(1: 1 1)`) or an unknown
    /// reference stays a reference. Each link is expanded once: a reference
    /// that occurs inside its own expansion (a cycle) is returned as the
    /// reference itself, and any other repeat is the same shared list as its
    /// first expansion, so shared structure is read in linear time. The walk
    /// uses an explicit stack.
    pub async fn read_as_nested(
        &self,
        reference: impl Into<Reference>,
    ) -> Result<Nested, RecursiveLinksError> {
        let reference = reference.into();
        Ok(expand_nested(&reference, &self.get_all_links().await?))
    }

    /// Read the links matching `restriction` (see [`ILinks::count`]) as
    /// `[source, target]` lists.
    pub async fn read_as_nested_array(
        &self,
        restriction: Option<&[Reference]>,
    ) -> Result<Vec<Nested>, RecursiveLinksError> {
        let mut result = Vec::new();
        let mut visited = HashSet::new();
        self.links
            .each(
                restriction,
                Some(|link: &Link| {
                    if visited.insert(link.id.clone()) {
                        result.push(Nested::list([link.source.clone(), link.target.clone()]));
                    }
                    LinkConstants::Continue
                }),
            )
            .await
            .inspect_err(|err| error!(error = %err, "Failed to read as nested array"))?;
        Ok(result)
    }

    /// Convert a nested value to links notation:
    ///
    /// - `[[1, 2], [3, 4]]` gives `((1 2) (3 4))`;
    /// - `{ "1": [1, { "2": [5, 6] }, 3, 4] }` gives `(('1': 1 ('2': 5 6) 3 4))`.
    ///
    /// Addresses are written as numbers and names as names; names made of
    /// digits are quoted so that they are not read back as addresses. Empty
    /// names and names starting with `$` (which clink reads as variables) are
    /// refused with [`RecursiveLinksError::InvalidInput`].
    pub fn to_links_notation(input: &Nested) -> Result<String, RecursiveLinksError> {
        let query = |reference: &Reference| {
            reference
                .to_query()
                .map_err(|error| RecursiveLinksError::InvalidInput(error.0))
        };
        let mut out = String::new();
        let mut pieces = match input {
            Nested::Object(entries) => {
                vec![Piece::Text(")"), Piece::Entries(entries), Piece::Text("(")]
            }
            other => vec![Piece::of(other)],
        };
        // Explicit stack instead of recursion, so deep input cannot overflow it
        while let Some(piece) = pieces.pop() {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Ref(reference) => out.push_str(&query(reference)?),
                Piece::Items(name, items) => {
                    out.push('(');
                    if let Some(name) = name {
                        out.push_str(&query(&Reference::name(name))?);
                        out.push_str(": ");
                    }
                    pieces.push(Piece::Text(")"));
                    push_joined(&mut pieces, items.iter().map(Piece::of).collect());
                }
                Piece::Entries(entries) => push_joined(
                    &mut pieces,
                    entries
                        .iter()
                        .map(|(name, items)| Piece::Items(Some(name.as_str()), items.as_slice()))
                        .collect(),
                ),
            }
        }
        Ok(out)
    }

    /// Parse links notation with the links-notation parser:
    ///
    /// - `((1 2) (3 4))` gives `[[1, 2], [3, 4]]`;
    /// - `(a: b c)` gives `[{ a: [b, c] }]`.
    ///
    /// Unquoted digits are addresses; everything else is a name.
    pub fn parse_links_notation(notation: &str) -> Result<Vec<Nested>, RecursiveLinksError> {
        let nodes = parse_notation(notation).map_err(RecursiveLinksError::Notation)?;
        if let [node] = nodes.as_slice() {
            return Ok(convert_node(node));
        }
        Ok(nodes
            .iter()
            .map(|node| {
                let mut converted = convert_node(node);
                if node_reference(node).is_some() && converted.len() == 1 {
                    converted.remove(0)
                } else {
                    Nested::List(converted.into())
                }
            })
            .collect())
    }
}

/// A named node becomes an object entry, an unnamed one a list.
fn wrap_node(node: &Node, values: Vec<Nested>) -> Nested {
    match node_reference(node) {
        Some(id) => Nested::Object(vec![(id.value.clone(), values)]),
        None => Nested::List(values.into()),
    }
}

/// Convert one top-level node into the elements of its list (a named node
/// gives one object). Uses an explicit stack, so deep input cannot overflow it.
fn convert_node(top: &Node) -> Vec<Nested> {
    struct Frame<'a> {
        node: &'a Node,
        out: Vec<Nested>,
        next: usize,
    }

    if node_values(top).is_empty() {
        return node_reference(top)
            .map(|reference| Nested::Ref(Reference::from_syntax(reference)))
            .into_iter()
            .collect();
    }
    let mut stack = vec![Frame {
        node: top,
        out: Vec::new(),
        next: 0,
    }];
    loop {
        let frame = stack.last_mut().expect("the top frame is popped last");
        let values = node_values(frame.node);
        if frame.next == values.len() {
            let done = stack.pop().expect("a frame is on the stack");
            if let Some(parent) = stack.last_mut() {
                parent.out.push(wrap_node(done.node, done.out));
                continue;
            }
            return match node_reference(top) {
                Some(_) => vec![wrap_node(top, done.out)],
                None => done.out,
            };
        }
        let child = &values[frame.next];
        frame.next += 1;
        if node_values(child).is_empty() {
            frame.out.push(node_reference(child).map_or_else(
                || Nested::List(Arc::new([])),
                |reference| Nested::Ref(Reference::from_syntax(reference)),
            ));
        } else {
            stack.push(Frame {
                node: child,
                out: Vec::new(),
                next: 0,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::references::LinkChange;

    fn r(reference: impl Into<Reference>) -> Nested {
        Nested::Ref(reference.into())
    }

    fn names(items: &[&str]) -> Nested {
        Nested::list(items.iter().copied())
    }

    fn entry(name: &str, items: Vec<Nested>) -> (String, Vec<Nested>) {
        (name.to_string(), items)
    }

    fn notation(input: &Nested) -> String {
        RecursiveLinks::to_links_notation(input).unwrap()
    }

    fn parse(text: &str) -> Vec<Nested> {
        RecursiveLinks::parse_links_notation(text).unwrap()
    }

    fn named_links(links: &[(&str, &str, &str)]) -> Vec<NewLink> {
        links
            .iter()
            .map(|(id, source, target)| NewLink::named(*id, *source, *target))
            .collect()
    }

    #[test]
    fn writes_nested_lists_and_objects_as_notation() {
        let pairs = Nested::list([Nested::list([1_u64, 2]), Nested::list([3_u64, 4])]);
        assert_eq!(notation(&pairs), "((1 2) (3 4))");
        assert_eq!(
            notation(&Nested::list([names(&["home", "settings"])])),
            "((home settings))"
        );
        let nested = Nested::list([Nested::list([names(&["a", "b"]), r("c")])]);
        assert_eq!(notation(&nested), "(((a b) c))");
        // Names made of digits are quoted so they are not read back as addresses
        assert_eq!(
            notation(&Nested::list([Nested::list([r("42"), r(42_u64)])])),
            "(('42' 42))"
        );
        assert_eq!(
            notation(&Nested::list([names(&["a b", "it's"])])),
            "(('a b' \"it's\"))"
        );
        let object = Nested::Object(vec![entry(
            "1",
            vec![r(1_u64), Nested::named("2", [5_u64, 6]), r(3_u64), r(4_u64)],
        )]);
        assert_eq!(notation(&object), "(('1': 1 ('2': 5 6) 3 4))");
        assert_eq!(
            notation(&Nested::named("colors", ["red", "green"])),
            "((colors: red green))"
        );
        assert_eq!(notation(&r("x")), "x");
    }

    #[test]
    fn refuses_names_that_clink_reads_as_variables_or_cannot_store() {
        // Like formatReference in JavaScript: clink would read `$x` back as a
        // variable, and an empty name is no reference at all
        for input in [
            Nested::list([r("$x"), r(5_u64)]),
            Nested::named("$x", ["a", "b"]),
            Nested::Object(vec![entry("$x", vec![r("a")])]),
            Nested::list([r(""), r("a")]),
        ] {
            let error = RecursiveLinks::to_links_notation(&input).unwrap_err();
            assert!(
                matches!(error, RecursiveLinksError::InvalidInput(_)),
                "{error}"
            );
        }
    }

    #[test]
    fn parses_notation_with_the_links_notation_parser() {
        let pairs = vec![Nested::list([1_u64, 2]), Nested::list([3_u64, 4])];
        assert_eq!(parse("((1 2) (3 4))"), pairs);
        assert_eq!(parse("(5 6)"), vec![r(5_u64), r(6_u64)]);
        assert_eq!(parse("(1 2 3)"), vec![r(1_u64), r(2_u64), r(3_u64)]);
        assert_eq!(parse("(home settings)"), vec![r("home"), r("settings")]);
        assert_eq!(parse("('42' 42)"), vec![r("42"), r(42_u64)]);
        assert_eq!(parse("(a: b c)"), vec![Nested::named("a", ["b", "c"])]);
        assert_eq!(
            parse("(x (a: b c) y)"),
            vec![r("x"), Nested::named("a", ["b", "c"]), r("y")]
        );
        assert!(RecursiveLinks::parse_links_notation("((a b)").is_err());
    }

    #[test]
    fn round_trips_nested_lists_and_objects() {
        for original in [
            vec![Nested::list([1_u64, 2]), Nested::list([3_u64, 4])],
            vec![
                Nested::list([r("home"), names(&["a", "b"])]),
                Nested::list([r("42"), r(7_u64)]),
            ],
            vec![names(&["red", "green", "blue"])],
        ] {
            assert_eq!(parse(&notation(&Nested::from(original.clone()))), original);
        }
        let object = Nested::named(
            "outer",
            [r("x"), Nested::named("inner", ["y", "z"]), r("w")],
        );
        let text = notation(&object);
        assert_eq!(text, "((outer: x (inner: y z) w))");
        assert_eq!(parse(&text), vec![object]);
    }

    #[test]
    fn writes_and_parses_deep_input_without_recursion() {
        let mut deep = r("leaf");
        for _ in 0..20_000 {
            deep = Nested::list([deep, r("x")]);
        }
        let text = notation(&deep);
        assert!(text.starts_with("(((("));
        assert_eq!(text.len(), 20_000 * 4 + "leaf".len());
        // Drop the value without recursing through 20 000 levels
        let mut current = deep;
        while let Nested::List(items) = current {
            current = items[0].clone();
        }
    }

    #[tokio::test]
    async fn stores_two_element_lists_as_doublets() {
        let recursive = RecursiveLinks::in_memory();
        let created = recursive
            .create_from_nested_array(&[
                names(&["home", "settings"]),
                Nested::list([names(&["a", "b"]), r("c")]),
            ])
            .await
            .unwrap();
        let [pair, nested] = created.as_slice() else {
            panic!("expected two references, got {created:?}");
        };
        assert!(pair.as_address().is_some());
        assert!(nested.as_address().is_some());
        assert_eq!(
            recursive.read_as_nested(pair.clone()).await.unwrap(),
            names(&["home", "settings"])
        );
        assert_eq!(
            recursive.read_as_nested(nested.clone()).await.unwrap(),
            Nested::list([names(&["a", "b"]), r("c")])
        );
        // Addresses of stored links can be used as references
        let again = recursive
            .create_from_nested_array(&[Nested::list([Nested::Ref(pair.clone()), r("c")])])
            .await
            .unwrap();
        assert_eq!(
            recursive.read_as_nested(again[0].clone()).await.unwrap(),
            Nested::list([names(&["home", "settings"]), r("c")])
        );
        assert_eq!(
            recursive.links().db().read_all_links().await.unwrap().len(),
            recursive.get_all_links().await.unwrap().len()
        );
    }

    #[tokio::test]
    async fn refuses_missing_addresses_and_short_input() {
        let recursive = RecursiveLinks::in_memory();
        let error = recursive
            .create_from_nested_array(&[Nested::list([1_u64, 2])])
            .await
            .unwrap_err();
        assert!(
            error.to_string().starts_with("Address 1 does not exist"),
            "{error}"
        );
        assert_eq!(recursive.get_all_links().await.unwrap(), Vec::<Link>::new());

        let error = recursive
            .create_from_nested_array(&[names(&["x"])])
            .await
            .unwrap_err();
        assert!(error.to_string().contains("at least 2 elements"), "{error}");
        let error = recursive
            .create_from_nested_array(&[Nested::list([Nested::list::<Nested>([]), r("x")])])
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "Cannot create sequence from empty array");
        let error = recursive.create_sequence(&[], None).await.unwrap_err();
        assert_eq!(error.to_string(), "Cannot create sequence from empty array");
        let error = recursive
            .create_from_nested_array(&[Nested::list([r("x"), r(0_u64)])])
            .await
            .unwrap_err();
        assert!(error.to_string().contains("NULL"), "{error}");
        assert_eq!(recursive.get_all_links().await.unwrap(), Vec::<Link>::new());
    }

    #[tokio::test]
    async fn stores_longer_lists_as_explicit_sequences() {
        let recursive = RecursiveLinks::in_memory();
        let created = recursive
            .create_from_nested_array(&[names(&["red", "green", "blue"])])
            .await
            .unwrap();
        let colors = created[0].as_name().unwrap().to_string();
        assert_eq!(
            colors,
            content_name("seq", &serde_json::json!(["red", "green", "blue"]))
        );
        let db = recursive.db();
        let read = |name: String| async move { db.read_link(name).await.unwrap() };
        assert_eq!(
            read(colors.clone()).await,
            Some(Link::new(colors.as_str(), "sequence", colors.as_str()))
        );
        assert_eq!(
            read(sequence_element_name(&colors, 1)).await,
            Some(Link::new(format!("{colors}.1"), colors.as_str(), "red"))
        );
        assert_eq!(
            read(sequence_element_name(&colors, 2)).await,
            Some(Link::new(
                format!("{colors}.2"),
                format!("{colors}.1"),
                "green"
            ))
        );
        assert_eq!(
            read(sequence_element_name(&colors, 3)).await,
            Some(Link::new(
                format!("{colors}.3"),
                format!("{colors}.2"),
                "blue"
            ))
        );
        let elements: Vec<Reference> = ["red", "green", "blue"].map(Reference::from).to_vec();
        assert_eq!(
            recursive.read_sequence(&colors).await.unwrap(),
            Some(elements)
        );
        assert_eq!(
            recursive.read_as_nested(colors.as_str()).await.unwrap(),
            names(&["red", "green", "blue"])
        );
        // The same content gives the same sequence
        assert_eq!(
            recursive
                .create_from_nested_array(&[names(&["red", "green", "blue"])])
                .await
                .unwrap(),
            created
        );
        // A one-element list is a sequence too when it is nested
        let single = recursive
            .create_from_nested_array(&[Nested::list([names(&["only"]), r("x")])])
            .await
            .unwrap();
        assert_eq!(
            recursive.read_as_nested(single[0].clone()).await.unwrap(),
            Nested::list([names(&["only"]), r("x")])
        );
    }

    #[tokio::test]
    async fn stores_named_doublets_and_sequences_from_objects() {
        let recursive = RecursiveLinks::in_memory();
        let created = recursive
            .create_from_nested_object(&[
                entry("pair", vec![r("a"), r("b")]),
                entry(
                    "outer",
                    vec![r("x"), Nested::named("inner", ["y", "z"]), r("w"), r("v")],
                ),
            ])
            .await
            .unwrap();
        let expected: BTreeMap<String, Reference> = ["pair", "inner", "outer"]
            .map(|name| (name.to_string(), Reference::name(name)))
            .into();
        assert_eq!(created, expected);
        assert_eq!(
            recursive.db().read_link("pair").await.unwrap(),
            Some(Link::new("pair", "a", "b"))
        );
        let elements: Vec<Reference> = ["x", "inner", "w", "v"].map(Reference::from).to_vec();
        assert_eq!(
            recursive.read_sequence("outer").await.unwrap(),
            Some(elements.clone())
        );
        assert_eq!(
            recursive.read_as_nested("outer").await.unwrap(),
            Nested::list([r("x"), names(&["y", "z"]), r("w"), r("v")])
        );

        // Names are not renamed or redefined
        let before = recursive.get_all_links().await.unwrap();
        let error = recursive
            .create_from_nested_object(&[entry("pair", vec![r("a"), r("c")])])
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Link name pair is already used by (pair: a b)"
        );
        let other: Vec<Reference> = ["p", "q", "r"].map(Reference::from).to_vec();
        let error = recursive
            .create_sequence(&other, Some("outer"))
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Sequence outer already holds (x inner w v)"
        );
        let error = recursive
            .create_sequence(&elements[..2], Some("outer"))
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("Sequence outer already holds"),
            "{error}"
        );
        let error = recursive
            .create_sequence(&other, Some("pair"))
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Link name pair is already used by (pair: a b)"
        );
        assert_eq!(recursive.get_all_links().await.unwrap(), before);
        assert_eq!(
            recursive
                .create_sequence(&elements, Some("outer"))
                .await
                .unwrap(),
            "outer"
        );
    }

    #[tokio::test]
    async fn stores_self_referential_sequences_by_name() {
        let recursive = RecursiveLinks::in_memory();
        let created = recursive
            .create_from_nested_object(&[entry("loop", vec![r("loop"), r("a"), r("b")])])
            .await
            .unwrap();
        assert_eq!(created.get("loop"), Some(&Reference::name("loop")));
        let elements: Vec<Reference> = ["loop", "a", "b"].map(Reference::from).to_vec();
        assert_eq!(
            recursive.read_sequence("loop").await.unwrap(),
            Some(elements)
        );
        assert_eq!(
            recursive.read_as_nested("loop").await.unwrap(),
            names(&["loop", "a", "b"])
        );
    }

    #[tokio::test]
    async fn expands_self_loops_two_cycles_and_points_without_looping() {
        let recursive = RecursiveLinks::in_memory();
        recursive
            .db()
            .create_links(
                &named_links(&[
                    ("a", "b", "x"),
                    ("b", "a", "x"),
                    ("loop", "loop", "x"),
                    ("self", "self", "self"),
                ]),
                None,
            )
            .await
            .unwrap();
        assert_eq!(
            recursive.read_as_nested("loop").await.unwrap(),
            names(&["loop", "x"])
        );
        assert_eq!(
            recursive.read_as_nested("a").await.unwrap(),
            Nested::list([names(&["a", "x"]), r("x")])
        );
        assert_eq!(
            recursive.read_as_nested("b").await.unwrap(),
            Nested::list([names(&["b", "x"]), r("x")])
        );
        // Points and unknown references stay references
        assert_eq!(recursive.read_as_nested("self").await.unwrap(), r("self"));
        assert_eq!(recursive.read_as_nested("x").await.unwrap(), r("x"));
        assert_eq!(
            recursive.read_as_nested("unknown").await.unwrap(),
            r("unknown")
        );
        assert_eq!(recursive.read_sequence("a").await.unwrap(), None);
    }

    #[tokio::test]
    async fn stops_reading_a_sequence_whose_elements_do_not_follow_each_other() {
        let recursive = RecursiveLinks::in_memory();
        recursive
            .db()
            .create_links(
                &named_links(&[
                    ("S", SEQUENCE_TYPE, "S"),
                    ("S.1", "S", "a"),
                    ("S.2", "S", "b"),
                ]),
                None,
            )
            .await
            .unwrap();
        assert_eq!(
            recursive.read_sequence("S").await.unwrap(),
            Some(vec![Reference::name("a")])
        );
    }

    #[tokio::test]
    async fn reads_stored_links_as_pairs() {
        let recursive = RecursiveLinks::in_memory();
        recursive
            .create_from_nested_object(&[
                entry("pair", vec![r("a"), r("b")]),
                entry("other", vec![r("a"), r("c")]),
            ])
            .await
            .unwrap();
        let pair = recursive
            .read_as_nested_array(Some(&["pair".into()]))
            .await
            .unwrap();
        assert_eq!(pair, vec![names(&["a", "b"])]);
        let any = LinkConstants::any();
        let mut from_a = recursive
            .read_as_nested_array(Some(&[any.clone(), "a".into(), any]))
            .await
            .unwrap();
        from_a.sort_by_key(notation);
        // pair, other and the point (a: a a)
        assert_eq!(
            from_a,
            vec![names(&["a", "a"]), names(&["a", "b"]), names(&["a", "c"])]
        );
        // pair, other and the points a, b and c
        assert_eq!(recursive.read_as_nested_array(None).await.unwrap().len(), 5);
    }

    #[tokio::test]
    async fn tree_walks_and_recursive_deletes_end_on_self_loops_and_two_cycles() {
        let recursive = RecursiveLinks::in_memory();
        recursive
            .db()
            .create_links(
                &named_links(&[
                    ("p", "q", "x"),
                    ("q", "p", "x"),
                    ("loop", "loop", "y"),
                    ("leaf", "loop", "z"),
                ]),
                None,
            )
            .await
            .unwrap();
        let ids = |links: Vec<Link>| links.into_iter().map(|link| link.id).collect::<Vec<_>>();
        let sorted = |links: Vec<Link>| {
            let mut names: Vec<String> =
                links.into_iter().map(|link| link.id.to_string()).collect();
            names.sort();
            names
        };
        assert_eq!(
            sorted(recursive.get_children("loop").await.unwrap()),
            ["leaf", "loop"]
        );
        assert_eq!(
            sorted(recursive.get_parents("x").await.unwrap()),
            ["p", "q", "x"]
        );
        assert_eq!(
            ids(recursive.tree_links("p").await.unwrap()),
            vec![Reference::name("p"), "q".into()]
        );
        assert_eq!(
            ids(recursive.tree_links("loop").await.unwrap()),
            vec![Reference::name("loop"), "leaf".into()]
        );
        assert_eq!(recursive.count_tree("q").await.unwrap(), 2);
        assert_eq!(recursive.count_tree("missing").await.unwrap(), 0);

        assert!(recursive.delete_link("p", true).await.unwrap());
        assert!(recursive.delete_link("loop", true).await.unwrap());
        assert!(!recursive.delete_link("loop", true).await.unwrap());
        assert!(!recursive.delete_link("missing", false).await.unwrap());
        assert_eq!(
            sorted(recursive.get_all_links().await.unwrap()),
            ["x", "y", "z"]
        );
    }

    #[tokio::test]
    async fn creates_links_through_ilinks_on_the_same_database() {
        let recursive = RecursiveLinks::in_memory();
        let link = recursive.create_link("a", "b").await.unwrap();
        let mut changes = Vec::new();
        recursive
            .links()
            .delete(
                std::slice::from_ref(&link.id),
                Some(|change: LinkChange| changes.push(change)),
            )
            .await
            .unwrap();
        assert_eq!(changes[0].before, Some(link));
        assert_eq!(recursive.links().count(None).await.unwrap(), 2);
    }
}
