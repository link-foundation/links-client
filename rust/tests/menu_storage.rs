//! `MenuStorageService` on the clink emulator and on clink 5.x (issue #28):
//! menus are graphs of named items.
//!
//! Items are instances `(name: menu-item name)` and `(child parent)` places an
//! item under another one. An item may have several parents, be its own
//! parent or be part of a cycle, and every traversal must still terminate.

mod support;

use links_client::types::{MENU_ITEM_TYPE, TYPE_TYPE, USER_TYPE};
use links_client::{read_menu_graph, Link, LinkFilter, MenuEntry, MenuStorageService, Reference};
use serde_json::{json, Value};
use support::{on_each_backend, on_emulator, sorted, Fixture};

fn sample_menu() -> Value {
    json!([
        {
            "label": "Главное",
            "icon": "pi pi-home",
            "items": [
                { "label": "Задачи", "icon": "pi pi-fw pi-home", "to": "/dash" },
                { "label": "Агенты", "icon": "pi pi-fw pi-th-large", "to": "/spaces" }
            ]
        },
        {
            "label": "Управление",
            "icon": "pi pi-briefcase",
            "items": [
                { "label": "Редактор", "icon": "pi pi-pencil", "to": "/editor" },
                { "label": "Таблицы", "icon": "pi pi-fw pi-table", "to": "/A2025/tables" }
            ]
        }
    ])
}

fn sample_items() -> Vec<Value> {
    sample_menu().as_array().unwrap().clone()
}

fn menu(fixture: &Fixture) -> MenuStorageService {
    MenuStorageService::from_db(fixture.db("menu.links"))
        .unwrap()
        .with_data_dir(fixture.path("menu-items"))
}

/// Labels of a menu structure, children nested; references are marked with `&`.
fn outline(entries: &[MenuEntry]) -> Value {
    Value::Array(
        entries
            .iter()
            .map(|entry| {
                let label = entry.data["label"].as_str().unwrap_or_default();
                let label = if entry.is_ref {
                    format!("&{label}")
                } else {
                    label.to_string()
                };
                if entry.items.is_empty() {
                    Value::String(label)
                } else {
                    json!([label, outline(&entry.items)])
                }
            })
            .collect(),
    )
}

fn is_content_name(name: &str) -> bool {
    name.strip_prefix("menu-item-").is_some_and(|hex| {
        hex.len() == 12
            && hex
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    })
}

#[test]
fn stores_a_menu_structure_under_content_names_and_reads_it_back() {
    on_each_backend(|fixture| async move {
        let menu = menu(&fixture);
        let db = menu.db();
        let roots = menu
            .store_menu_structure(&sample_items(), Some(0.into()))
            .await
            .unwrap();
        assert_eq!(roots.len(), 2);
        assert!(roots.iter().all(|root| is_content_name(root)), "{roots:?}");
        assert_eq!(
            roots[0],
            MenuStorageService::generate_item_id(
                &json!({ "label": "Главное", "icon": "pi pi-home" })
            )
        );

        let structure = menu.get_menu_structure(None).await.unwrap();
        assert_eq!(
            outline(&structure),
            json!([
                ["Главное", ["Задачи", "Агенты"]],
                ["Управление", ["Редактор", "Таблицы"]]
            ])
        );
        // The null address 0 as the parent means the top level
        assert_eq!(
            menu.get_menu_structure(Some(0.into())).await.unwrap(),
            structure
        );
        assert_eq!(structure[0].item_id, roots[0].as_str());
        assert_eq!(structure[0].link_id, roots[0].as_str());
        assert_eq!(structure[0].parent_id, None);
        // A child's link is the anonymous relation (child parent)
        let child = &structure[0].items[0];
        assert!(child.link_id.as_address().is_some(), "{}", child.link_id);
        assert_eq!(
            db.read_link(child.link_id.clone()).await.unwrap(),
            Some(Link::new(
                child.link_id.clone(),
                child.item_id.clone(),
                roots[0].as_str()
            ))
        );
        assert_eq!(
            db.read_link(roots[0].as_str()).await.unwrap(),
            Some(Link::new(
                roots[0].as_str(),
                MENU_ITEM_TYPE,
                roots[0].as_str()
            ))
        );
        let json = structure[0].to_json();
        assert_eq!(json["_itemId"], json!(roots[0]));
        assert_eq!(json["items"][0]["label"], json!("Задачи"));

        assert_eq!(
            outline(
                &menu
                    .get_menu_structure(Some(roots[1].as_str().into()))
                    .await
                    .unwrap()
            ),
            json!(["Редактор", "Таблицы"])
        );
        assert_eq!(
            menu.get_menu_item(roots[1].as_str()).await.unwrap(),
            Some(json!({ "label": "Управление", "icon": "pi pi-briefcase" }))
        );

        let flat = menu.get_all_menu_items().await.unwrap();
        assert_eq!(flat.len(), 6);
        let mut top: Vec<String> = flat
            .iter()
            .filter(|entry| entry.parent_id.is_none())
            .map(|entry| entry.item_id.to_string())
            .collect();
        top.sort();
        let mut expected = roots.clone();
        expected.sort();
        assert_eq!(top, expected);

        let links = db.read_all_links().await.unwrap();
        let stats = menu.get_statistics().await.unwrap();
        assert_eq!(
            (stats.total_links, stats.total_files, stats.root_items),
            (links.len(), 6, 2)
        );
        assert_eq!(std::fs::read_dir(menu.data_dir()).unwrap().count(), 6);
        // Storing the same menu again changes nothing
        assert_eq!(
            menu.store_menu_structure(&sample_items(), None)
                .await
                .unwrap(),
            roots
        );
        assert_eq!(db.read_all_links().await.unwrap().len(), links.len());
    });
}

