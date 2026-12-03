//! MenuStorageService - menus as graphs of named items, stored with clink.
//!
//! Link schema (names, not numbers):
//! - `(menu-item: type menu-item)` is the type marker from `types.lino`;
//! - `(menu-item-3f2a9c1b7d4e: menu-item menu-item-3f2a9c1b7d4e)` is an item,
//!   named after its content;
//! - `(child parent)` places an item under a parent. Items without a parent
//!   are root items.
//!
//! The item data is kept in JSON files, one per item. Menus are graphs: an
//! item may have several parents, be its own parent or be part of a cycle.
//! Traversals use worklists and visited sets, so they always terminate.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use thiserror::Error;
use tracing::{info, warn};

use super::data_files;
use super::link_db_service::{content_name, LinkDBError, LinkDBService, NewLink};
use crate::references::{Link, Reference};
use crate::types::MENU_ITEM_TYPE;

/// Default directory of the item JSON files.
pub const DEFAULT_MENU_DATA_DIR: &str = "data/menu-items";

/// Errors of [`MenuStorageService`].
#[derive(Debug, Error)]
pub enum MenuStorageError {
    /// The link database refused or failed the operation
    #[error(transparent)]
    LinkDB(#[from] LinkDBError),

    /// A parent that is neither stored nor stored in the same call
    #[error("Parent menu item {0} does not exist")]
    MissingParent(Reference),

    /// Reading or writing a data file failed
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// A data file is not valid JSON
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// The menu graph read out of a list of links.
///
/// - an item is an instance of the marker: `(name: menu-item name)`;
/// - a parent relation is a link `(child parent)` between two items.
///
/// Any shape is accepted, including an item that is its own parent and cycles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuGraph {
    /// Item names in link order
    pub items: Vec<Reference>,
    /// Parent relations `(child parent)` in link order
    pub relations: Vec<Link>,
    /// Relations by parent
    pub children: HashMap<Reference, Vec<Link>>,
    /// Relations by child
    pub parents: HashMap<Reference, Vec<Link>>,
}

impl MenuGraph {
    /// Whether `id` is a menu item.
    pub fn is_item(&self, id: &Reference) -> bool {
        self.items.contains(id)
    }

    /// Items without a parent, in link order.
    pub fn roots(&self) -> Vec<Reference> {
        self.items
            .iter()
            .filter(|item| !self.parents.contains_key(item))
            .cloned()
            .collect()
    }

    /// The relations `(child id)` below an item.
    pub fn children_of(&self, id: &Reference) -> &[Link] {
        self.children.get(id).map_or(&[], Vec::as_slice)
    }

    /// The relations `(id parent)` above an item.
    pub fn parents_of(&self, id: &Reference) -> &[Link] {
        self.parents.get(id).map_or(&[], Vec::as_slice)
    }
}

/// Read the menu graph out of a list of links (see [`MenuGraph`]).
pub fn read_menu_graph(links: &[Link]) -> MenuGraph {
    let items: Vec<Reference> = links
        .iter()
        .filter(|link| link.source == MENU_ITEM_TYPE && link.target == link.id)
        .map(|link| link.id.clone())
        .collect();
    let item_set: HashSet<&Reference> = items.iter().collect();
    let relations: Vec<Link> = links
        .iter()
        .filter(|link| {
            !item_set.contains(&link.id)
                && item_set.contains(&link.source)
                && item_set.contains(&link.target)
        })
        .cloned()
        .collect();
    let mut children: HashMap<Reference, Vec<Link>> = HashMap::new();
    let mut parents: HashMap<Reference, Vec<Link>> = HashMap::new();
    for relation in &relations {
        children
            .entry(relation.target.clone())
            .or_default()
            .push(relation.clone());
        parents
            .entry(relation.source.clone())
            .or_default()
            .push(relation.clone());
    }
    MenuGraph {
        items,
        relations,
        children,
        parents,
    }
}

/// A menu item as read back from the database.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuEntry {
    /// The stored item data (without nested items)
    pub data: Value,
    /// Item name
    pub item_id: Reference,
    /// The link that places the item: the relation `(item parent)`, or the
    /// item itself for a root item
    pub link_id: Reference,
    /// The parent this entry is placed under (None at the top level)
    pub parent_id: Option<Reference>,
    /// The item was listed before (it has several parents or is part of a
    /// cycle), so its children are not repeated here
    pub is_ref: bool,
    /// Child entries
    pub items: Vec<MenuEntry>,
}

