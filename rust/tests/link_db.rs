//! `LinkDBService` on the clink emulator and on clink 5.x (issue #28).
//!
//! Links are identified by names first; addresses are only for anonymous
//! links. Type markers come from `types.lino`, and deletes terminate on
//! self-loops and cycles.

mod support;

use links_client::services::QueryOptions;
use links_client::types::{
    self, DEFAULT_TYPES_ORIGIN, MENU_ITEM_TYPE, PASSWORD_TYPE, SEQUENCE_TYPE, TOKEN_TYPE,
    TYPE_TYPE, USER_TYPE,
};
use links_client::{ILinks, Link, LinkConstants, LinkFilter, NewLink, Reference};
use serde_json::json;
use support::{on_each_backend, sorted, sorted_ids};

#[test]
fn names_with_digits_spaces_quotes_and_other_scripts_round_trip() {
    on_each_backend(|fixture| async move {
        let db = fixture.db("names.links");
        let names = [
            "42",
            "007",
            "a b",
            "it's",
            "Главное",
            "пункт 2",
            "item_7",
            "*",
            "a*",
        ];
        for name in names {
            assert_eq!(
                db.create_named_link(name, "thing", name).await.unwrap(),
                Link::new(name, "thing", name),
                "{name}"
            );
        }
        for name in names {
            let link = db.read_link(name).await.unwrap();
            assert_eq!(link, Some(Link::new(name, "thing", name)), "{name}");
            // Names stay names, digits included
            assert_eq!(link.unwrap().id.as_name(), Some(name));
        }
        let expected = names
            .iter()
            .chain(std::iter::once(&"thing"))
            .map(|name| Link::new(*name, "thing", *name));
        let found = db
            .find_links(&LinkFilter {
                source: Some("thing".into()),
                ..LinkFilter::default()
            })
            .await
            .unwrap();
        assert_eq!(sorted(found), sorted(expected));
    });
}

#[test]
fn a_name_made_of_digits_and_the_address_with_those_digits_stay_apart() {
    on_each_backend(|fixture| async move {
        let db = fixture.db("digits.links");
        let anonymous = db.create_link("p", "q").await.unwrap();
        let address = anonymous
            .id
            .as_address()
            .expect("an anonymous link has an address");
        let digits = address.to_string();

        let named = db
            .create_named_link(digits.as_str(), "r", "s")
            .await
            .unwrap();
        assert_eq!(named, Link::new(digits.as_str(), "r", "s"));
        assert_ne!(named.id, anonymous.id);
        assert_eq!(
            db.read_link(address).await.unwrap(),
            Some(anonymous.clone())
        );
        assert_eq!(db.read_link(digits.as_str()).await.unwrap(), Some(named));

        // A link from the name to the address keeps both as they are
        let both = db.create_link(digits.as_str(), address).await.unwrap();
        assert_eq!(both.source, Reference::name(digits.as_str()));
        assert_eq!(both.target, Reference::Address(address));
        assert_eq!(
            db.read_link(both.id.clone()).await.unwrap(),
            Some(both.clone())
        );

        let links = ILinks::from_db(db);
        let any = LinkConstants::any();
        let by_name = [any.clone(), Reference::name(digits.as_str()), any.clone()];
        let by_address = [any.clone(), Reference::Address(address), any.clone()];
        assert_eq!(links.count(Some(&by_name)).await.unwrap(), 1);
        assert_eq!(links.count(Some(&by_address)).await.unwrap(), 0);
        let to_address = [any.clone(), any.clone(), Reference::Address(address)];
        let to_name = [any.clone(), any, Reference::name(digits.as_str())];
        assert_eq!(links.count(Some(&to_address)).await.unwrap(), 1);
        assert_eq!(links.count(Some(&to_name)).await.unwrap(), 0);

        // Deleting the anonymous link deletes the link that refers to it,
        // and leaves the link named with its digits alone
        assert!(links.db().delete_link(address).await.unwrap());
        assert_eq!(links.db().read_link(both.id).await.unwrap(), None);
        assert_eq!(
            links.db().read_link(digits.as_str()).await.unwrap(),
            Some(Link::new(digits.as_str(), "r", "s"))
        );
    });
}

