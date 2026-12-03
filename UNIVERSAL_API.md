# Universal Recursive API Documentation

This document describes the two generic APIs of links-client: `ILinks`, modelled
on the [Platform.Data ILinks interface](https://github.com/linksplatform/Data/blob/main/csharp/Platform.Data/ILinks.cs),
and `RecursiveLinks`, which stores nested arrays and objects. The examples are
in JavaScript and Python. The Rust crate has both APIs as well; see
[rust/README.md](rust/README.md).

## Overview

1. **ILinks (flat API)**: `count`, `each`, `create`, `update` and `delete`,
   one link at a time
2. **RecursiveLinks (recursive API)**: converts nested arrays and objects to
   links, sequences and links notation, and back

Both store data in [clink](https://github.com/link-foundation/link-cli) 5.x as
described in [DATA_MODEL.md](DATA_MODEL.md).

## References

A link is a doublet `(id: source target)`. Each part is a reference:

- a **name** (string), such as `alice` or `colors`
- an **address** (positive integer) that clink assigns to an anonymous link

The name `'1'` and the address `1` are different references. Names that start
with `$` cannot be stored, because clink reads them as variables.

## Constants

| JavaScript | Python | Value | Meaning |
| --- | --- | --- | --- |
| `Null` | `LinkConstants.NULL` | `0` | No link. clink never stores it, so a restriction that contains it matches nothing. |
| `Any` | `LinkConstants.ANY` | `'$any'` | A variable that matches any reference. Every string that starts with `$` is a variable. |
| `Continue` | `LinkConstants.CONTINUE` | | Returned by an `each` handler to go on |
| `Break` | `LinkConstants.BREAK` | | Returned by an `each` handler to stop |

```javascript
// JavaScript
const { Null, Any, Continue, Break } = links.getConstants();
```

```python
# Python
from links_client import LinkConstants
```

## ILinks - Flat API

```javascript
// JavaScript
import { ILinks } from '@link-foundation/links-client';

const links = new ILinks('/path/to/my.links');
```

```python
# Python
from links_client import ILinks

links = ILinks('/path/to/my.links')
```

The constructor takes the database path and the `LinkDBService` options. Pass
`{ linkDB }` (JavaScript) or `link_db=` (Python) to use an existing
`LinkDBService`.

### Restrictions

A restriction selects links:

- `[id]`: the link with this name or address
- `[source, target]`: links with this source and target
- `[id, source, target]`: all three

Each element is a reference or a variable such as `Any`. `null` (`None`) or an
empty array selects every link. Values are compared exactly.

### Core Methods

The examples below run in order on an empty database.

#### `create(substitution, handler = null)`

Creates a link and returns its name or address.

- `[source, target]`: an anonymous link; clink assigns the address.
- `[id, source, target]`: a named link `(id: source target)` when `id` is a
  name. `Any`, `Null` or `null` as the id means an anonymous link. An address
  cannot be given as the id, because clink assigns addresses itself.

Doublets are unique, so an anonymous create of a pair that already exists
returns the existing link. A named create returns the existing link if it is
already stored with the same pair, and throws if the name is used with another
pair or the pair belongs to another link. The handler is called with
`{ before: null, after: link }`.

```javascript
// JavaScript
await links.create(['alice', 'alice', 'alice']);  // 'alice', the point (alice: alice alice)
await links.create(['bob', 'bob', 'bob']);        // 'bob'
const knows = await links.create(['alice', 'bob']); // 3, the link (3: alice bob)
```

```python
# Python
links.create(['alice', 'alice', 'alice'])  # 'alice'
links.create(['bob', 'bob', 'bob'])        # 'bob'
knows = links.create(['alice', 'bob'])     # 3
```

#### `count(restriction = null)`

Returns the number of links matching the restriction.

```javascript
// JavaScript
await links.count();                // 3
await links.count(['alice', Any]);  // 2: (alice: alice alice) and (3: alice bob)
await links.count([knows]);         // 1
await links.count([Null]);          // 0
```

```python
# Python
links.count()                                # 3
links.count(['alice', LinkConstants.ANY])    # 2
links.count([LinkConstants.NULL])            # 0
```

#### `each(restriction = null, handler = null)`

Calls the handler with each matching link. The handler returns `Continue` or
`Break`. Returns `Continue` if every link was visited, `Break` if the handler
stopped.

```javascript
// JavaScript
await links.each([Any, 'bob'], (link) => {
  console.log(link);
  // { id: 'bob', source: 'bob', target: 'bob' }
  // { id: 3, source: 'alice', target: 'bob' }
  return Continue;
});
```

```python
# Python
def handler(link):
    print(link)
    return LinkConstants.CONTINUE

links.each([LinkConstants.ANY, 'bob'], handler)
```

#### `update(restriction, substitution, handler = null)`

Updates the **first** link that matches the restriction and returns its name
or address. The substitution is `[source, target]` or `[id, source, target]`.
An update keeps the id, so the id in the substitution must be `Any`, `Null` or
the same id. The handler is called with `{ before, after }`.

If another link already has the new pair, clink merges the two links and the
surviving link is returned.

```javascript
// JavaScript
await links.update([knows], ['bob', 'alice'], ({ before, after }) => {
  // before: { id: 3, source: 'alice', target: 'bob' }
  // after:  { id: 3, source: 'bob', target: 'alice' }
});
await links.update([knows, Any, Any], [Any, 'alice', 'bob']); // 3
```

```python
# Python
links.update([knows], ['bob', 'alice'])                                   # 3
links.update([knows, LinkConstants.ANY, LinkConstants.ANY],
             [LinkConstants.ANY, 'alice', 'bob'])                         # 3
```

#### `delete(restriction, handler = null)`

Deletes the **first** link that matches the restriction and returns its name
or address. clink also deletes every link that refers to it. The handler is
called with `{ before: link, after: null }`.

```javascript
// JavaScript
await links.delete([knows]); // 3
```

```python
# Python
links.delete([knows])  # 3
```

Without a restriction, `update` and `delete` throw
`Restriction required for update` (or `delete`). When nothing matches, they
throw `No links found matching restriction`.

## RecursiveLinks - Recursive API

```javascript
// JavaScript
import { RecursiveLinks } from '@link-foundation/links-client';

const recursiveLinks = new RecursiveLinks('/path/to/nested.links');
```

```python
# Python
from links_client import RecursiveLinks

recursive_links = RecursiveLinks('/path/to/nested.links')
```

### How Nested Data Is Stored

- Numbers are addresses and strings are names. An address must already exist;
  a missing name is created as a point, such as `(red: red red)`.
- An array with two elements is a doublet `(source target)`.
- Any other array is a **sequence**. Object keys name the links.

A sequence is an instance of the `sequence` type marker, with one named link
per element, each pointing at the previous one:

```
(colors: sequence colors)    the sequence
(colors.1: colors red)       element 1
(colors.2: colors.1 green)   element 2 follows element 1
(colors.3: colors.2 blue)    element 3 follows element 2
```

A sequence without a key gets a name derived from its content, such as
`seq-128966d2812f`. links-client 1.x stored longer arrays as chains of
anonymous doublets; that form is no longer written or read.

### Core Methods

The examples below run in order on an empty database.

#### `createFromNestedArray(nestedArray)` / `create_from_nested_list(nested_list)`

Stores each item of the array (each must be an array with at least two
elements) and returns their references: addresses for doublets, names for
sequences.

```javascript
// JavaScript
await recursiveLinks.createFromNestedArray([['red', 'green'], ['green', 'blue']]);
// [3, 5]
```

```python
# Python
recursive_links.create_from_nested_list([['red', 'green'], ['green', 'blue']])
# [3, 5]
```

#### `createFromNestedObject(nestedObject)` / `create_from_nested_dict(nested_dict)`

Stores each entry as a link named after its key and returns a map from the
keys to the created names. A nested object inside an array adds one element
per entry.

```javascript
// JavaScript
await recursiveLinks.createFromNestedObject({
  colors: ['red', 'green', 'blue'],  // sequence colors
  pair: ['red', 'blue']              // doublet (pair: red blue)
});
// { colors: 'colors', pair: 'pair' }

await recursiveLinks.createFromNestedObject({
  palette: ['black', { warm: ['red', 'orange'] }, 'white']
});
// { warm: 'warm', palette: 'palette' }
```

```python
# Python
recursive_links.create_from_nested_dict({
    'colors': ['red', 'green', 'blue'],
    'pair': ['red', 'blue'],
})
# {'colors': 'colors', 'pair': 'pair'}
```

#### `createSequence(elements, name = null)` / `create_sequence(elements, name=None)`

Stores the references as a sequence and returns its name. Storing the same
sequence again is a no-op; a name that already holds other elements is an
error, and so is an empty array.

```javascript
// JavaScript
await recursiveLinks.createSequence(['red', 'white', 'blue'], 'flag'); // 'flag'
```

```python
# Python
recursive_links.create_sequence(['red', 'white', 'blue'], 'flag')  # 'flag'
```

#### `readSequence(name)` / `read_sequence(name)`

Returns the elements of a sequence, or `null` (`None`) if the name is not a
sequence.

```javascript
// JavaScript
await recursiveLinks.readSequence('colors'); // ['red', 'green', 'blue']
await recursiveLinks.readSequence('pair');   // null
```

```python
# Python
recursive_links.read_sequence('colors')  # ['red', 'green', 'blue']
```

#### `readAsNested(reference)` / `read_as_nested(reference)`

Expands a reference: a sequence becomes the array of its elements, a doublet
`[source, target]`, and a point or an unknown reference stays a reference.
Each link is expanded once: a reference that occurs inside its own expansion
(a cycle) is returned as the reference itself, and any other repeat is the
same value as its first expansion, so shared structure is read in linear time.

```javascript
// JavaScript
await recursiveLinks.readAsNested('colors');  // ['red', 'green', 'blue']
await recursiveLinks.readAsNested('pair');    // ['red', 'blue']
await recursiveLinks.readAsNested('palette'); // ['black', ['red', 'orange'], 'white']
await recursiveLinks.readAsNested('red');     // 'red'
```

```python
# Python
recursive_links.read_as_nested('palette')  # ['black', ['red', 'orange'], 'white']
```

#### `readAsNestedArray(restriction)` / `read_as_nested_list(restriction)`

Returns `[source, target]` for every link that matches an ILinks restriction.

```javascript
// JavaScript
const { Any } = recursiveLinks.getLinks().getConstants();
await recursiveLinks.readAsNestedArray(['red', Any]);
// [['red', 'red'], ['red', 'green'], ['red', 'blue'], ['red', 'orange']]
```

```python
# Python
recursive_links.read_as_nested_list(['red', LinkConstants.ANY])
# [['red', 'red'], ['red', 'green'], ['red', 'blue'], ['red', 'orange']]
```

#### `toLinksNotation(input)` / `to_links_notation(input_data)`

Converts nested arrays or objects to a links notation string without touching
the database. Names made only of digits are quoted so they are not read back
as addresses.

```javascript
// JavaScript
recursiveLinks.toLinksNotation([['a', 'b'], ['c', 'd']]);
// "((a b) (c d))"
recursiveLinks.toLinksNotation([[1, 2], [3, 4]]);
// "((1 2) (3 4))"    (addresses)
recursiveLinks.toLinksNotation({ colors: ['red', 'green', 'blue'] });
// "((colors: red green blue))"
recursiveLinks.toLinksNotation({ '1': [1, { '2': [5, 6] }, 3, 4] });
// "(('1': 1 ('2': 5 6) 3 4))"
```

```python
# Python
recursive_links.to_links_notation({'colors': ['red', 'green', 'blue']})
# "((colors: red green blue))"
recursive_links.to_links_notation({'1': [1, {'2': [5, 6]}, 3, 4]})
# "(('1': 1 ('2': 5 6) 3 4))"
```

#### `parseLinksNotation(notation)` / `parse_links_notation(notation)`

Parses a links notation string. Unquoted digits become addresses (numbers);
everything else becomes a name (string).

```javascript
// JavaScript
recursiveLinks.parseLinksNotation('((1 2) (3 4))');
// [[1, 2], [3, 4]]
recursiveLinks.parseLinksNotation('((colors: red green blue))');
// [{ colors: ['red', 'green', 'blue'] }]
recursiveLinks.parseLinksNotation("(('1': 1 ('2': 5 6) 3 4))");
// [{ '1': [1, { '2': [5, 6] }, 3, 4] }]
```

```python
# Python
recursive_links.parse_links_notation("(('1': 1 ('2': 5 6) 3 4))")
# [{'1': [1, {'2': [5, 6]}, 3, 4]}]
```

## Integration

`RecursiveLinks` stores its data through an `ILinks` instance on the same
database:

```javascript
// JavaScript
const ilinks = recursiveLinks.getLinks();
const count = await ilinks.count(); // includes the links created above
```

```python
# Python
ilinks = recursive_links.get_links()
count = ilinks.count()  # includes the links created above
```

Storing a sequence also writes the type markers (from `js/src/types.lino` or
`python/links_client/types.lino`; the `sequence` marker is needed), so the
count includes them.

## Testing

```bash
# JavaScript
cd js
npm test

# Python
cd python
pytest                   # tests that do not need clink
pytest -m integration    # tests that need clink 5.x
```

Tests that need clink are skipped with a warning when it is not installed.
`LINKS_CLIENT_REQUIRE_CLINK=1` makes a missing or older clink fail the run.

## Examples

- `js/examples/ilinks-api-example.js`: ILinks
- `js/examples/recursive-links-example.js`: RecursiveLinks
- `python/examples/ilinks_api_example.py`: ILinks
- `python/examples/recursive_links_example.py`: RecursiveLinks

## Compatibility

The method names and the restriction forms follow the
[Platform.Data ILinks interface](https://github.com/linksplatform/Data/blob/main/csharp/Platform.Data/ILinks.cs).
Unlike Platform.Data, `Any` is the variable `$any` rather than `0`, and
references can be names.

## References

- [Platform.Data ILinks.cs](https://github.com/linksplatform/Data/blob/main/csharp/Platform.Data/ILinks.cs): C# reference interface
- [Links Notation](https://github.com/link-foundation/links-notation)
- [DATA_MODEL.md](DATA_MODEL.md)