impl MenuEntry {
    /// The entry as JSON like the JavaScript package returns it: the item
    /// data with `_itemId`, `_linkId`, `_ref` (for references) and `items`
    /// (when there are children).
    pub fn to_json(&self) -> Value {
        let mut object = match &self.data {
            Value::Object(fields) => fields.clone(),
            other => Map::from_iter([("data".to_string(), other.clone())]),
        };
        object.insert("_linkId".to_string(), self.link_id.to_json());
        object.insert("_itemId".to_string(), self.item_id.to_json());
        if self.is_ref {
            object.insert("_ref".to_string(), Value::Bool(true));
        }
        if !self.items.is_empty() {
            object.insert(
                "items".to_string(),
                Value::Array(self.items.iter().map(Self::to_json).collect()),
            );
        }
        Value::Object(object)
    }

    /// The entry as JSON like `getAllMenuItems` of the JavaScript package
    /// returns it: [`MenuEntry::to_json`] with `_parentId`, which is `null`
    /// for a root item.
    pub fn to_flat_json(&self) -> Value {
        let mut value = self.to_json();
        if let Value::Object(object) = &mut value {
            let parent = self
                .parent_id
                .as_ref()
                .map_or(Value::Null, Reference::to_json);
            object.insert("_parentId".to_string(), parent);
        }
        value
    }
}

/// Counts reported by [`MenuStorageService::get_statistics`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuStatistics {
    /// All links in the database (type markers included)
    pub total_links: usize,
    /// Item data files
    pub total_files: usize,
    /// Items without a parent
    pub root_items: usize,
}

/// An entry waiting to be listed by [`MenuStorageService::get_menu_structure`].
struct Pending {
    item_id: Reference,
    link_id: Reference,
    parent_id: Option<Reference>,
    /// Index of the parent node, None for the top level
    into: Option<usize>,
}

/// `MenuStorageService` - Store menu configurations using link-cli.
///
/// clink stores the items and the relations between them; the item data is
/// kept in JSON files.
#[derive(Debug)]
pub struct MenuStorageService {
    db: LinkDBService,
    data_dir: PathBuf,
}

impl MenuStorageService {
    /// A service for the database file `db_path` (default `data/linkdb.links`)
    /// that keeps the item data in `data/menu-items`.
    pub fn new(db_path: Option<PathBuf>) -> Result<Self, MenuStorageError> {
        Self::from_db(LinkDBService::new(db_path))
    }

    /// A service on an existing link database. Fails when its types file
    /// does not define the `menu-item` marker.
    pub fn from_db(db: LinkDBService) -> Result<Self, MenuStorageError> {
        db.require_types(&[MENU_ITEM_TYPE])?;
        Ok(Self {
            db,
            data_dir: PathBuf::from(DEFAULT_MENU_DATA_DIR),
        })
    }

    /// Keep the item data in another directory.
    #[must_use]
    pub fn with_data_dir(mut self, data_dir: impl Into<PathBuf>) -> Self {
        self.data_dir = data_dir.into();
        self
    }

    /// The link database.
    pub const fn db(&self) -> &LinkDBService {
        &self.db
    }

    /// The directory of the item data files.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// A stable name from item content, e.g. `menu-item-3f2a9c1b7d4e`.
    pub fn generate_item_id(item: &Value) -> String {
        content_name(MENU_ITEM_TYPE, item)
    }