#[test]
fn adds_and_deletes_items_and_refuses_parents_that_do_not_exist() {
    on_each_backend(|fixture| async move {
        let menu = menu(&fixture);
        let db = menu.db();
        let first = sample_items().swap_remove(0);
        let root = menu
            .store_menu_structure(&[first], None)
            .await
            .unwrap()
            .remove(0);
        let extra = menu
            .store_menu_item(
                &json!({ "label": "Новый пункт", "icon": "pi pi-star", "to": "/new-item" }),
                Some(root.as_str().into()),
            )
            .await
            .unwrap();
        let top = menu
            .store_menu_item(&json!({ "label": "Top", "to": "/top" }), None)
            .await
            .unwrap();
        assert_eq!(
            outline(&menu.get_menu_structure(None).await.unwrap()),
            json!([["Главное", ["Задачи", "Агенты", "Новый пункт"]], "Top"])
        );

        let error = menu
            .store_menu_item(&json!({ "label": "Lost" }), Some("missing".into()))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "Parent menu item missing does not exist");
        let nested = json!([{ "label": "Lost", "items": [{ "label": "Leaf" }] }]);
        let error = menu
            .store_menu_structure(nested.as_array().unwrap(), Some("missing".into()))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("does not exist"), "{error}");
        // Refused items leave no data files behind
        for label in ["Lost", "Leaf"] {
            let name = MenuStorageService::generate_item_id(&json!({ "label": label }));
            assert_eq!(menu.load_item_data(name.as_str()).await.unwrap(), None);
            assert_eq!(db.read_link(name).await.unwrap(), None);
        }

        assert!(menu.delete_menu_item(extra.as_str()).await.unwrap());
        assert!(menu.delete_menu_item(top.as_str()).await.unwrap());
        assert_eq!(
            outline(&menu.get_menu_structure(None).await.unwrap()),
            json!([["Главное", ["Задачи", "Агенты"]]])
        );
        assert_eq!(db.read_link(extra.as_str()).await.unwrap(), None);
        assert_eq!(menu.load_item_data(extra.as_str()).await.unwrap(), None);

        // Deleting an item deletes everything below it
        assert!(menu.delete_menu_item(root.as_str()).await.unwrap());
        assert_eq!(menu.get_menu_structure(None).await.unwrap(), Vec::new());
        assert_eq!(
            read_menu_graph(&db.read_all_links().await.unwrap()).items,
            Vec::<Reference>::new()
        );
        assert_eq!(menu.get_statistics().await.unwrap().total_files, 0);
    });
}