#[test]
fn ilinks_null_is_address_zero_and_any_is_a_variable() {
    assert_eq!(LinkConstants::NULL, 0);
    assert_eq!(LinkConstants::ANY, "$any");
    assert_eq!(LinkConstants::null(), Reference::Address(0));
    assert_eq!(LinkConstants::any(), Reference::name("$any"));
    assert!(LinkConstants::null().is_null());
    assert!(LinkConstants::any().is_variable());

    on_each_backend(|fixture| async move {
        let links = ILinks::from_db(fixture.db("ilinks.links"));
        let null = LinkConstants::null();
        let any = LinkConstants::any();

        // Null as the id lets clink assign an address, as Any does
        let first = links
            .create(&[null.clone(), "a".into(), "b".into()], None::<fn(_)>)
            .await
            .unwrap();
        let second = links
            .create(&[any.clone(), "b".into(), "a".into()], None::<fn(_)>)
            .await
            .unwrap();
        for id in [&first, &second] {
            assert!(id.as_address().is_some_and(|address| address != 0), "{id}");
        }
        assert_ne!(first, second);
        // A name as the id is kept; the link may refer to itself
        let named = links
            .create(&["home".into(), "a".into(), "home".into()], None::<fn(_)>)
            .await
            .unwrap();
        assert_eq!(named, "home");
        // The pair (a b) belongs to the first link, and clink would rename it
        assert!(links
            .create(&["other".into(), "a".into(), "b".into()], None::<fn(_)>)
            .await
            .is_err());
        let total = links.count(None).await.unwrap();
        assert_eq!(links.db().read_all_links().await.unwrap().len(), total);

        // Any matches everything, Null matches nothing
        assert_eq!(
            links.count(Some(std::slice::from_ref(&any))).await.unwrap(),
            total
        );
        let any_triple = [any.clone(), any.clone(), any.clone()];
        assert_eq!(links.count(Some(&any_triple)).await.unwrap(), total);
        assert_eq!(
            links
                .count(Some(std::slice::from_ref(&null)))
                .await
                .unwrap(),
            0
        );
        let null_source = [any.clone(), null.clone(), any.clone()];
        assert_eq!(links.count(Some(&null_source)).await.unwrap(), 0);
        let from_a = [any.clone(), "a".into(), any.clone()];
        let mut visited = Vec::new();
        let result = links
            .each(
                Some(&from_a),
                Some(|link: &Link| {
                    visited.push(link.clone());
                    LinkConstants::Continue
                }),
            )
            .await
            .unwrap();
        assert_eq!(result, LinkConstants::Continue);
        assert!(visited.iter().all(|link| link.source == "a"));
        assert_eq!(visited.len(), links.count(Some(&from_a)).await.unwrap());

        // Address 0 cannot be stored, an address cannot be a name, and Null
        // matches nothing to update or delete
        let before = links.db().read_all_links().await.unwrap();
        assert!(links
            .create(&["a".into(), null.clone()], None::<fn(_)>)
            .await
            .is_err());
        assert!(links
            .create(
                &[Reference::Address(9999), "a".into(), "b".into()],
                None::<fn(_)>
            )
            .await
            .is_err());
        assert!(links
            .update(
                std::slice::from_ref(&null),
                &["x".into(), "y".into()],
                None::<fn(_)>
            )
            .await
            .is_err());
        assert!(links
            .delete(std::slice::from_ref(&null), None::<fn(_)>)
            .await
            .is_err());
        assert_eq!(
            sorted(links.db().read_all_links().await.unwrap()),
            sorted(before)
        );
    });
}

#[test]
fn type_markers_come_from_types_lino_and_are_written_once() {
    on_each_backend(|fixture| async move {
        let db = fixture.db("types.links");
        assert_eq!(db.types_origin(), DEFAULT_TYPES_ORIGIN);
        assert_eq!(db.types(), types::default_types().as_slice());
        for name in [
            TYPE_TYPE,
            MENU_ITEM_TYPE,
            USER_TYPE,
            TOKEN_TYPE,
            PASSWORD_TYPE,
            SEQUENCE_TYPE,
        ] {
            assert!(
                db.types().contains(&Link::new(name, TYPE_TYPE, name)),
                "{name}"
            );
        }

        let markers: Vec<Link> = db
            .ensure_types(false)
            .await
            .unwrap()
            .into_iter()
            .flatten()
            .collect();
        assert_eq!(markers, db.types());
        assert_eq!(
            sorted(db.read_all_links().await.unwrap()),
            sorted(db.types().to_vec())
        );
        db.ensure_types(true).await.unwrap();
        assert_eq!(db.read_all_links().await.unwrap().len(), db.types().len());

        let home = db.create_instance(MENU_ITEM_TYPE, "home").await.unwrap();
        assert_eq!(home, Link::new("home", MENU_ITEM_TYPE, "home"));
        db.create_instance(USER_TYPE, "alice").await.unwrap();
        assert_eq!(db.get_instances(MENU_ITEM_TYPE).await.unwrap(), vec![home]);
        let error = db.create_instance("widget", "w").await.unwrap_err();
        assert!(
            error.to_string().contains("missing type marker(s) widget"),
            "{error}"
        );

        // Deleting a marker deletes its instances; the marker comes back on demand
        assert!(db.delete_link(MENU_ITEM_TYPE).await.unwrap());
        assert_eq!(
            db.get_instances(MENU_ITEM_TYPE).await.unwrap(),
            Vec::<Link>::new()
        );
        assert_eq!(
            db.create_instance(MENU_ITEM_TYPE, "about").await.unwrap(),
            Link::new("about", MENU_ITEM_TYPE, "about")
        );
    });
}

