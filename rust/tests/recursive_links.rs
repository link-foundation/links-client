//! `RecursiveLinks` on the clink emulator and on clink 5.x (issue #28):
//! n-ary sequences `(S: sequence S)`, `(S.1: S e1)`, `(S.2: S.1 e2)`, ...,
//! and walks that end on self-loops and cycles.

mod support;

use links_client::api::recursive_links::sequence_element_name;
use links_client::types::SEQUENCE_TYPE;
use links_client::{ILinks, Link, Nested, NewLink, RecursiveLinks, Reference};
use support::{on_each_backend, sorted_ids, Fixture};

fn recursive(fixture: &Fixture, name: &str) -> RecursiveLinks {
    RecursiveLinks::from_links(ILinks::from_db(fixture.db(name)))
}

fn r(reference: impl Into<Reference>) -> Nested {
    Nested::Ref(reference.into())
}

fn names(items: &[&str]) -> Nested {
    Nested::list(items.iter().copied())
}

#[test]
fn stores_n_ary_sequences_as_chains_of_named_links() {
    on_each_backend(|fixture| async move {
        let recursive = recursive(&fixture, "sequences.links");
        let db = recursive.db();
        let anonymous = db.create_link("p", "q").await.unwrap();
        let address = anonymous.id.as_address().unwrap();
        let elements: Vec<Reference> = vec![
            "red".into(),
            "7".into(),
            Reference::Address(address),
            "Главное меню".into(),
            "red".into(),
        ];
        let colors = recursive
            .create_sequence(&elements, Some("colors"))
            .await
            .unwrap();
        assert_eq!(colors, "colors");
        assert_eq!(
            db.read_link("colors").await.unwrap(),
            Some(Link::new("colors", SEQUENCE_TYPE, "colors"))
        );
        let mut previous = Reference::name("colors");
        for (index, element) in elements.iter().enumerate() {
            let id = sequence_element_name("colors", index + 1);
            assert_eq!(id, format!("colors.{}", index + 1));
            assert_eq!(
                db.read_link(id.as_str()).await.unwrap(),
                Some(Link::new(id.as_str(), previous.clone(), element.clone())),
                "{id}"
            );
            previous = Reference::name(id);
        }
        assert_eq!(
            recursive.read_sequence("colors").await.unwrap(),
            Some(elements.clone())
        );
        // The anonymous element expands to its pair
        assert_eq!(
            recursive.read_as_nested("colors").await.unwrap(),
            Nested::list([
                r("red"),
                r("7"),
                names(&["p", "q"]),
                r("Главное меню"),
                r("red"),
            ])
        );

        // The same elements give the same sequence; other elements are refused
        assert_eq!(
            recursive
                .create_sequence(&elements, Some("colors"))
                .await
                .unwrap(),
            colors
        );
        let error = recursive
            .create_sequence(&["blue".into(), "green".into()], Some("colors"))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("already holds"), "{error}");

        // Longer nested lists become sequences with content names
        let created = recursive
            .create_from_nested_array(&[names(&["a", "b", "c", "d"])])
            .await
            .unwrap();
        let name = created[0].as_name().expect("a sequence name").to_string();
        assert!(name.starts_with("seq-"), "{name}");
        assert_eq!(
            recursive.read_sequence(&name).await.unwrap(),
            Some(["a", "b", "c", "d"].map(Reference::from).to_vec())
        );
        assert_eq!(
            recursive
                .create_from_nested_array(&[names(&["a", "b", "c", "d"])])
                .await
                .unwrap(),
            created
        );

        // A sequence that contains itself, by name
        let looped = recursive
            .create_from_nested_object(&[("loop".to_string(), vec![r("loop"), r("a"), r("b")])])
            .await
            .unwrap();
        assert_eq!(looped.get("loop"), Some(&Reference::name("loop")));
        assert_eq!(
            recursive.read_as_nested("loop").await.unwrap(),
            names(&["loop", "a", "b"])
        );
    });
}

#[test]
fn walks_and_deletes_end_on_self_loops_and_two_cycles() {
    on_each_backend(|fixture| async move {
        let recursive = recursive(&fixture, "cycles.links");
        recursive
            .db()
            .create_links(
                &[
                    NewLink::named("p", "q", "x"),
                    NewLink::named("q", "p", "x"),
                    NewLink::named("loop", "loop", "y"),
                    NewLink::named("leaf", "loop", "z"),
                ],
                None,
            )
            .await
            .unwrap();

        assert_eq!(
            recursive.read_as_nested("loop").await.unwrap(),
            names(&["loop", "y"])
        );
        assert_eq!(
            recursive.read_as_nested("p").await.unwrap(),
            Nested::list([names(&["p", "x"]), r("x")])
        );
        assert_eq!(
            recursive.read_as_nested("q").await.unwrap(),
            Nested::list([names(&["q", "x"]), r("x")])
        );
        // Points stay references
        assert_eq!(recursive.read_as_nested("x").await.unwrap(), r("x"));

        assert_eq!(
            sorted_ids(recursive.get_children("loop").await.unwrap()),
            ["leaf", "loop"]
        );
        assert_eq!(
            sorted_ids(recursive.get_parents("x").await.unwrap()),
            ["p", "q", "x"]
        );
        assert_eq!(
            sorted_ids(recursive.tree_links("p").await.unwrap()),
            ["p", "q"]
        );
        assert_eq!(
            sorted_ids(recursive.tree_links("loop").await.unwrap()),
            ["leaf", "loop"]
        );
        assert_eq!(recursive.count_tree("q").await.unwrap(), 2);
        assert_eq!(recursive.count_tree("missing").await.unwrap(), 0);

        assert!(recursive.delete_link("p", true).await.unwrap());
        assert!(recursive.delete_link("loop", true).await.unwrap());
        assert!(!recursive.delete_link("loop", true).await.unwrap());
        assert!(!recursive.delete_link("missing", false).await.unwrap());
        assert_eq!(
            sorted_ids(recursive.get_all_links().await.unwrap()),
            ["x", "y", "z"]
        );
    });
}

#[test]
fn stores_doublets_and_reads_them_back_as_pairs() {
    on_each_backend(|fixture| async move {
        let recursive = recursive(&fixture, "pairs.links");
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
        assert_eq!(
            recursive.read_as_nested(pair.clone()).await.unwrap(),
            names(&["home", "settings"])
        );
        assert_eq!(
            recursive.read_as_nested(nested.clone()).await.unwrap(),
            Nested::list([names(&["a", "b"]), r("c")])
        );
        // Addresses that do not exist are refused instead of created
        let before = recursive.get_all_links().await.unwrap().len();
        assert!(recursive
            .create_from_nested_array(&[Nested::list([9999_u64, 9998])])
            .await
            .is_err());
        assert_eq!(recursive.get_all_links().await.unwrap().len(), before);

        let text = RecursiveLinks::to_links_notation(&Nested::list([
            names(&["42", "a b"]),
            Nested::list([r(7_u64), r("Главное")]),
        ]));
        assert_eq!(text, "(('42' 'a b') (7 Главное))");
    });
}