#[test]
fn terminates_on_an_item_that_is_its_own_parent() {
    on_each_backend(|fixture| async move {
        let menu = menu(&fixture);
        let db = menu.db();
        let item = json!({ "label": "Loop", "to": "/loop" });
        let looped = MenuStorageService::generate_item_id(&item);
        assert_eq!(
            menu.store_menu_item(&item, Some(looped.as_str().into()))
                .await
                .unwrap(),
            looped
        );
        let relations = db
            .find_links(&LinkFilter::pair(looped.as_str(), looped.as_str()))
            .await
            .unwrap();
        assert_eq!(relations.len(), 1);
        assert!(relations[0].id.as_address().is_some());

        // Reachable only through its own cycle, so it is listed at the top
        assert_eq!(
            outline(&menu.get_menu_structure(None).await.unwrap()),
            json!([["Loop", ["&Loop"]]])
        );
        assert_eq!(
            outline(
                &menu
                    .get_menu_structure(Some(looped.as_str().into()))
                    .await
                    .unwrap()
            ),
            json!(["&Loop"])
        );
        let parents: Vec<Option<Reference>> = menu
            .get_all_menu_items()
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.parent_id)
            .collect();
        assert_eq!(parents, [Some(Reference::name(looped.as_str()))]);
        assert_eq!(menu.get_statistics().await.unwrap().root_items, 0);

        assert!(menu.delete_menu_item(looped.as_str()).await.unwrap());
        let graph = read_menu_graph(&db.read_all_links().await.unwrap());
        assert!(graph.items.is_empty() && graph.relations.is_empty());
        assert!(graph.children.is_empty() && graph.parents.is_empty());
    });
}

#[test]
fn terminates_on_a_two_cycle_and_deletes_it_from_either_end() {
    on_each_backend(|fixture| async move {
        let menu = menu(&fixture);
        let a = menu
            .store_menu_item(&json!({ "label": "A" }), None)
            .await
            .unwrap();
        let b = menu
            .store_menu_item(&json!({ "label": "B" }), Some(a.as_str().into()))
            .await
            .unwrap();
        assert_eq!(
            menu.store_menu_item(&json!({ "label": "A" }), Some(b.as_str().into()))
                .await
                .unwrap(),
            a
        );
        let c = menu
            .store_menu_item(&json!({ "label": "C" }), Some(b.as_str().into()))
            .await
            .unwrap();

        assert_eq!(
            outline(&menu.get_menu_structure(None).await.unwrap()),
            json!([["A", [["B", ["&A", "C"]]]]])
        );
        assert_eq!(
            outline(
                &menu
                    .get_menu_structure(Some(b.as_str().into()))
                    .await
                    .unwrap()
            ),
            json!([["A", ["&B"]], "C"])
        );
        assert_eq!(menu.get_all_menu_items().await.unwrap().len(), 3);

        assert!(menu.delete_menu_item(b.as_str()).await.unwrap());
        assert_eq!(
            read_menu_graph(&menu.db().read_all_links().await.unwrap()).items,
            Vec::<Reference>::new()
        );
        for name in [&a, &b, &c] {
            assert_eq!(menu.load_item_data(name.as_str()).await.unwrap(), None);
        }
    });
}

