//! `RecursiveLinks` on the clink emulator and on clink 5.x (issue #28):
//! n-ary sequences `(S: sequence S)`, `(S.1: S e1)`, `(S.2: S.1 e2)`, ...,
//! and walks that end on self-loops and cycles.

mod support;

use std::sync::Arc;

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

/// Follow the first element of a doublet `depth` times, checking that both
/// elements are the same shared list each time.
fn first_of_shared_doublets(mut value: Nested, depth: usize) -> Nested {
    for level in 0..depth {
        let Nested::List(items) = value else {
            panic!("level {level} is not a list");
        };
        let [Nested::List(first), Nested::List(second)] = &*items else {
            panic!("level {level} is not a doublet of lists");
        };
        assert!(
            Arc::ptr_eq(first, second),
            "level {level} is expanded twice"
        );
        value = items[0].clone();
    }
    value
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
fn expands_each_link_once_so_shared_structure_is_read_in_linear_time() {
    on_each_backend(|fixture| async move {
        let recursive = recursive(&fixture, "shared.links");
        // (n1: a b) (n2: n1 n1) ... (n40: n39 n39) holds 2^39 copies of (a b)
        // when expanded naively
        let mut chain = vec![NewLink::named("n1", "a", "b")];
        chain.extend((2..=40).map(|k| {
            let below = format!("n{}", k - 1);
            NewLink::named(format!("n{k}"), below.clone(), below)
        }));
        recursive.db().create_links(&chain, None).await.unwrap();
        let ab = names(&["a", "b"]);
        let half = Nested::list([ab.clone(), ab.clone()]);
        let n3 = recursive.read_as_nested("n3").await.unwrap();
        assert_eq!(n3, Nested::list([half.clone(), half]));
        // A repeat is the list expanded first; checked on n3, so a regression
        // fails here instead of expanding n40 2^39 times
        assert_eq!(first_of_shared_doublets(n3, 2), ab);
        let n40 = recursive.read_as_nested("n40").await.unwrap();
        assert_eq!(first_of_shared_doublets(n40, 39), ab);
        // The same chain with a cycle: n1 refers back to n40, which stays a
        // reference inside its own expansion
        recursive.db().update_link("n1", "n40", "b").await.unwrap();
        let n40 = recursive.read_as_nested("n40").await.unwrap();
        assert_eq!(first_of_shared_doublets(n40, 39), names(&["n40", "b"]));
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
        ]))
        .unwrap();
        assert_eq!(text, "(('42' 'a b') (7 Главное))");
    });
}
