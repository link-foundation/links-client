//! `AuthStorageService` on the clink emulator and on clink 5.x (issue #28).
//!
//! Users, tokens and passwords are named instances of the `user`, `token`
//! and `password` markers from types.lino; `(tokenId userId)` and
//! `(passwordId userId)` say who owns what.

mod support;

use std::collections::HashSet;

use links_client::types::{PASSWORD_TYPE, TOKEN_TYPE, TYPE_TYPE, USER_TYPE};
use links_client::{AuthStorageService, EntityCount, Link, LinkDBService, Reference};
use serde_json::{json, Value};
use support::{on_each_backend, on_emulator, sorted, Fixture};

fn alice() -> Value {
    json!({
        "username": "alice",
        "email": "alice@example.com",
        "profile": { "firstName": "Alice", "role": "admin" }
    })
}

fn bob() -> Value {
    json!({
        "username": "bob",
        "email": "bob@example.com",
        "profile": { "firstName": "Bob", "role": "user" }
    })
}

fn auth(fixture: &Fixture) -> AuthStorageService {
    AuthStorageService::from_db(fixture.db("auth.links"), fixture.path("auth-data")).unwrap()
}

fn id(entity: &Value, field: &str) -> String {
    entity[field]
        .as_str()
        .unwrap_or_else(|| panic!("no {field} in {entity}"))
        .to_string()
}

