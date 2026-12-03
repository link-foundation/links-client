//! `AuthStorageService`: users, tokens and passwords as named links.
//!
//! Each entity is an instance of a marker from types.lino, such as
//! `(user_…: user user_…)`, and `(token_… user_…)` says who owns a token.
//!
//! The delete methods delete only instances of their type: asked to delete
//! a type marker such as `user` or `type`, or an entity of another type,
//! they delete nothing and return false.
//!
//! Run it with `cargo run --example auth_storage`. It needs clink 5.x and
//! runs on the in-memory clink emulator without it. The database and the
//! data files live in a temporary directory.

mod common;

use common::{show, Example};
use links_client::types::{TYPE_TYPE, USER_TYPE};
use links_client::AuthStorageService;
use serde_json::{json, Value};

/// A string field of a stored entity.
fn field<'a>(entity: &'a Value, name: &str) -> Result<&'a str, String> {
    entity
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{name} missing in {entity}"))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== AuthStorageService Example ===\n");
    let example = Example::new("auth")?;
    let auth_storage = AuthStorageService::from_db(example.db("auth.links"), example.path("data"))?;

    println!("1. Creating a user...");
    let user = auth_storage
        .create_user(&json!({
            "username": "alice",
            "email": "alice@example.com",
            "profile": {"firstName": "Alice", "lastName": "Smith"}
        }))
        .await?;
    let user_id = field(&user, "userId")?;
    println!("   {user_id} ({})\n", field(&user, "username")?);

    println!("2. Setting a password...");
    let password = auth_storage
        .set_password(
            user_id,
            &json!({
                "hash": "hashed_password_here",
                "salt": "random_salt_here",
                "algorithm": "pbkdf2-sha512",
                "iterations": 100_000
            }),
        )
        .await?;
    println!("   {}\n", field(&password, "passwordId")?);

    println!("3. Creating an API token...");
    let token = auth_storage
        .create_token(
            user_id,
            &json!({"apiKey": "api_key_12345", "permissions": ["read", "write"]}),
        )
        .await?;
    println!("   {}\n", field(&token, "tokenId")?);

    println!("4. Finding the user by the API key...");
    match auth_storage.find_token_by_api_key("api_key_12345").await? {
        Some(found) => println!("   {}\n", field(&found, "userId")?),
        None => println!("   Not found\n"),
    }

    println!("5. Stored links:");
    for link in auth_storage.db().read_all_links().await? {
        println!("   {link}");
    }

    println!(
        "\n6. Statistics: {:?}",
        auth_storage.get_statistics().await?
    );

    // The type markers are data too, but they are not users
    println!("\n7. Trying to delete the type markers and the token as users...");
    for name in [USER_TYPE, TYPE_TYPE, field(&token, "tokenId")?] {
        let deleted = auth_storage.delete_user(name).await?;
        println!("   delete_user({name}) -> {deleted}");
    }

    println!("\n8. Deleting the user deletes its token and password links too...");
    let deleted = auth_storage.delete_user(user_id).await?;
    println!("   delete_user({user_id}) -> {deleted}");
    let left = auth_storage.db().read_all_links().await?;
    println!("   Links left: {}", show(&left));

    println!("\nExample completed successfully!");
    Ok(())
}
