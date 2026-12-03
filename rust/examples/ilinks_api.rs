//! The `ILinks` flat API with name-first references.
//!
//! Restrictions are `[id]`, `[source, target]` or `[id, source, target]`;
//! `ANY` is a variable (`$any`) that matches every reference, and `NULL` is
//! address 0, which clink reads as "no link".
//!
//! Run it with `cargo run --example ilinks_api`. It needs clink 5.x and runs
//! on the in-memory clink emulator without it. The database lives in a
//! temporary directory.

mod common;

use common::{show, Example};
use links_client::{ILinks, Link, LinkChange, LinkConstants, Reference};

/// No change handler.
const NO_HANDLER: Option<fn(LinkChange)> = None;

fn refs<const N: usize>(names: [&str; N]) -> [Reference; N] {
    names.map(Reference::from)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== ILinks Flat API Example ===\n");
    let example = Example::new("ilinks")?;
    let links = ILinks::from_db(example.db("ilinks.links"));
    let (any, null) = (LinkConstants::any(), LinkConstants::null());
    println!("Constants: ANY = {any}, NULL = {null}");

    println!("\n--- Creating Links ---");
    // A name in the id position creates a named link; points refer to themselves
    for name in ["alice", "bob", "carol"] {
        let id = links.create(&refs([name, name, name]), NO_HANDLER).await?;
        println!("Created {id}");
    }
    // Without an id clink assigns an address
    let knows = links.create(&refs(["alice", "bob"]), NO_HANDLER).await?;
    println!("Created (alice bob) at address {knows}");
    let back = links.create(&refs(["bob", "alice"]), NO_HANDLER).await?;
    println!("Created (bob alice) at address {back}");

    println!("\n--- Counting Links ---");
    println!("All links: {}", links.count(None).await?);
    let from_alice = [Reference::from("alice"), any.clone()];
    println!(
        "Links from alice: {}",
        links.count(Some(&from_alice)).await?
    );
    println!("Links with NULL: {}", links.count(Some(&[null])).await?);

    println!("\n--- Iterating Through Links ---");
    let mut seen = 0;
    links
        .each(
            Some(&[any.clone(), any.clone(), any.clone()]),
            Some(|link: &Link| {
                println!("  {link}");
                seen += 1;
                if seen >= 4 {
                    LinkConstants::Break
                } else {
                    LinkConstants::Continue
                }
            }),
        )
        .await?;

    println!("\n--- Updating Link ---");
    links
        .update(
            std::slice::from_ref(&knows),
            &[any, "alice".into(), "carol".into()],
            Some(|change: LinkChange| {
                println!("{} -> {}", show(&change.before), show(&change.after));
            }),
        )
        .await?;
    // update keeps the id; a different name in the id position is refused
    match links
        .update(&[knows], &refs(["renamed", "alice", "carol"]), NO_HANDLER)
        .await
    {
        Ok(id) => println!("Unexpectedly updated {id}"),
        Err(error) => println!("Refused: {error}"),
    }

    println!("\n--- Deleting Link ---");
    // Deleting bob also deletes (bob alice), which refers to it
    links
        .delete(
            &refs(["bob"]),
            Some(|change: LinkChange| println!("Deleted {}", show(&change.before))),
        )
        .await?;
    let mut left = Vec::new();
    links
        .each(
            None,
            Some(|link: &Link| {
                left.push(link.clone());
                LinkConstants::Continue
            }),
        )
        .await?;
    println!("Left: {}", show(&left));

    println!("\n=== Example Complete ===");
    Ok(())
}
