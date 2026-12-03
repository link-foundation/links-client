# Links Client (Rust)

Rust client library for [link-cli](https://github.com/link-foundation/link-cli)
(`clink`), a Links Theory database. It uses the same data model as the
JavaScript and Python clients, so a database written by one client can be read
by the others.

## Installation

Add this to your `Cargo.toml`:

```toml
[dependencies]
links-client = "2.0.0"
serde_json = "1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

The crate needs Rust 1.87 or later.

### Prerequisites

Install link-cli 5.x (it runs on .NET 10):

```bash
dotnet tool install --global clink
```

clink 2.x rewrites names that contain digits, so the client and its tests need
clink 5.0 or later; CI uses 5.6.0. `LinkDBService::in_memory()`,
`ILinks::in_memory()` and `RecursiveLinks::in_memory()` run on an in-memory
emulator of clink 5.x instead, which is enough to try the API.

## Data model

A `Reference` is a **name** (`Reference::from("home")`) or an **address**
(`Reference::from(7_u64)`, a number that clink assigned to an anonymous link);
the name `"1"` and the address `1` are different references. clink output is
parsed with [links-notation](https://github.com/link-foundation/links-notation).
Type markers such as `menu-item` and `user` are data in
[`src/types.lino`](src/types.lino), loaded into the database before the
services write; `LinkDBService::with_types_file` loads another file. Self-loops
and cycles are legal data, and every traversal follows each link once.

See [DATA_MODEL.md](../DATA_MODEL.md) for the full model and the clink
behaviour the client relies on.

## Usage

The examples below are compiled by `cargo test --doc`.

### LinkDBService

```rust,no_run
use links_client::{LinkDBService, LinkFilter};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db = LinkDBService::new(Some("data/example.links".into()));

    db.ensure_types(false).await?; // (type: type type) (menu-item: type menu-item) ...
    db.create_instance("menu-item", "home").await?; // (home: menu-item home)
    db.create_instance("menu-item", "about").await?;
    let placement = db.create_link("about", "home").await?; // (9: about home)
    db.create_link("home", "home").await?; // a self-loop is fine

    let filter = LinkFilter {
        target: Some("home".into()),
        ..LinkFilter::default()
    };
    for link in db.find_links(&filter).await? {
        println!("{link}");
    }
    db.update_link(&placement.id, "home", "about").await?;

    // Deleting a link also deletes every link that refers to it
    db.delete_link("home").await?;
    Ok(())
}
```

`create_named_link(name, source, target)` creates `(name: source target)` and
`create_links(&[NewLink::named(..), ..], None)` creates several links in one
clink call, so names defined in the batch may refer to each other. Requests
that clink would turn into a silent rename or merge (a second name for an
existing pair, an address that does not exist) are refused with an error.

### ILinks and RecursiveLinks

```rust,no_run
use links_client::{ILinks, LinkChange, LinkConstants, Nested, RecursiveLinks};