    /// Save item data to its file.
    pub async fn save_item_data(
        &self,
        item_id: impl Into<Reference>,
        item: &Value,
    ) -> Result<(), MenuStorageError> {
        Ok(data_files::save_json(&self.data_dir, &item_id.into(), item).await?)
    }

    /// Load item data from its file; None if there is none.
    pub async fn load_item_data(
        &self,
        item_id: impl Into<Reference>,
    ) -> Result<Option<Value>, MenuStorageError> {
        data_files::load_json(&self.data_dir, &item_id.into()).await
    }

    /// Read the menu graph from the database.
    pub async fn read_menu_graph(&self) -> Result<MenuGraph, MenuStorageError> {
        Ok(read_menu_graph(&self.db.read_all_links().await?))
    }

    /// Write item instances and parent relations with one clink query.
    async fn store_links(
        &self,
        item_ids: &[String],
        relations: &[(Reference, Reference)],
    ) -> Result<(), MenuStorageError> {
        self.db.ensure_types(false).await?;
        let links = self.db.read_all_links().await?;
        let mut known: HashSet<Reference> = read_menu_graph(&links).items.into_iter().collect();
        known.extend(item_ids.iter().map(Reference::from));
        if let Some((_, parent)) = relations.iter().find(|(_, parent)| !known.contains(parent)) {
            return Err(MenuStorageError::MissingParent(parent.clone()));
        }
        let mut batch = Vec::new();
        let mut seen_items = HashSet::new();
        for item_id in item_ids {
            if seen_items.insert(item_id) {
                batch.push(NewLink::named(item_id, MENU_ITEM_TYPE, item_id));
            }
        }
        let mut seen_relations = HashSet::new();
        for (child, parent) in relations {
            if seen_relations.insert((child, parent)) {
                batch.push(NewLink::anonymous(child.clone(), parent.clone()));
            }
        }
        // create_links refuses names that other links already use
        self.db.create_links(&batch, Some(&links)).await?;
        Ok(())
    }

    /// Store a menu item and, below `parent_id`, the relation
    /// `(item parent)`. None (or the null address 0) stores a root item. The data file is written
    /// only once the links are accepted.
    ///
    /// Returns the item name.
    pub async fn store_menu_item(
        &self,
        item: &Value,
        parent_id: Option<Reference>,
    ) -> Result<String, MenuStorageError> {
        let item_id = Self::generate_item_id(item);
        let parent_id = parent_id.filter(|parent| !parent.is_null());
        let relations: Vec<(Reference, Reference)> = parent_id
            .iter()
            .map(|parent| (Reference::from(&item_id), parent.clone()))
            .collect();
        self.store_links(std::slice::from_ref(&item_id), &relations)
            .await?;
        self.save_item_data(&item_id, item).await?;
        info!(item_id, ?parent_id, "Menu item stored in link database");
        Ok(item_id)
    }

    /// Store a menu structure: items with nested children in `items`. Each
    /// item is stored without its `items` and placed under its parent (the
    /// top-level items under `parent_id`, or as root items for None). The
    /// input is walked with a worklist, and all links are written with one
    /// query before any data file.
    ///
    /// Returns the names of the top-level items.
    pub async fn store_menu_structure(
        &self,
        menu_items: &[Value],
        parent_id: Option<Reference>,
    ) -> Result<Vec<String>, MenuStorageError> {
        let mut item_ids = Vec::new();
        let mut item_data = Vec::new();
        let mut relations = Vec::new();
        let mut top_level = Vec::new();
        let parent_id = parent_id.filter(|parent| !parent.is_null());
        let mut stack: Vec<(&Value, Option<Reference>, bool)> = menu_items
            .iter()
            .rev()
            .map(|item| (item, parent_id.clone(), true))
            .collect();
        while let Some((item, parent, top)) = stack.pop() {
            let mut data = item.clone();
            if let Some(fields) = data.as_object_mut() {
                fields.shift_remove("items");
            }
            let item_id = Self::generate_item_id(&data);
            if top {
                top_level.push(item_id.clone());
            }
            if let Some(parent) = parent {
                relations.push((Reference::from(&item_id), parent));
            }
            if let Some(children) = item.get("items").and_then(Value::as_array) {
                let own = Reference::from(&item_id);
                stack.extend(
                    children
                        .iter()
                        .rev()
                        .map(|child| (child, Some(own.clone()), false)),
                );
            }
            item_ids.push(item_id);
            item_data.push(data);
        }

        self.store_links(&item_ids, &relations).await?;
        let mut written = HashSet::new();
        for (item_id, data) in item_ids.iter().zip(&item_data) {
            if written.insert(item_id) {
                self.save_item_data(item_id, data).await?;
            }
        }
        Ok(top_level)
    }