#[test]
fn type_markers_are_checked_again_after_an_update_or_a_delete_changes_one() {
    on_each_backend(|fixture| async move {
        let db = fixture.db("changed-types.links");
        db.ensure_types(false).await.unwrap();

        // An update that turns the `user` marker into something else
        db.update_link(USER_TYPE, MENU_ITEM_TYPE, USER_TYPE)
            .await
            .unwrap();
        let error = db.ensure_types(false).await.unwrap_err();
        assert!(error.to_string().contains("conflict"), "{error}");
        let error = db.create_instance(USER_TYPE, "alice").await.unwrap_err();
        assert!(error.to_string().contains("conflict"), "{error}");
        db.update_link(USER_TYPE, TYPE_TYPE, USER_TYPE)
            .await
            .unwrap();
        db.create_instance(USER_TYPE, "alice").await.unwrap();

        // A delete that removes the marker along with a link it refers to
        db.create_instance(MENU_ITEM_TYPE, "home").await.unwrap();
        db.execute_query(
            "(((user: $s $t)) ((user: home user)))",
            QueryOptions::default(),
        )
        .await
        .unwrap();
        assert!(db.delete_link("home").await.unwrap());
        assert_eq!(db.read_link(USER_TYPE).await.unwrap(), None);
        db.ensure_types(false).await.unwrap();
        assert_eq!(
            db.read_link(USER_TYPE).await.unwrap(),
            Some(Link::new(USER_TYPE, TYPE_TYPE, USER_TYPE))
        );
    });
}

#[test]
fn type_markers_load_from_another_types_file() {
    on_each_backend(|fixture| async move {
        let path = fixture.path("custom-types.lino");
        std::fs::write(
            &path,
            "# Renamed markers\ntype: type type\n'42': type '42'\n'my type': type 'my type'\nпункт: type пункт\n",
        )
        .unwrap();
        let db = fixture.db("custom.links").with_types_file(&path).unwrap();
        assert_eq!(db.types_origin(), path.display().to_string());
        assert_eq!(
            db.types(),
            [
                Link::new(TYPE_TYPE, TYPE_TYPE, TYPE_TYPE),
                Link::new("42", TYPE_TYPE, "42"),
                Link::new("my type", TYPE_TYPE, "my type"),
                Link::new("пункт", TYPE_TYPE, "пункт"),
            ]
        );
        db.ensure_types(false).await.unwrap();
        assert_eq!(
            sorted(db.read_all_links().await.unwrap()),
            sorted(db.types().to_vec())
        );
        assert_eq!(
            db.create_instance("пункт", "главная").await.unwrap(),
            Link::new("главная", "пункт", "главная")
        );
        assert_eq!(
            db.create_instance("42", "x").await.unwrap(),
            Link::new("x", "42", "x")
        );
        // The embedded markers are not defined in this file
        let error = db
            .create_instance(MENU_ITEM_TYPE, "home")
            .await
            .unwrap_err();
        assert!(error.to_string().contains(MENU_ITEM_TYPE), "{error}");

        // Entries that are not named doublets are refused
        let bad = fixture.path("bad-types.lino");
        std::fs::write(&bad, "type: type type\nlonely\n").unwrap();
        assert!(fixture.db("bad.links").with_types_file(&bad).is_err());
    });
}

