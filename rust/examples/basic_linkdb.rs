//! Basic `LinkDBService` operations with name-first references.
//!
//! This example shows how to:
//!
//! - load the type markers from types.lino into a database;
//! - create named instances such as `(home: menu-item home)`;
//! - create anonymous relations between names, including a self-loop;
//! - read, update and delete links (deletes cascade in clink).
//!
//! Run it with `cargo run --example basic_linkdb`. It needs clink 5.x
//! (`dotnet tool install --global clink`) and runs on the in-memory clink
//! emulator without it. The database lives in a temporary directory that is
//! removed at the end.

mod common;

use common::{show, Example};
use links_client::types::MENU_ITEM_TYPE;
use links_client::LinkFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== Basic LinkDB Example ===\n");
    let example = Example::new("example")?;
    let db = example.db("example.links");

    // Type markers come from types.lino: (type: type type), (menu-item: type menu-item), ...
    println!("1. Loading the type markers...");
    let markers: Vec<_> = db
        .ensure_types(false)
        .await?
        .into_iter()
        .flatten()
        .collect();
    println!("   {}\n", show(&markers));

    // Instances of a marker are named links (name: type name)
    println!("2. Creating two menu items...");
    let home = db.create_instance(MENU_ITEM_TYPE, "home").await?;
    let about = db.create_instance(MENU_ITEM_TYPE, "about").await?;
    println!("   {home} {about}\n");

    // Anonymous links get an address from clink; their references stay names
    println!("3. Placing about under home, and home under itself (a self-loop is legal data)...");
    let placement = db.create_link("about", "home").await?;
    let looped = db.create_link("home", "home").await?;
    println!("   {placement} {looped}\n");

    println!("4. Finding the links that point at home...");
    let filter = LinkFilter {
        target: Some("home".into()),
        ..LinkFilter::default()
    };
    println!("   {}\n", show(&db.find_links(&filter).await?));

    println!("5. Turning link {} around...", placement.id);
    let updated = db.update_link(&placement.id, "home", "about").await?;
    println!("   {}\n", show(&updated));

    // clink would silently rename that link, so the client refuses the request
    println!("6. Trying to give the pair (type menu-item) a second name...");
    match db
        .create_named_link("menu-item-2", "type", "menu-item")
        .await
    {
        Ok(link) => println!("   Unexpectedly created {link}\n"),
        Err(error) => println!("   Refused: {error}\n"),
    }

    // Deleting a link deletes every link that refers to it
    println!("7. Deleting home...");
    db.delete_link("home").await?;
    println!("   Left: {}", show(&db.read_all_links().await?));
    Ok(())
}
