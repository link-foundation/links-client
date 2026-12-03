//! The `RecursiveLinks` API: nested lists and named entries as links.
//!
//! - Lists with two elements are doublets `(source target)`.
//! - Longer lists become explicit sequences, `(colors: sequence colors)`
//!   followed by `(colors.1: colors red)`, `(colors.2: colors.1 green)`, ...
//! - Names are names and numbers are addresses.
//! - Self-loops and cycles are legal data, and reading them terminates.
//!
//! Run it with `cargo run --example recursive_links`. The notation helpers
//! run without clink; storing needs clink 5.x and runs on the in-memory clink
//! emulator without it. The database lives in a temporary directory.

mod common;

use common::Example;
use links_client::{ILinks, Nested, NewLink, RecursiveLinks};
use serde_json::Value;

/// A nested value as JSON: names are strings and addresses are numbers.
fn to_json(nested: &Nested) -> Value {
    match nested {
        Nested::Ref(reference) => reference.to_json(),
        Nested::List(items) => Value::Array(items.iter().map(to_json).collect()),
        Nested::Object(entries) => Value::Object(
            entries
                .iter()
                .map(|(name, items)| {
                    let items = items.iter().map(to_json).collect();
                    (name.clone(), Value::Array(items))
                })
                .collect(),
        ),
    }
}

/// A list of values as JSON.
fn list_to_json(items: &[Nested]) -> Value {
    Value::Array(items.iter().map(to_json).collect())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== RecursiveLinks API Example ===\n");
    let example = Example::new("recursive")?;
    let recursive = RecursiveLinks::from_links(ILinks::from_db(example.db("recursive.links")));

    println!("--- Links Notation ---");
    let entries = vec![
        (
            "colors".to_string(),
            vec!["red".into(), "green".into(), "blue".into()],
        ),
        ("pair".to_string(), vec!["red".into(), "blue".into()]),
    ];
    let nested = Nested::Object(entries.clone());
    let notation = RecursiveLinks::to_links_notation(&nested);
    println!("{} -> {notation}", to_json(&nested));
    let parsed = RecursiveLinks::parse_links_notation(&notation)?;
    println!("{notation} -> {}", list_to_json(&parsed));
    // Unquoted digits are addresses; quoted ones are names
    let quoted = "(('1': 1 2))";
    let parsed = RecursiveLinks::parse_links_notation(quoted)?;
    println!("{quoted} -> {}", list_to_json(&parsed));

    println!("\n--- Storing Named Entries ---");
    let created = recursive.create_from_nested_object(&entries).await?;
    let created: Vec<String> = created
        .iter()
        .map(|(name, reference)| format!("{name} = {reference}"))
        .collect();
    println!("Created: {}", created.join(", "));
    if let Some(colors) = recursive.read_sequence("colors").await? {
        let colors: Vec<String> = colors.iter().map(ToString::to_string).collect();
        println!("colors holds {}", colors.join(" "));
    }

    println!("\n--- Storing Nested Lists ---");
    // The inner doublet is created first; the outer one refers to its address
    let pair = Nested::list(["red", "green"]);
    let created = recursive
        .create_from_nested_array(&[pair.clone(), Nested::List(vec![pair, "blue".into()])])
        .await?;
    let created: Vec<String> = created.iter().map(ToString::to_string).collect();
    println!("Created: {}", created.join(", "));

    println!("\n--- Reading Cycles ---");
    // A self-loop and a two-cycle are legal data and read back without looping
    recursive
        .db()
        .create_links(
            &[
                NewLink::named("loop", "loop", "red"),
                NewLink::named("ping", "pong", "red"),
                NewLink::named("pong", "ping", "blue"),
            ],
            None,
        )
        .await?;
    for reference in ["loop", "ping", "colors"] {
        let nested = recursive.read_as_nested(reference).await?;
        println!(
            "{reference} -> {} = {}",
            RecursiveLinks::to_links_notation(&nested),
            to_json(&nested)
        );
    }
    println!(
        "Links reachable from ping: {}",
        recursive.count_tree("ping").await?
    );

    println!("\n--- Stored Links ---");
    for link in recursive.get_all_links().await? {
        println!("{link}");
    }

    println!("\n=== Example Complete ===");
    Ok(())
}