    /// Read the menu structure below `parent_id` (None for the whole menu).
    ///
    /// Items are expanded depth-first in link order. An item reached again
    /// (it has several parents or is part of a cycle) is listed with
    /// `is_ref` and without children. For the whole menu, items that are
    /// only reachable through a cycle are listed at the top level as well.
    /// Items without a data file are skipped.
    pub async fn get_menu_structure(
        &self,
        parent_id: Option<Reference>,
    ) -> Result<Vec<MenuEntry>, MenuStorageError> {
        let parent_id = parent_id.filter(|parent| !parent.is_null());
        let graph = self.read_menu_graph().await?;
        let mut visited: HashSet<Reference> = HashSet::new();
        let mut stack: Vec<Pending> = Vec::new();
        // Items that are listed at the top level once the stack is empty
        let mut seeds: Vec<Reference> = Vec::new();
        let below = |links: &[Link], parent: &Reference, into: Option<usize>| {
            links
                .iter()
                .rev()
                .map(|link| Pending {
                    item_id: link.source.clone(),
                    link_id: link.id.clone(),
                    parent_id: Some(parent.clone()),
                    into,
                })
                .collect::<Vec<_>>()
        };
        if let Some(parent) = &parent_id {
            visited.insert(parent.clone());
            stack.extend(below(graph.children_of(parent), parent, None));
        } else {
            stack.extend(graph.roots().into_iter().rev().map(|item_id| Pending {
                link_id: item_id.clone(),
                item_id,
                parent_id: None,
                into: None,
            }));
            seeds.extend(graph.items.iter().rev().cloned());
        }

        // Nodes in listing order: a child always comes after its parent
        let mut nodes: Vec<(MenuEntry, Vec<usize>)> = Vec::new();
        let mut top: Vec<usize> = Vec::new();
        loop {
            let Some(pending) = stack.pop() else {
                match seeds.pop() {
                    Some(item_id) if !visited.contains(&item_id) => stack.push(Pending {
                        link_id: item_id.clone(),
                        item_id,
                        parent_id: None,
                        into: None,
                    }),
                    Some(_) => {}
                    None => break,
                }
                continue;
            };
            let Some(mut data) = self.load_item_data(&pending.item_id).await? else {
                continue;
            };
            let index = nodes.len();
            match pending.into {
                Some(parent) => nodes[parent].1.push(index),
                None => top.push(index),
            }
            let is_ref = !visited.insert(pending.item_id.clone());
            let children = graph.children_of(&pending.item_id);
            if !is_ref && !children.is_empty() {
                // The children in the database replace any stored `items`,
                // as in the JavaScript package
                if let Value::Object(fields) = &mut data {
                    fields.remove("items");
                }
                stack.extend(below(children, &pending.item_id, Some(index)));
            }
            nodes.push((
                MenuEntry {
                    data,
                    item_id: pending.item_id,
                    link_id: pending.link_id,
                    parent_id: pending.parent_id,
                    is_ref,
                    items: Vec::new(),
                },
                Vec::new(),
            ));
        }

        // Assemble the tree from the leaves up, without recursion
        let mut built: Vec<Option<MenuEntry>> = Vec::with_capacity(nodes.len());
        built.resize_with(nodes.len(), || None);
        for (index, (mut entry, children)) in nodes.into_iter().enumerate().rev() {
            entry.items = children
                .into_iter()
                .filter_map(|child| built[child].take())
                .collect();
            built[index] = Some(entry);
        }
        Ok(top
            .into_iter()
            .filter_map(|index| built[index].take())
            .collect())
    }