#[test]
fn lists_an_item_with_two_parents_once_expanded_and_once_as_a_reference() {
    on_each_backend(|fixture| async move {
        let menu = menu(&fixture);
        let a = menu
            .store_menu_item(&json!({ "label": "A" }), None)
            .await
            .unwrap();
        let b = menu
            .store_menu_item(&json!({ "label": "B" }), None)
            .await
            .unwrap();
        let shared = menu
            .store_menu_item(&json!({ "label": "Shared" }), Some(a.as_str().into()))
            .await
            .unwrap();
        assert_eq!(
            menu.store_menu_item(&json!({ "label": "Shared" }), Some(b.as_str().into()))
                .await
                .unwrap(),
            shared
        );
        let leaf = menu
            .store_menu_item(&json!({ "label": "Leaf" }), Some(shared.as_str().into()))
            .await
            .unwrap();

        let graph = menu.read_menu_graph().await.unwrap();
        let mut parents: Vec<String> = graph
            .parents_of(&Reference::name(shared.as_str()))
            .iter()
            .map(|link| link.target.to_string())
            .collect();
        parents.sort();
        let mut expected = vec![a.clone(), b.clone()];
        expected.sort();
        assert_eq!(parents, expected);

        assert_eq!(
            outline(&menu.get_menu_structure(None).await.unwrap()),
            json!([["A", [["Shared", ["Leaf"]]]], ["B", ["&Shared"]]])
        );
        assert_eq!(
            outline(
                &menu
                    .get_menu_structure(Some(b.as_str().into()))
                    .await
                    .unwrap()
            ),
            json!([["Shared", ["Leaf"]]])
        );
        let all = menu.get_all_menu_items().await.unwrap();
        assert_eq!(all.len(), 5);
        let mut placements: Vec<String> = all
            .iter()
            .filter(|entry| entry.item_id == shared.as_str())
            .filter_map(|entry| entry.parent_id.as_ref().map(ToString::to_string))
            .collect();
        placements.sort();
        assert_eq!(placements, expected);
        assert_eq!(menu.get_statistics().await.unwrap().root_items, 2);

        // Deleting a parent deletes everything below it, the shared item included
        assert!(menu.delete_menu_item(a.as_str()).await.unwrap());
        assert_eq!(
            outline(&menu.get_menu_structure(None).await.unwrap()),
            json!(["B"])
        );
        for name in [&a, &shared, &leaf] {
            assert_eq!(menu.load_item_data(name.as_str()).await.unwrap(), None);
        }
        assert_eq!(
            menu.load_item_data(b.as_str()).await.unwrap(),
            Some(json!({ "label": "B" }))
        );
    });
}

#[test]
fn deletes_only_menu_items_never_type_markers() {
    on_each_backend(|fixture| async move {
        let menu = menu(&fixture);
        let db = menu.db();
        let first = sample_items().swap_remove(0);
        let root = menu
            .store_menu_structure(&[first], None)
            .await
            .unwrap()
            .remove(0);
        db.create_instance(USER_TYPE, "alice").await.unwrap();
        let before = sorted(db.read_all_links().await.unwrap());
        let files = menu.get_statistics().await.unwrap().total_files;

        // Deleting a marker would cascade to every instance (and `type` to every marker)
        for name in [MENU_ITEM_TYPE, TYPE_TYPE, USER_TYPE, "alice", "missing"] {
            assert!(!menu.delete_menu_item(name).await.unwrap(), "{name}");
            assert!(!db.delete_menu_item(name).await.unwrap(), "{name}");
        }
        // A relation (child parent) is not an item either
        let relation = menu.get_menu_structure(None).await.unwrap()[0].items[0]
            .link_id
            .clone();
        assert!(!menu.delete_menu_item(relation.clone()).await.unwrap());
        assert!(!db.delete_menu_item(relation).await.unwrap());
        assert_eq!(sorted(db.read_all_links().await.unwrap()), before);
        assert_eq!(menu.get_statistics().await.unwrap().total_files, files);

        assert!(db.delete_menu_item(root.as_str()).await.unwrap());
        assert_eq!(db.read_link(root.as_str()).await.unwrap(), None);
    });
}

#[test]
fn keeps_a_group_item_whose_only_data_is_its_children() {
    on_each_backend(|fixture| async move {
        let menu = menu(&fixture);
        // The group is stored with the data {}, which is still an item
        menu.store_menu_structure(&[json!({"items": [{"label": "Child"}]})], None)
            .await
            .unwrap();
        let structure = menu.get_menu_structure(None).await.unwrap();
        assert_eq!(structure.len(), 1);
        assert_eq!(structure[0].data, json!({}));
        assert_eq!(outline(&structure[0].items), json!(["Child"]));
        assert_eq!(menu.get_all_menu_items().await.unwrap().len(), 2);
    });
}