const NO_HANDLER: Option<fn(LinkChange)> = None;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let links = ILinks::new(Some("data/example.links".into()));
    // ANY is the variable $any; NULL (LinkConstants::null()) is the address 0
    let any = LinkConstants::any();
    for name in ["alice", "bob"] {
        links.create(&[name.into(), name.into(), name.into()], NO_HANDLER).await?;
    }
    links.create(&["alice".into(), "bob".into()], NO_HANDLER).await?;
    let from_alice = links.count(Some(&["alice".into(), any])).await?; // 2
    println!("{from_alice} links start at alice");

    let recursive = RecursiveLinks::from_links(links);
    let colors = vec!["red".into(), "green".into(), "blue".into()];
    recursive
        .create_from_nested_object(&[("colors".to_string(), colors)])
        .await?;
    recursive.read_sequence("colors").await?; // Some([red, green, blue])
    let nested = recursive.read_as_nested("colors").await?;
    assert_eq!(nested, Nested::list(["red", "green", "blue"]));
    Ok(())
}
```

Lists with two elements become doublets; longer lists become explicit
sequences `(colors: sequence colors)`, `(colors.1: colors red)`,
`(colors.2: colors.1 green)`, `(colors.3: colors.2 blue)`.

`read_as_nested` expands each link once. A link that occurs inside its own
expansion stays a reference, and every other repeat is the same shared list
(`Nested::List` holds an `Arc<[Nested]>`), so shared structure is read in linear
time. This example runs on the emulator:

```rust
use links_client::{Nested, NewLink, RecursiveLinks};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let recursive = RecursiveLinks::in_memory();
    let cycle = [
        NewLink::named("ping", "pong", "red"),
        NewLink::named("pong", "ping", "blue"),
    ];
    recursive.db().create_links(&cycle, None).await?;
    // ping -> ((ping blue) red): the inner ping is a reference
    let ping = recursive.read_as_nested("ping").await?;
    assert_eq!(ping, Nested::list([Nested::list(["ping", "blue"]), "red".into()]));
    assert_eq!(RecursiveLinks::to_links_notation(&ping)?, "((ping blue) red)");
    Ok(())
}
```

### MenuStorageService

```rust,no_run
use links_client::MenuStorageService;
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let menu_storage = MenuStorageService::new(Some("data/menu.links".into()))?
        .with_data_dir("data/menu-items");

    let menu = [json!({
        "label": "Dashboard",
        "icon": "pi pi-home",
        "to": "/dashboard",
        "items": [{"label": "Analytics", "to": "/dashboard/analytics"}]
    })];
    let roots = menu_storage.store_menu_structure(&menu, None).await?; // ["menu-item-…"]
    for entry in menu_storage.get_menu_structure(None).await? {
        println!("{}", entry.to_json());
    }
    menu_storage.delete_menu_item(roots[0].as_str()).await?;
    Ok(())
}
```

Each item is `(menu-item-<hash>: menu-item menu-item-<hash>)` with its fields
in `<data dir>/<name>.json`, and `(child parent)` places it under a parent. An
item may have several parents or be part of a cycle: `get_menu_structure`
lists a repeated item with `is_ref` set (`_ref: true` in JSON) and does not
expand it again, and `delete_menu_item` removes everything below an item once.
It deletes only menu items: for a type marker such as `menu-item` it deletes
nothing and returns `false`.

### AuthStorageService

```rust,no_run
use links_client::AuthStorageService;
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let auth_storage = AuthStorageService::new(Some("data/auth-data".into()))?;

    // (user_<n>: user user_<n>)
    let user = auth_storage
        .create_user(&json!({"username": "alice", "email": "alice@example.com"}))
        .await?;
    let user_id = user["userId"].as_str().ok_or("no userId")?;

    // (pwd_<n>: password pwd_<n>) and (pwd_<n> user_<n>)
    auth_storage
        .set_password(user_id, &json!({"hash": "hashed_password", "salt": "random_salt"}))
        .await?;
    Ok(())
}
```

`delete_user`, `delete_token` and `delete_password` delete only users, tokens
and passwords; for any other name, such as a type marker, they delete nothing
and return `false`.

## Examples

The examples in [examples/](examples/) use a temporary database. They run on
clink 5.x, and on the in-memory emulator when clink is not installed
(`LINKS_CLIENT_REQUIRE_CLINK=1` makes a missing clink an error):

- `basic_linkdb` - type markers, named instances, a self-loop, updates and cascading deletes
- `ilinks_api` - the flat ILinks API with `ANY` and `NULL`
- `recursive_links` - nested values, sequences and cyclic links
- `menu_storage` - a menu with an item under two parents and a cycle
- `auth_storage` - users, tokens and passwords

```bash
cargo run --example menu_storage
```

## Testing

```bash
cargo test
```

The tests in `tests/` run every scenario on the in-memory clink emulator and,
when clink 5.x is installed, again on clink in temporary databases. Without
clink the clink runs are skipped with a warning; set
`LINKS_CLIENT_REQUIRE_CLINK=1` to fail instead when clink is missing or older
than 5.0, as CI does. CI runs the tests on Linux, macOS and Windows with clink
5.6.0, then runs every example.

## License

Unlicense - see [LICENSE](../LICENSE)

## Publishing to crates.io

This crate is intended for crates.io. The `Rust CI/CD` workflow
(`.github/workflows/rust.yml`) checks the package with
`cargo publish --dry-run --locked` on pull requests without registry credentials.
Both automatic releases (an unreleased version on `main`) and manual version
bumps (dispatch the workflow on `main`) publish to crates.io before creating the
`rust-v<version>` GitHub release. Version `2.0.0` uses name-first references
(see [DATA_MODEL.md](../DATA_MODEL.md)); 1.x used the numeric model.
An existing version on crates.io is skipped, allowing recovery after bootstrap
or a failed GitHub release creation. Registry lookup and upload errors fail the
release rather than being treated as a successful publication.

Release jobs first request a short-lived token with
[`rust-lang/crates-io-auth-action`](https://github.com/rust-lang/crates-io-auth-action)
and `id-token: write`. If OIDC is unavailable, they use the existing
`CARGO_REGISTRY_TOKEN` secret, then `CARGO_TOKEN`. These fallback secrets remain
optional and are not deleted. If all authentication methods are unavailable,
the release fails with setup instructions.

### First release and trusted publisher registration

crates.io requires an initial token-authenticated publish before a crate can
register a trusted publisher. After merging the workflow, run the following
from an authenticated maintainer environment with
[`package-registry-manager`](https://github.com/link-foundation/package-registry-manager)
installed:

```bash
package-registry-manager setup --repository . --registry crates-io --execute
```

The setup tool validates the package, publishes the first version from the
default branch using a short-lived crate-scoped token, registers the trusted
publisher, then revokes and verifies revocation of the bootstrap token. Keep
existing fallback secrets; do not opt into deleting token secrets.

Configure the trusted publisher for:

- GitHub owner: `link-foundation`
- Repository: `links-client`
- Workflow filename: `rust.yml` (in `.github/workflows/`)
- Environment: leave empty (these release jobs do not use an environment)

Subsequent CI releases use OIDC without a stored token. Verify the first release
and publisher in the crate's crates.io settings before considering setup
complete. Registry authentication and publisher registration cannot be verified
by a PR dry run.

To run the workflow regression checks locally:

```bash
python -m pip install PyYAML==6.0.3
python -m unittest discover -s experiments -p 'test_rust_release.py' -v
```

Run these commands from the repository root. The checks cover both release paths,
OIDC permissions, token fallback, publication ordering, and credential-free PR
validation.
