# links-client

Client library for [link-cli](https://github.com/link-foundation/link-cli)
(`clink`), a database based on Links Theory.

Available in **JavaScript**, **Python** and **Rust**.

## Language Implementations

- **[JavaScript/Node.js](js/)**: see [js/README.md](js/README.md)
- **[Python](python/)**: see [python/README.md](python/README.md)
- **[Rust](rust/)**: see [rust/README.md](rust/README.md)

All three store data the same way, so a database written by one client can be
read by the others. The model is described in [DATA_MODEL.md](DATA_MODEL.md):
references are names first, type markers such as `menu-item` and `user` are
links loaded from a `types.lino` file, and no number carries a type meaning.

## Quick Start

### Prerequisites

The clients need clink 5.x (CI uses 5.6.0, which runs on .NET 10):

```bash
dotnet tool install --global clink
```

### JavaScript/Node.js

```bash
cd js
npm install
```

```javascript
import { LinkDBService } from '@link-foundation/links-client';

const db = new LinkDBService('/path/to/database.links');

// Load the type markers (type, menu-item, user, ...) once per database
await db.ensureTypes();

// Named instances: (home: menu-item home), (about: menu-item about)
await db.createInstance('menu-item', 'home');
await db.createInstance('menu-item', 'about');

// An anonymous link between two names; clink assigns the address
const link = await db.createLink('about', 'home');
console.log(link); // { id: 9, source: 'about', target: 'home' }

// Find links by source and/or target
const children = await db.findLinks({ target: 'home' });

// Delete by name or address; links that refer to `home` are deleted too
await db.deleteLink('home');
```

### Python

```bash
cd python
pip install -e .
```

```python
from links_client import LinkDBService

db = LinkDBService('/path/to/database.links')

db.ensure_types()
db.create_instance('menu-item', 'home')
db.create_instance('menu-item', 'about')

link = db.create_link('about', 'home')
print(link)  # {'id': 9, 'source': 'about', 'target': 'home'}

children = db.find_links(target='home')

db.delete_link('home')
```

### Rust

```toml
[dependencies]
links-client = "2.0.0"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use links_client::{LinkDBService, LinkFilter};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db = LinkDBService::new(Some("/path/to/database.links".into()));

    // Load the type markers (type, menu-item, user, ...) once per database
    db.ensure_types(false).await?;

    // Named instances: (home: menu-item home), (about: menu-item about)
    db.create_instance("menu-item", "home").await?;
    db.create_instance("menu-item", "about").await?;

    // An anonymous link between two names; clink assigns the address
    let link = db.create_link("about", "home").await?;
    println!("{link}"); // (9: about home)

    // Find links by source and/or target
    let filter = LinkFilter { target: Some("home".into()), ..LinkFilter::default() };
    for found in db.find_links(&filter).await? {
        println!("{found}");
    }

    // Delete by name or address; links that refer to `home` are deleted too
    db.delete_link("home").await?;
    Ok(())
}
```

## Features

Each implementation provides:

- **LinkDBService**: create, read, update and delete links by name or address
- **MenuStorageService**: store menus as graphs (several parents and cycles are allowed)
- **AuthStorageService**: store users, tokens and passwords
- **ILinks**: flat API (`count`, `each`, `create`, `update`, `delete`) with the
  `Any` variable and the `Null` address
- **RecursiveLinks**: convert nested arrays and objects to links, sequences and
  links notation

## Repository Structure

```
links-client/
├── js/                # JavaScript/Node.js implementation
│   ├── src/           # Source code (types.lino holds the type markers)
│   ├── examples/      # Usage examples
│   ├── tests/         # Test suite
│   ├── docs/          # Documentation
│   └── package.json
├── python/            # Python implementation
│   ├── links_client/  # Package source code
│   ├── examples/      # Usage examples
│   ├── tests/         # Test suite
│   └── pyproject.toml
├── rust/              # Rust implementation
│   ├── src/           # Crate source code
│   ├── examples/      # Usage examples
│   ├── tests/         # Test suite
│   └── Cargo.toml
├── DATA_MODEL.md      # How data is stored in clink
├── UNIVERSAL_API.md   # ILinks and RecursiveLinks APIs
├── README.md          # This file
└── LICENSE            # The Unlicense
```

## Documentation

- Data model and clink behaviour: [DATA_MODEL.md](DATA_MODEL.md)
- ILinks and RecursiveLinks: [UNIVERSAL_API.md](UNIVERSAL_API.md)
- JavaScript: [js/README.md](js/README.md) and [js/docs/](js/docs/)
- Python: [python/README.md](python/README.md)
- Rust: [rust/README.md](rust/README.md)

## Examples

- JavaScript: [js/examples/](js/examples/)
- Python: [python/examples/](python/examples/)
- Rust: [rust/examples/](rust/examples/)

## Tests

Each client runs its tests on an in-memory emulator of clink 5.x. The tests
that talk to clink run only when clink 5.x is installed; otherwise they are
skipped with a warning. Set `LINKS_CLIENT_REQUIRE_CLINK=1` (as CI does) to make
a missing or older clink fail the run.

```bash
cd js && npm test
cd python && pytest && pytest -m integration
cd rust && cargo test
```

## License

The Unlicense

## Links

- Repository: https://github.com/link-foundation/links-client
- link-cli: https://github.com/link-foundation/link-cli
- Links Notation: https://github.com/link-foundation/links-notation