    /// All menu items as a flat list: one entry per placement, so an item
    /// with two parents is listed twice. Root items have no `parent_id`;
    /// [`MenuEntry::to_flat_json`] writes an entry as the JavaScript package
    /// lists it.
    pub async fn get_all_menu_items(&self) -> Result<Vec<MenuEntry>, MenuStorageError> {
        let graph = self.read_menu_graph().await?;
        let mut entries = Vec::new();
        for item_id in &graph.items {
            let Some(data) = self.load_item_data(item_id).await? else {
                continue;
            };
            let placements = graph.parents_of(item_id);
            let entry = |link_id: &Reference, parent_id: Option<&Reference>| MenuEntry {
                data: data.clone(),
                item_id: item_id.clone(),
                link_id: link_id.clone(),
                parent_id: parent_id.cloned(),
                is_ref: false,
                items: Vec::new(),
            };
            if placements.is_empty() {
                entries.push(entry(item_id, None));
            }
            entries.extend(
                placements
                    .iter()
                    .map(|link| entry(&link.id, Some(&link.target))),
            );
        }
        Ok(entries)
    }

    /// The data of a menu item; None when `item_id` is not a menu item or
    /// has no data file.
    pub async fn get_menu_item(
        &self,
        item_id: impl Into<Reference>,
    ) -> Result<Option<Value>, MenuStorageError> {
        let item_id = item_id.into();
        if !self.read_menu_graph().await?.is_item(&item_id) {
            return Ok(None);
        }
        self.load_item_data(item_id).await
    }

    /// Delete a menu item and everything below it. Cycles are followed once.
    ///
    /// Only menu items are deleted: for any other name, such as the type
    /// markers `menu-item` or `type` (clink would delete every link that
    /// refers to them), nothing is deleted and false is returned.
    pub async fn delete_menu_item(
        &self,
        item_id: impl Into<Reference>,
    ) -> Result<bool, MenuStorageError> {
        let item_id = item_id.into();
        let graph = self.read_menu_graph().await?;
        if !graph.is_item(&item_id) {
            return Ok(false);
        }

        // The item and its descendants, with a worklist and a visited set
        let mut to_delete = Vec::new();
        let mut visited = HashSet::from([item_id.clone()]);
        let mut worklist = vec![item_id];
        while let Some(current) = worklist.pop() {
            for link in graph.children_of(&current) {
                if visited.insert(link.source.clone()) {
                    worklist.push(link.source.clone());
                }
            }
            to_delete.push(current);
        }

        // clink deletes the relations that refer to a deleted item; sweep
        // any that are left
        for current in &to_delete {
            self.db.delete_link(current).await?;
        }
        let leftovers: Vec<Link> = self
            .db
            .read_all_links()
            .await?
            .into_iter()
            .filter(|link| visited.contains(&link.source) || visited.contains(&link.target))
            .collect();
        for link in leftovers {
            self.db.delete_link(link.id).await?;
        }

        for current in &to_delete {
            if let Err(error) = data_files::remove_json(&self.data_dir, current).await {
                warn!(item_id = %current, %error, "Failed to delete item data file");
            }
        }
        Ok(true)
    }

    /// Clear the database (type markers included) and the item data files.
    pub async fn clear_all_menus(&self) -> Result<bool, MenuStorageError> {
        self.db.clear_database().await?;
        if let Err(error) = data_files::clear_json_files(&self.data_dir).await {
            warn!(%error, "Failed to clear menu data files");
        }
        Ok(true)
    }