#[test]
fn deletes_cascade_and_terminate_on_a_self_loop_and_a_two_cycle() {
    on_each_backend(|fixture| async move {
        let db = fixture.db("cycles.links");
        db.create_links(
            &[
                NewLink::named("a", "b", "x"),
                NewLink::named("b", "a", "x"),
                NewLink::named("loop", "loop", "x"),
                NewLink::anonymous("loop", "a"),
            ],
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            db.read_link("a").await.unwrap(),
            Some(Link::new("a", "b", "x"))
        );
        assert_eq!(
            db.read_link("b").await.unwrap(),
            Some(Link::new("b", "a", "x"))
        );
        assert_eq!(
            db.read_link("loop").await.unwrap(),
            Some(Link::new("loop", "loop", "x"))
        );

        // Deleting one end of the two-cycle deletes the other end and the
        // link that refers to it
        assert!(db.delete_link("a").await.unwrap());
        assert_eq!(
            sorted(db.read_all_links().await.unwrap()),
            sorted([Link::new("loop", "loop", "x"), Link::new("x", "x", "x")])
        );
        assert!(!db.delete_link("a").await.unwrap());
        assert!(db.delete_link("loop").await.unwrap());
        // x is a point (x: x x), the smallest self-loop
        assert!(db.delete_link("x").await.unwrap());
        assert_eq!(db.read_all_links().await.unwrap(), Vec::<Link>::new());
    });
}

#[test]
fn updates_make_a_two_cycle_that_deletes_from_one_end() {
    on_each_backend(|fixture| async move {
        let db = fixture.db("two-cycle.links");
        db.create_links(
            &[NewLink::named("a", "x", "y"), NewLink::named("b", "x", "z")],
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            db.update_link("a", "b", "b").await.unwrap(),
            Some(Link::new("a", "b", "b"))
        );
        assert_eq!(
            db.update_link("b", "a", "a").await.unwrap(),
            Some(Link::new("b", "a", "a"))
        );
        assert!(db.delete_link("b").await.unwrap());
        assert_eq!(
            sorted_ids(db.read_all_links().await.unwrap()),
            ["x", "y", "z"]
        );
    });
}

#[test]
fn deletes_only_menu_items_never_type_markers() {
    on_each_backend(|fixture| async move {
        let db = fixture.db("menu.links");
        let home = db
            .store_menu_item(&json!({ "label": "Home", "to": "/" }))
            .await
            .unwrap();
        db.create_instance(USER_TYPE, "alice").await.unwrap();
        let anonymous = db.create_link(home.clone(), "settings").await.unwrap();
        let before = sorted(db.read_all_links().await.unwrap());

        // Deleting a marker would cascade to every instance (and `type` to every marker)
        for name in [
            MENU_ITEM_TYPE,
            TYPE_TYPE,
            USER_TYPE,
            "alice",
            "settings",
            "missing",
        ] {
            assert!(!db.delete_menu_item(name).await.unwrap(), "{name}");
        }
        assert!(!db.delete_menu_item(anonymous.id).await.unwrap());
        assert_eq!(sorted(db.read_all_links().await.unwrap()), before);

        assert_eq!(
            db.get_all_menu_items().await.unwrap(),
            vec![Link::new(home.clone(), MENU_ITEM_TYPE, home.clone())]
        );
        assert!(db.delete_menu_item(home.clone()).await.unwrap());
        assert_eq!(db.read_link(home).await.unwrap(), None);
        assert_eq!(db.get_all_menu_items().await.unwrap(), Vec::<Link>::new());
    });
}

#[test]
fn updates_and_deletes_the_link_named_star_and_nothing_else() {
    // Unquoted, clink reads * as "any link", which matches every link
    on_each_backend(|fixture| async move {
        let db = fixture.db("star.links");
        db.ensure_types(false).await.unwrap();
        db.create_instance(USER_TYPE, "alice").await.unwrap();
        assert_eq!(
            db.create_instance(USER_TYPE, "*").await.unwrap(),
            Link::new("*", USER_TYPE, "*")
        );
        assert_eq!(
            db.update_link("*", "alice", "*").await.unwrap(),
            Some(Link::new("*", "alice", "*"))
        );
        assert!(db.delete_link("*").await.unwrap());
        assert_eq!(db.read_link("*").await.unwrap(), None);
        let mut expected = db.types().to_vec();
        expected.push(Link::new("alice", USER_TYPE, "alice"));
        assert_eq!(sorted(db.read_all_links().await.unwrap()), sorted(expected));
    });
}

#[test]
fn clears_the_database_type_markers_included() {
    on_each_backend(|fixture| async move {
        let db = fixture.db("clear.links");
        db.create_instance(MENU_ITEM_TYPE, "home").await.unwrap();
        assert!(db.clear_database().await.unwrap());
        assert_eq!(db.read_all_links().await.unwrap(), Vec::<Link>::new());
        db.ensure_types(true).await.unwrap();
        assert_eq!(
            sorted(db.read_all_links().await.unwrap()),
            sorted(db.types().to_vec())
        );
    });
}
