# Links Client - Python Implementation

Python client library for [link-cli](https://github.com/link-foundation/link-cli) — implementation of Links Theory database.

## Installation

### Prerequisites

Install link-cli 5.x (it runs on .NET 10):

```bash
dotnet tool install --global clink
```

clink 2.x rewrites names that contain digits, so the client and its tests need
clink 5.0 or later; CI uses 5.6.0. Python 3.11 or later is required.

### Package Installation

```bash
cd python
pip install -e .
```

## Data model

References are **names** (`"home"`, `"user_42"`) or **addresses** (integers
that clink assigned to anonymous links); the name `"1"` and the address `1`
are different references. clink output is parsed with
[links-notation](https://github.com/link-foundation/links-notation). Type
markers such as `menu-item` and `user` are data in
[`links_client/types.lino`](links_client/types.lino), loaded into the database
before the services write; pass `types_path=` to use another file. Self-loops
and cycles are legal data, and every traversal follows each link once.

See [DATA_MODEL.md](../DATA_MODEL.md) for the full model and the clink
behaviour the client relies on.

## Usage

### Basic Usage

```python
from links_client import LinkDBService, format_link

db = LinkDBService("/path/to/database.links")

db.ensure_types()                        # (type: type type) (menu-item: type menu-item) ...
db.create_instance("menu-item", "home")  # {'id': 'home', 'source': 'menu-item', 'target': 'home'}
db.create_instance("menu-item", "about")
link = db.create_link("about", "home")   # {'id': 9, 'source': 'about', 'target': 'home'}
db.create_link("home", "home")           # a self-loop is fine

print([format_link(link) for link in db.find_links(target="home")])
db.update_link(link["id"], "home", "about")

# Deleting a link also deletes every link that refers to it
db.delete_link("home")
```

`create_named_link(name, source, target)` creates `(name: source target)` and
`create_links([...])` creates several links in one clink call, so names
defined in the batch may refer to each other. Requests that clink would turn
into a silent rename or merge (a second name for an existing pair, an address
that does not exist) are refused with `ValueError`.

### ILinks and RecursiveLinks

```python
from links_client import ILinks, RecursiveLinks

links = ILinks("/path/to/database.links")
constants = links.get_constants()        # ANY is the variable "$any", NULL is address 0
links.create(["alice", "alice", "alice"])
links.create(["bob", "bob", "bob"])
address = links.create(["alice", "bob"])
links.count(["alice", constants.ANY])    # 2

recursive = RecursiveLinks("/path/to/database.links")
recursive.create_from_nested_dict({"colors": ["red", "green", "blue"]})
recursive.read_sequence("colors")        # ['red', 'green', 'blue']
recursive.read_as_nested("colors")       # ['red', 'green', 'blue']
```

Lists with two elements become doublets; longer lists become explicit
sequences `(colors: sequence colors)`, `(colors.1: colors red)`,
`(colors.2: colors.1 green)`, `(colors.3: colors.2 blue)`.

### Menu Storage

```python
from links_client import MenuStorageService

menu_storage = MenuStorageService(db_path="/path/to/menu.links",
                                  data_dir="/path/to/menu-items")

menu = [
    {
        "label": "Dashboard",
        "icon": "pi pi-home",
        "to": "/dashboard",
        "items": [
            {"label": "Analytics", "to": "/dashboard/analytics"}
        ]
    }
]

dashboard, = menu_storage.store_menu_structure(menu)  # ['menu-item-…']
retrieved_menu = menu_storage.get_menu_structure()
```

Each item is `(menu-item-<hash>: menu-item menu-item-<hash>)` with its fields
in `<data_dir>/<name>.json`, and `(child parent)` places it under a parent. An
item may have several parents or be part of a cycle: `get_menu_structure()`
lists a repeated item with `_ref: True` and does not expand it again, and
`delete_menu_item()` removes everything below an item once.

### Authentication Storage

```python
from links_client import AuthStorageService

auth_storage = AuthStorageService(data_dir="/path/to/auth-data")

# Create user: (user_<n>: user user_<n>)
user = auth_storage.create_user({
    "username": "alice",
    "email": "alice@example.com"
})

# Set password: (pwd_<n>: password pwd_<n>) and (pwd_<n> user_<n>)
auth_storage.set_password(user["userId"], {
    "hash": "hashed_password",
    "salt": "random_salt"
})
```

## Examples

The examples in [examples/](examples/) use a temporary database and need clink:

- `basic_linkdb_example.py` - type markers, named instances, a self-loop, updates and cascading deletes
- `ilinks_api_example.py` - the flat ILinks API with `ANY` and `NULL`
- `recursive_links_example.py` - nested values, sequences and cyclic links
- `menu_storage_example.py` - a menu with an item under two parents and a cycle
- `auth_storage_example.py` - users, tokens and passwords

## Testing

Install test dependencies and run unit tests without .NET or clink:

```bash
pip install -e ".[dev]"
pytest
```

Unit tests run against an in-memory emulator of clink 5.x
(`tests/fake_clink.py`) and reject unmocked subprocess calls. Tests marked
`integration` run the same scenarios against a real clink in temporary
databases; they are excluded by default and skipped when clink 5.x is not
installed:

```bash
pytest -m integration
```

To run both groups: `pytest -m ""`. Set `LINKS_CLIENT_REQUIRE_CLINK=1` to fail
instead of skipping when clink is missing or older than 5.0, as CI does. CI
runs unit tests before installing clink, then runs every integration test with
clink 5.6.0.

## PyPI releases

The `Python CI/CD` workflow tests and builds the package on pull requests. It also
installs the wheel into a fresh environment and checks every public import.
Version 2.0.0 (name-first references, see DATA_MODEL.md) is the next release after the
existing PyPI 1.0.0 bootstrap upload.

All release jobs use `pypa/gh-action-pypi-publish` with `id-token: write`, without
a PyPI password or API token. On `main`, pushing a new package version triggers
auto-release; a manual dispatch bumps the version and publishes it.

For an intentional release from a selected ref, dispatch with `publish_current`
enabled. This publishes the existing version from the tested build artifacts,
without changing any branch, and creates a release tag at the tested commit.
Choose a version that is not already on PyPI. The normal manual version-bump
job is disabled in this mode. This also allows verification of OIDC before merge.

The PyPI project owner must attach this trusted publisher at
https://pypi.org/manage/project/links-client/settings/publishing/:

- Owner: `link-foundation`
- Repository: `links-client`
- Workflow: `python.yml`
- Environment: leave empty (the release jobs do not declare one)

If publishing reports `invalid-pending-publisher: valid token, but project already
exists`, the publisher is still registered for creation of a new project. Since
`links-client` already exists, its owner must add the publisher on the existing
project's publishing settings page above. A pending publisher alone cannot
authorize uploads to that project. After attachment, repeat a dispatch with
`publish_current` enabled to publish the prepared version.

See [PyPI's publisher setup instructions](https://docs.pypi.org/trusted-publishers/adding-a-publisher/).
Confirm attachment by inspecting that settings page and a successful `Publish to
PyPI` step using OIDC. A passing test/build job or a manually uploaded package
does not establish that trusted publishing works. PyPI file provenance provides
public evidence for releases uploaded with attestations.

## License

The Unlicense

## Links

- Source repository: https://github.com/link-foundation/links-client
- link-cli: https://github.com/link-foundation/link-cli