    /// Statistics about the stored menu data.
    pub async fn get_statistics(&self) -> Result<MenuStatistics, MenuStorageError> {
        let links = self.db.read_all_links().await?;
        Ok(MenuStatistics {
            total_links: links.len(),
            total_files: data_files::count_json_files(&self.data_dir).await?,
            root_items: read_menu_graph(&links).roots().len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::TYPE_TYPE;
    use serde_json::json;

    #[test]
    fn reads_items_relations_and_roots() {
        let links = [
            Link::new(TYPE_TYPE, TYPE_TYPE, TYPE_TYPE),
            Link::new(MENU_ITEM_TYPE, TYPE_TYPE, MENU_ITEM_TYPE),
            Link::new("a", MENU_ITEM_TYPE, "a"),
            Link::new("b", MENU_ITEM_TYPE, "b"),
            Link::new("loop", MENU_ITEM_TYPE, "loop"),
            Link::new(10, "b", "a"),
            Link::new(11, "loop", "loop"),
            // Not relations: an endpoint is not an item
            Link::new(12, "b", "x"),
            Link::new(13, MENU_ITEM_TYPE, "a"),
        ];
        let graph = read_menu_graph(&links);
        assert_eq!(graph.items, ["a", "b", "loop"].map(Reference::from));
        assert_eq!(graph.relations, [links[5].clone(), links[6].clone()]);
        assert_eq!(graph.roots(), [Reference::from("a")]);
        assert_eq!(graph.children_of(&"a".into()), [links[5].clone()]);
        assert_eq!(graph.parents_of(&"loop".into()), [links[6].clone()]);
        assert!(graph.is_item(&"loop".into()));
        assert!(!graph.is_item(&MENU_ITEM_TYPE.into()));
        assert_eq!(read_menu_graph(&[]), MenuGraph::default());
    }

    #[test]
    fn entries_convert_to_json_like_the_javascript_package() {
        let child = MenuEntry {
            data: json!({ "label": "Child" }),
            item_id: "c".into(),
            link_id: 7.into(),
            parent_id: Some("p".into()),
            is_ref: true,
            items: Vec::new(),
        };
        let parent = MenuEntry {
            data: json!({ "label": "Parent" }),
            item_id: "p".into(),
            link_id: "p".into(),
            parent_id: None,
            is_ref: false,
            items: vec![child],
        };
        assert_eq!(
            parent.to_json(),
            json!({
                "label": "Parent", "_linkId": "p", "_itemId": "p",
                "items": [{ "label": "Child", "_linkId": 7, "_itemId": "c", "_ref": true }]
            })
        );
        // The flat list form adds the parent, null for a root item
        let root = MenuEntry {
            items: Vec::new(),
            ..parent
        };
        assert_eq!(
            root.to_flat_json(),
            json!({ "label": "Parent", "_linkId": "p", "_itemId": "p", "_parentId": null })
        );
        let placed = MenuEntry {
            data: json!({ "label": "Child" }),
            item_id: "c".into(),
            link_id: 7.into(),
            parent_id: Some("p".into()),
            is_ref: false,
            items: Vec::new(),
        };
        assert_eq!(
            placed.to_flat_json(),
            json!({ "label": "Child", "_linkId": 7, "_itemId": "c", "_parentId": "p" })
        );
    }

    #[test]
    fn refuses_a_types_file_without_the_menu_item_marker() {
        let dir = tempfile::tempdir().unwrap();
        let types = dir.path().join("types.lino");
        std::fs::write(&types, "type: type type\n").unwrap();
        let db = LinkDBService::in_memory().with_types_file(&types).unwrap();
        let error = MenuStorageService::from_db(db).unwrap_err();
        assert!(error.to_string().contains(MENU_ITEM_TYPE), "{error}");
    }
}
