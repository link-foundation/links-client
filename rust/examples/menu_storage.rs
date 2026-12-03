//! `MenuStorageService`: menus as graphs of named items.
//!
//! Each item is `(menu-item-<hash>: menu-item menu-item-<hash>)` and
//! `(child parent)` places it under a parent. An item may have several
//! parents or be part of a cycle; reading and deleting follow each item once,
//! and an item listed again is marked with `&` here (`is_ref`).
//!
//! Only menu items are deleted: asked to delete a type marker such as
//! `menu-item` or `type`, the service deletes nothing and returns false.
//!
//! Run it with `cargo run --example menu_storage`. It needs clink 5.x and
//! runs on the in-memory clink emulator without it. The database and the
//! item files live in a temporary directory.

mod common;

use common::Example;
use links_client::types::{MENU_ITEM_TYPE, TYPE_TYPE};
use links_client::{MenuEntry, MenuStorageService, Reference};
use serde_json::{json, Value};

/// Print entries, marking items that were already listed above with `&`.
fn show(entries: &[MenuEntry], indent: &str) {
    for entry in entries {
        let label = entry.data.get("label").and_then(Value::as_str);
        let mark = if entry.is_ref { "&" } else { "" };
        println!("{indent}- {mark}{}", label.unwrap_or("?"));
        show(&entry.items, &format!("{indent}  "));
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== MenuStorageService Example ===\n");
    let example = Example::new("menu")?;
    let menu_storage = MenuStorageService::from_db(example.db("menu.links"))?
        .with_data_dir(example.path("menu-items"));

    let menu = [
        json!({
            "label": "Dashboard",
            "icon": "pi pi-home",
            "to": "/dashboard",
            "items": [
                {"label": "Analytics", "icon": "pi pi-chart-bar", "to": "/dashboard/analytics"},
                {"label": "Reports", "icon": "pi pi-file", "to": "/dashboard/reports"}
            ]
        }),
        json!({
            "label": "Settings",
            "icon": "pi pi-cog",
            "to": "/settings",
            "items": [{"label": "Profile", "icon": "pi pi-user", "to": "/settings/profile"}]
        }),
    ];

    println!("1. Storing the menu...");
    let roots = menu_storage.store_menu_structure(&menu, None).await?;
    let [dashboard, settings] = roots.as_slice() else {
        return Err(format!("expected two root items, got {roots:?}").into());
    };
    println!("   Root items: {dashboard}, {settings}\n");

    // An item may have several parents, and menus may contain cycles
    println!("2. Adding Reports under Settings, and Settings under its own child Profile...");
    let reports = &menu[0]["items"][1];
    let profile = MenuStorageService::generate_item_id(&menu[1]["items"][0]);
    menu_storage
        .store_menu_item(reports, Some(settings.into()))
        .await?;
    let settings_data = json!({"label": "Settings", "icon": "pi pi-cog", "to": "/settings"});
    menu_storage
        .store_menu_item(&settings_data, Some(profile.into()))
        .await?;
    println!("   Reports has two parents; Settings -> Profile -> Settings is a cycle\n");

    println!("3. Reading the menu back...");
    show(&menu_storage.get_menu_structure(None).await?, "   ");

    println!(
        "\n4. Statistics: {:?}",
        menu_storage.get_statistics().await?
    );

    // The type markers are data too, but they are not menu items
    println!("\n5. Trying to delete the type markers...");
    for marker in [MENU_ITEM_TYPE, TYPE_TYPE] {
        let deleted = menu_storage.delete_menu_item(marker).await?;
        println!("   delete_menu_item({marker}) -> {deleted}");
    }

    // Deleting follows the cycle once and removes everything below Settings
    println!("\n6. Deleting Settings (Profile and Reports are below it)...");
    let deleted = menu_storage
        .delete_menu_item(Reference::from(settings))
        .await?;
    println!("   delete_menu_item({settings}) -> {deleted}");
    show(&menu_storage.get_menu_structure(None).await?, "   ");

    println!("\nExample completed successfully!");
    Ok(())
}