/// `prefix_` followed by decimal digits.
fn is_generated_id(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('_'))
        .is_some_and(|digits| {
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ`.
fn is_iso_timestamp(text: &str) -> bool {
    const PATTERN: &str = "dddd-dd-ddTdd:dd:dd.dddZ";
    text.len() == PATTERN.len()
        && text.bytes().zip(PATTERN.bytes()).all(|(byte, expected)| {
            if expected == b'd' {
                byte.is_ascii_digit()
            } else {
                byte == expected
            }
        })
}

/// Links of an entity: its instance link and the relations it takes part in.
fn links_of<'a>(links: &'a [Link], entity: &str) -> Vec<&'a Link> {
    links
        .iter()
        .filter(|link| link.id == entity || link.source == entity || link.target == entity)
        .collect()
}

const fn count(links: usize, files: usize) -> EntityCount {
    EntityCount { links, files }
}

#[test]
fn stores_users_passwords_and_tokens_as_named_instances_owned_by_users() {
    on_each_backend(|fixture| async move {
        let auth = auth(&fixture);
        let db = auth.db();
        let user1 = auth.create_user(&alice()).await.unwrap();
        let user2 = auth.create_user(&bob()).await.unwrap();
        let (alice_id, bob_id) = (id(&user1, "userId"), id(&user2, "userId"));
        assert!(is_generated_id(&alice_id, "user"), "{alice_id}");
        assert_ne!(alice_id, bob_id);
        assert_eq!(user1["username"], json!("alice"));
        assert!(
            is_iso_timestamp(user1["createdAt"].as_str().unwrap()),
            "{user1}"
        );
        assert_eq!(
            db.read_link(alice_id.as_str()).await.unwrap(),
            Some(Link::new(alice_id.as_str(), USER_TYPE, alice_id.as_str()))
        );
        assert_eq!(
            auth.get_user(alice_id.as_str()).await.unwrap(),
            Some(user1.clone())
        );
        let mut usernames: Vec<Value> = auth
            .get_all_users()
            .await
            .unwrap()
            .into_iter()
            .map(|user| user["username"].clone())
            .collect();
        usernames.sort_by_key(ToString::to_string);
        assert_eq!(usernames, [json!("alice"), json!("bob")]);
        assert_eq!(
            auth.find_user_by_username("alice")
                .await
                .unwrap()
                .map(|user| id(&user, "userId")),
            Some(alice_id.clone())
        );
        assert_eq!(
            auth.find_user_by_email("bob@example.com")
                .await
                .unwrap()
                .map(|user| id(&user, "userId")),
            Some(bob_id.clone())
        );
        assert_eq!(auth.find_user_by_username("nobody").await.unwrap(), None);

        let updated = auth
            .update_user(
                alice_id.as_str(),
                &json!({ "userId": "user_1", "profile": { "firstName": "Alicia" } }),
            )
            .await
            .unwrap();
        assert_eq!(updated["userId"], json!(alice_id));
        assert_eq!(
            auth.get_user(alice_id.as_str()).await.unwrap().unwrap()["profile"]["firstName"],
            json!("Alicia")
        );
        let error = auth.update_user("user_0", &json!({})).await.unwrap_err();
        assert_eq!(error.to_string(), "User user_0 not found");

        // A user has one password; setting another replaces it
        let first = auth
            .set_password(
                alice_id.as_str(),
                &json!({ "hash": "h1", "salt": "s1", "algorithm": "pbkdf2" }),
            )
            .await
            .unwrap();
        let first_id = id(&first, "passwordId");
        assert!(is_generated_id(&first_id, "pwd"), "{first_id}");
        let second = auth
            .set_password(
                alice_id.as_str(),
                &json!({ "hash": "h2", "salt": "s2", "algorithm": "pbkdf2" }),
            )
            .await
            .unwrap();
        let second_id = id(&second, "passwordId");
        let passwords: Vec<String> = auth
            .get_user_passwords(alice_id.as_str())
            .await
            .unwrap()
            .iter()
            .map(|password| id(password, "passwordId"))
            .collect();
        assert_eq!(passwords, [second_id.as_str()]);
        assert_eq!(
            auth.get_user_password(alice_id.as_str())
                .await
                .unwrap()
                .unwrap()["hash"],
            json!("h2")
        );
        assert_eq!(db.read_link(first_id.as_str()).await.unwrap(), None);
        assert_eq!(auth.get_user_password(bob_id.as_str()).await.unwrap(), None);

        let token1 = auth
            .create_token(
                alice_id.as_str(),
                &json!({ "apiKey": "key-1", "permissions": ["read"] }),
            )
            .await
            .unwrap();
        let token2 = auth
            .create_token(
                alice_id.as_str(),
                &json!({ "apiKey": "key-2", "permissions": ["write"] }),
            )
            .await
            .unwrap();
        let token3 = auth
            .create_token(
                bob_id.as_str(),
                &json!({ "apiKey": "key-3", "permissions": [] }),
            )
            .await
            .unwrap();
        let (token1_id, token2_id) = (id(&token1, "tokenId"), id(&token2, "tokenId"));
        assert!(is_generated_id(&token1_id, "token"), "{token1_id}");
        assert_eq!(token1["userId"], json!(alice_id));
        assert_eq!(
            auth.get_token(token1_id.as_str()).await.unwrap(),
            Some(token1.clone())
        );

        let links = db.read_all_links().await.unwrap();
        let mut token_links: Vec<(String, String)> = links_of(&links, &token1_id)
            .into_iter()
            .map(|link| (link.source.to_string(), link.target.to_string()))
            .collect();
        token_links.sort();
        let mut expected = vec![
            (TOKEN_TYPE.to_string(), token1_id.clone()),
            (token1_id.clone(), alice_id.clone()),
        ];
        expected.sort();
        assert_eq!(token_links, expected);
        assert!(links
            .iter()
            .any(|link| link.source == second_id.as_str() && link.target == alice_id.as_str()));
        let mut keys: Vec<Value> = auth
            .get_user_tokens(alice_id.as_str())
            .await
            .unwrap()
            .into_iter()
            .map(|token| token["apiKey"].clone())
            .collect();
        keys.sort_by_key(ToString::to_string);
        assert_eq!(keys, [json!("key-1"), json!("key-2")]);
        let keys: Vec<Value> = auth
            .get_user_tokens(bob_id.as_str())
            .await
            .unwrap()
            .into_iter()
            .map(|token| token["apiKey"].clone())
            .collect();
        assert_eq!(keys, [json!("key-3")]);
        assert_eq!(
            auth.find_token_by_api_key("key-2")
                .await
                .unwrap()
                .map(|token| id(&token, "tokenId")),
            Some(token2_id.clone())
        );
        assert_eq!(auth.find_token_by_api_key("key-0").await.unwrap(), None);

        let stats = auth.get_statistics().await.unwrap();
        assert_eq!(stats.total_links, links.len());
        assert_eq!(
            (stats.users, stats.tokens, stats.passwords),
            (count(2, 2), count(3, 3), count(1, 1))
        );

        assert!(auth.delete_token(token2_id.as_str()).await.unwrap());
        let keys: Vec<Value> = auth
            .get_user_tokens(alice_id.as_str())
            .await
            .unwrap()
            .into_iter()
            .map(|token| token["apiKey"].clone())
            .collect();
        assert_eq!(keys, [json!("key-1")]);
        assert_eq!(auth.get_token(token2_id.as_str()).await.unwrap(), None);

        // Deleting a user deletes its tokens and passwords, and nothing of other users
        assert!(auth.delete_user(alice_id.as_str()).await.unwrap());
        assert_eq!(auth.get_user(alice_id.as_str()).await.unwrap(), None);
        assert_eq!(
            auth.get_user_tokens(alice_id.as_str()).await.unwrap(),
            Vec::<Value>::new()
        );
        assert_eq!(
            auth.get_user_password(alice_id.as_str()).await.unwrap(),
            None
        );
        let left = db.read_all_links().await.unwrap();
        for entity in [&alice_id, &token1_id, &second_id] {
            assert!(links_of(&left, entity).is_empty(), "{entity}: {left:?}");
        }
        let bob_tokens: Vec<String> = auth
            .get_user_tokens(bob_id.as_str())
            .await
            .unwrap()
            .iter()
            .map(|token| id(token, "tokenId"))
            .collect();
        assert_eq!(bob_tokens, [id(&token3, "tokenId")]);
        let stats = auth.get_statistics().await.unwrap();
        assert_eq!(
            (stats.users, stats.tokens, stats.passwords),
            (count(1, 1), count(1, 1), count(0, 0))
        );
    });
}

#[test]
fn refuses_tokens_and_passwords_of_users_that_do_not_exist_and_leaves_no_files() {
    on_each_backend(|fixture| async move {
        let auth = auth(&fixture);
        let error = auth
            .create_token("user_0", &json!({ "apiKey": "orphan" }))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "User user_0 not found");
        let error = auth
            .set_password("user_0", &json!({ "hash": "x" }))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "User user_0 not found");
        // A token is not a user, even though it is a named link
        let user = auth.create_user(&alice()).await.unwrap();
        let token = auth
            .create_token(id(&user, "userId"), &json!({ "apiKey": "key" }))
            .await
            .unwrap();
        let error = auth
            .create_token(id(&token, "tokenId"), &json!({ "apiKey": "nested" }))
            .await
            .unwrap_err();
        assert!(error.to_string().ends_with("not found"), "{error}");

        let stats = auth.get_statistics().await.unwrap();
        assert_eq!(
            (stats.users.files, stats.tokens.files, stats.passwords.files),
            (1, 1, 0)
        );
        let instances: Vec<Reference> = auth
            .db()
            .read_all_links()
            .await
            .unwrap()
            .into_iter()
            .filter(|link| link.source == TOKEN_TYPE)
            .map(|link| link.id)
            .collect();
        assert_eq!(instances, [Reference::name(id(&token, "tokenId"))]);
        assert!(!auth.delete_user("user_0").await.unwrap());
        assert_eq!(auth.get_all_users().await.unwrap().len(), 1);
    });
}

#[test]
fn deletes_only_instances_of_the_type_never_type_markers() {
    on_each_backend(|fixture| async move {
        let auth = auth(&fixture);
        let db = auth.db();
        let user = auth.create_user(&alice()).await.unwrap();
        let user_id = id(&user, "userId");
        let token = auth
            .create_token(user_id.as_str(), &json!({ "apiKey": "key" }))
            .await
            .unwrap();
        let token_id = id(&token, "tokenId");
        let password = auth
            .set_password(user_id.as_str(), &json!({ "hash": "h", "salt": "s" }))
            .await
            .unwrap();
        let before = sorted(db.read_all_links().await.unwrap());

        // Deleting a marker would cascade to every instance (and `type` to every marker)
        for name in [USER_TYPE, TYPE_TYPE, token_id.as_str()] {
            assert!(
                !auth.delete_user(name).await.unwrap(),
                "delete_user({name})"
            );
        }
        for name in [TOKEN_TYPE, TYPE_TYPE, user_id.as_str()] {
            assert!(
                !auth.delete_token(name).await.unwrap(),
                "delete_token({name})"
            );
        }
        for name in [PASSWORD_TYPE, TYPE_TYPE, user_id.as_str()] {
            assert!(
                !auth.delete_password(name).await.unwrap(),
                "delete_password({name})"
            );
        }
        assert_eq!(sorted(db.read_all_links().await.unwrap()), before);
        assert_eq!(auth.get_user(user_id.as_str()).await.unwrap(), Some(user));
        assert_eq!(
            auth.get_token(token_id.as_str()).await.unwrap(),
            Some(token)
        );

        assert!(auth
            .delete_password(id(&password, "passwordId"))
            .await
            .unwrap());
        assert_eq!(
            auth.get_user_password(user_id.as_str()).await.unwrap(),
            None
        );
    });
}

#[test]
fn gives_equal_requests_different_names() {
    on_emulator(|fixture| async move {
        let auth = auth(&fixture);
        let first = auth.create_user(&alice()).await.unwrap();
        let second = auth.create_user(&alice()).await.unwrap();
        assert_ne!(first["userId"], second["userId"]);
        assert_eq!(auth.get_all_users().await.unwrap().len(), 2);
        let ids: HashSet<String> = (0..20)
            .map(|_| AuthStorageService::generate_id(&alice(), "user").unwrap())
            .collect();
        assert_eq!(ids.len(), 20);
    });
}

#[test]
fn clears_links_and_data_files() {
    on_emulator(|fixture| async move {
        let auth = auth(&fixture);
        let user = auth.create_user(&alice()).await.unwrap();
        auth.create_token(id(&user, "userId"), &json!({ "apiKey": "key" }))
            .await
            .unwrap();
        auth.set_password(id(&user, "userId"), &json!({ "hash": "h" }))
            .await
            .unwrap();
        assert!(auth.clear_all_auth_data().await.unwrap());
        assert_eq!(
            auth.db().read_all_links().await.unwrap(),
            Vec::<Link>::new()
        );
        let stats = auth.get_statistics().await.unwrap();
        assert_eq!(
            (
                stats.total_links,
                stats.users.files,
                stats.tokens.files,
                stats.passwords.files
            ),
            (0, 0, 0, 0)
        );
    });
}

#[test]
fn requires_the_user_token_and_password_markers_in_the_types_file() {
    on_emulator(|fixture| async move {
        let types = fixture.path("types.lino");
        std::fs::write(
            &types,
            format!(
                "type: type type\n{USER_TYPE}: type {USER_TYPE}\n{TOKEN_TYPE}: type {TOKEN_TYPE}\n"
            ),
        )
        .unwrap();
        let db: LinkDBService = fixture.db("auth.links").with_types_file(&types).unwrap();
        let error = AuthStorageService::from_db(db, fixture.path("auth")).unwrap_err();
        assert!(error.to_string().contains(PASSWORD_TYPE), "{error}");
    });
}