#[test]
fn writes_menu_json_like_the_javascript_package() {
    on_emulator(|fixture| async move {
        let menu = menu(&fixture);
        // An item stored with its own `items` field, and a child placed below it
        let group = menu
            .store_menu_item(&json!({"label": "Group", "items": ["stale"]}), None)
            .await
            .unwrap();
        let child = menu
            .store_menu_item(&json!({"label": "Child"}), Some(group.as_str().into()))
            .await
            .unwrap();
        let tree =
            |entries: Vec<MenuEntry>| entries.iter().map(MenuEntry::to_json).collect::<Vec<_>>();

        // The children in the database replace the stored `items`
        let structure = tree(menu.get_menu_structure(None).await.unwrap());
        assert_eq!(structure.len(), 1);
        assert_eq!(structure[0]["items"].as_array().unwrap().len(), 1);
        assert_eq!(structure[0]["items"][0]["label"], json!("Child"));

        // ... even when no child has data
        std::fs::remove_file(menu.data_dir().join(format!("{child}.json"))).unwrap();
        let structure = tree(menu.get_menu_structure(None).await.unwrap());
        assert_eq!(
            structure,
            [json!({"label": "Group", "_linkId": group, "_itemId": group})]
        );

        // The flat list names the parent, null for a root item
        menu.store_menu_item(&json!({"label": "Child"}), Some(group.as_str().into()))
            .await
            .unwrap();
        let mut flat: Vec<Value> = menu
            .get_all_menu_items()
            .await
            .unwrap()
            .iter()
            .map(MenuEntry::to_flat_json)
            .collect();
        flat.sort_by_key(|entry| entry["label"].to_string());
        assert_eq!(flat[0]["_itemId"], json!(child));
        assert_eq!(flat[0]["_parentId"], json!(group));
        assert_eq!(flat[1]["_itemId"], json!(group));
        assert_eq!(flat[1]["_parentId"], Value::Null);
    });
}

#[test]
fn deletes_a_long_cycle_reached_from_a_root() {
    on_emulator(|fixture| async move {
        let menu = menu(&fixture);
        let root = menu
            .store_menu_item(&json!({ "label": "root" }), None)
            .await
            .unwrap();
        let mut names = vec![menu
            .store_menu_item(&json!({ "label": "n0" }), Some(root.as_str().into()))
            .await
            .unwrap()];
        for index in 1..50 {
            let parent = names.last().unwrap().as_str().into();
            names.push(
                menu.store_menu_item(&json!({ "label": format!("n{index}") }), Some(parent))
                    .await
                    .unwrap(),
            );
        }
        // Close the cycle n49 -> n0
        menu.store_menu_item(
            &json!({ "label": "n0" }),
            Some(names.last().unwrap().as_str().into()),
        )
        .await
        .unwrap();
        assert_eq!(menu.get_all_menu_items().await.unwrap().len(), 52);

        let structure = menu.get_menu_structure(None).await.unwrap();
        let mut node = &structure[0];
        let mut depth = 0;
        while let Some(child) = node.items.first() {
            node = child;
            depth += 1;
        }
        assert!(node.is_ref);
        assert_eq!(node.data["label"], json!("n0"));
        assert_eq!(depth, 51);
        assert!(menu.delete_menu_item(root.as_str()).await.unwrap());
        assert_eq!(menu.get_menu_structure(None).await.unwrap(), Vec::new());
    });
}

#[test]
fn clears_links_type_markers_and_data_files() {
    on_emulator(|fixture| async move {
        let menu = menu(&fixture);
        menu.store_menu_structure(&sample_items(), None)
            .await
            .unwrap();
        assert!(menu.clear_all_menus().await.unwrap());
        assert_eq!(
            menu.db().read_all_links().await.unwrap(),
            Vec::<Link>::new()
        );
        assert_eq!(menu.get_statistics().await.unwrap().total_files, 0);
    });
}

#[test]
fn refuses_a_types_file_without_the_menu_item_marker() {
    on_emulator(|fixture| async move {
        let types = fixture.path("types.lino");
        std::fs::write(&types, "type: type type\n").unwrap();
        let db = fixture.db("menu.links").with_types_file(&types).unwrap();
        let error = MenuStorageService::from_db(db).unwrap_err();
        assert!(error.to_string().contains(MENU_ITEM_TYPE), "{error}");
    });
}
