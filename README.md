# Spatch - JSON Patch with Schema‑Aware Array Paths

A Rust library and CLI that adds optional, schema‑aware paths to JSON Patch (RFC 6902), so
that array elements can be addressed by identity instead of position.

This tool solves a common problem with JSON Patch: array elements are addressed by
index, which makes diffs fragile and patches noisy when arrays are reordered or elements
are inserted/removed. When a JSON Schema is available, this crate allows you to address
array elements by semantic identity (e.g. a key field).

A patch that uses such paths has the format of a JSON Patch, but only spatch can apply it: other
JSON Patch tools don't know what `[id=foo]` means. Without a schema, `spatch diff` writes a patch
that any RFC 6902 tool can apply.

📣 **Design discussion & feedback wanted:**\
[https://github.com/kamilczerw/spatch/discussions/1](https://github.com/kamilczerw/spatch/discussions/1)

## Key Ideas

- **The patch format is RFC 6902, with one extension** -
  Patches use the standard operations and fields. The only addition is that a path segment can be
  a filter such as `[id=foo]`, see [Path syntax](#path-syntax).

- **Semantic paths are optional and schema-enhanced**
  Semantic array paths can be resolved without a schema (as long as the JSON contains
  the referenced key/value), but a JSON Schema is used to generate schema-aware diffs
  (and to disambiguate/validate identity rules when needed). Without a schema, diff
  output is standard index-based JSON Patch.

- **Array elements are addressed by identity, not position**
  Example semantic path:

  ```
  /arr/[id=foo]/bar
  ```

  Given the JSON:

  ```json
  {
    "arr": [{ "id": "foo", "bar": "baz" }]
  }
  ```

## Features

- Generate JSON Patch diffs
  - Pure RFC 6902 (no schema)
  - Schema‑aware diffs using semantic array paths
  - Compact or granular object diffs, depending on whether you want smaller
    patches or review-friendly patches
- Apply patches, with or without semantic paths (library only, `spatch::patch::apply`)
- Read values at a path
  - Standard JSON Pointer
  - Schema‑aware semantic paths
- Usable as both a **library** and a **CLI**

## Install with Nix

Run it without installing:

```sh
nix run github:kamilczerw/spatch -- --help
```

Add it to a devshell:

```nix
{
  inputs.spatch.url = "github:kamilczerw/spatch";

  outputs = { nixpkgs, spatch, ... }: let
    system = "x86_64-linux";
    pkgs = nixpkgs.legacyPackages.${system};
  in {
    devShells.${system}.default = pkgs.mkShell {
      packages = [ spatch.packages.${system}.default ];
    };
  };
}
```

Or use the overlay to get `pkgs.spatch`:

```nix
pkgs = import nixpkgs {
  inherit system;
  overlays = [ spatch.overlays.default ];
};
```

## Usage

There are 2 ways to use this crate - as cli or as a library.

### CLI

#### Query

The query language is a standard JSON Pointer with added support for resolving array
elements by their identity properties. For example, given the following JSON:

```json
{
  "list": [
    { "id": "item-1", "name": "Item 1", "value": 10 },
    { "id": "item-2", "name": "Item 2", "value": 20 }
  ]
}
```

You can query by json pointer:

```bash
cat examples/simple.json | spatch query '/list/0'
```

Or by semantic path:

```bash
cat examples/simple.json | spatch query '/list/[id=item-1]'
```

The 2 above commands will output the same result:

```json
{ "id": "item-1", "name": "Item 1", "value": 10 }
```

You can also read the leaf value directly:

```bash
cat examples/simple.json | spatch query '/list/[id=item-1]/value'
```

#### Diff

The `diff` command generates a JSON Patch between 2 JSON documents.
It operates in 2 modes - pure RFC 6902 mode (index-based array addressing),
or schema-aware mode (semantic array addressing).

By default, `spatch diff` operates in pure RFC 6902 mode:

```bash
spatch diff examples/simple.json examples/simple-new.json
```

Will output a standard JSON Patch with index-based array paths.

```json
[
  {
    "op": "replace",
    "path": "/list/1",
    "value": {
      "id": "item-2",
      "name": "Item Two",
      "value": 200
    }
  },
  {
    "op": "add",
    "path": "/list/-",
    "value": {
      "id": "item-4",
      "name": "Item 4",
      "value": 40
    }
  }
]
```

To use the schema-aware mode, provide a JSON Schema with identity definitions

```bash
spatch diff --schema examples/simple.schema.json examples/simple.json examples/simple-new.json
```

Will produce a JSON Patch with semantic array paths:

```json
[
  {
    "op": "add",
    "path": "/list/-",
    "value": {
      "id": "item-4",
      "name": "Item 4",
      "value": 40
    }
  },
  {
    "op": "replace",
    "path": "/list/[id=item-2]/name",
    "value": "Item Two"
  },
  {
    "op": "replace",
    "path": "/list/[id=item-2]/value",
    "value": 200
  }
]
```

By default the diff is `compact`: when it serialises smaller, an object change collapses into a
whole-object `replace`, as in the first example. Changes below a semantic path never collapse. Use `--granularity granular` to keep per-field operations instead:

```bash
spatch diff --granularity granular examples/simple.json examples/simple-new.json
```

```json
[
  {
    "op": "replace",
    "path": "/list/1/name",
    "value": "Item Two"
  },
  {
    "op": "replace",
    "path": "/list/1/value",
    "value": 200
  },
  {
    "op": "add",
    "path": "/list/-",
    "value": {
      "id": "item-4",
      "name": "Item 4",
      "value": 40
    }
  }
]
```

If the diff fails, every error is printed to stderr, one per line, prefixed with `left:` or
`right:` for the input it was found in, and the exit code is `1`:

```
left: Item /notifications/0 is missing index key 'id'
right: Item /notifications/0 is missing index key 'id'
```

> [!IMPORTANT]
>
> To let spatch know which property to use as identity key for array elements, you
> **MUST** provide a JSON Schema that defines the array with `x-spatch-indexKey: "{identity-property-name}"`.
> Otherwise, spatch will fall back to index-based addressing.

Schema-aware diffing also follows local JSON Schema `$ref`s while walking
`properties` and `items`. This means each nested array can define its own
`x-spatch-indexKey`, even when item schemas are shared through `$defs`:

```json
{
  "properties": {
    "tracks": {
      "type": "array",
      "x-spatch-indexKey": "id",
      "items": { "$ref": "#/$defs/track" }
    }
  },
  "$defs": {
    "track": {
      "type": "object",
      "properties": {
        "levels": {
          "type": "array",
          "x-spatch-indexKey": "id",
          "items": { "$ref": "#/$defs/level" }
        }
      }
    },
    "level": {
      "type": "object",
      "properties": {
        "xp": {}
      }
    }
  }
}
```

For data like `{ "tracks": [{ "id": "free", "levels": [{ "id": 1, "xp": 100 }] }] }`, numeric identity
values are emitted directly in semantic paths, for example:

    /tracks/[id=free]/levels/[id=1]/xp

`x-spatch-indexKey` values may be strings, numbers, or booleans, producing filters such as
`[id=item-2]`, `[id=1]`, or `[enabled=true]`. Object, array, and `null` identity
values are rejected because they cannot be represented safely in a semantic path.

#### Composite keys

When an item is identified by several fields together, list them in an array:
`"x-spatch-indexKey": ["region", "code"]`. Items match only when every listed field is equal,
and paths carry one pair per field, in the schema's order:

    /items/[region=eu,code=a1]/qty

An empty array, or one with non-string entries, is an invalid declaration and is reported as a
diff error. Errors for composite keys name the field at fault.

### List order

A keyed array is treated as a set. New items are appended with `add /list/-`, and a different order
alone gives an empty patch. After applying the patch, the array has the right items, but not
necessarily in the order of the target document.

### Path syntax

A path is a [JSON Pointer](https://www.rfc-editor.org/rfc/rfc6901), so `~` and `/` inside a key are
written `~0` and `~1`. In addition, a segment that is applied to an array can be a filter:

| Path | Selects |
| --- | --- |
| `/items/[id=q13]` | the item whose `id` is `q13`, or the number or boolean with that text |
| `/items/[region=eu,code=a1]` | the item that matches both fields |
| `/items/[id='a,b']` | the item whose `id` is the string `a,b` |
| `/items/[id='11']` | the item whose `id` is the string `11`, never the number |
| `/items/['item id'=a]` | the item whose `item id` is `a` |
| `/items/[id='a~1b']` | the item whose `id` is `a/b` |

`spatch diff` quotes a value when it is empty, has whitespace at either end, contains `,`, `]`, `/` or
`~`, or starts with a quote. It quotes a field name unless that consists of letters, digits, `_` and
`-`. Quoted text follows the string literals of [JSONPath](https://www.rfc-editor.org/rfc/rfc9535#section-2.3.1.1):
single or double quotes, with backslash escapes.

An unquoted value also matches loosely if no item has exactly that text: `[id=TRUE]` finds the boolean
`true`, and `[id=a~1b]` finds the string `a~1b`, as in version 0.7. A quoted value never does.

If several items match, the first one is selected. On an object, a segment in brackets is an ordinary
key.

### Library

Spatch is designed to be pleasant to use directly from Rust. The `diff` API takes
`DiffOptions`, so you can choose the patch shape that fits your product:

- use **compact** diffs when patches are stored, sent over the wire, or optimized
  for size;
- use **granular** diffs when patches will be reviewed by humans, shown in a UI,
  or used as audit-log entries;
- add a schema when arrays have stable identities and you want paths that survive
  inserts, removals, and reordering.

#### Stable array diffs with schema-aware paths

With a schema, array elements can be addressed by identity instead of by index.
That means the patch below points at `u-2` even though the array order changed.

```rust
use serde_json::json;
use spatch::diff::{diff, DiffOptions};

let schema = json!({
    "properties": {
        "users": {
            "x-spatch-indexKey": "id",
            "items": {
                "properties": {
                    "name": {}
                }
            }
        }
    }
});

let before = json!({
    "users": [
        {"id": "u-1", "name": "Ada"},
        {"id": "u-2", "name": "Grace"}
    ]
});

let after = json!({
    "users": [
        {"id": "u-2", "name": "Grace Hopper"},
        {"id": "u-1", "name": "Ada"}
    ]
});

let patch = diff(
    &before,
    &after,
    DiffOptions::new().with_schema(&schema).granular(),
)?;
```

The generated patch is stable and easy to understand:

```json
[
  {
    "op": "replace",
    "path": "/users/[id=u-2]/name",
    "value": "Grace Hopper"
  }
]
```

#### Nested `$ref` schemas and scalar identity values

Schema-aware diffs resolve local JSON Schema references such as
`{ "$ref": "#/$defs/track" }` while traversing schemas. This allows semantic
paths to continue through nested arrays:

```rust
use serde_json::json;
use spatch::diff::{diff, DiffOptions};

let schema = json!({
    "properties": {
        "tracks": {
            "x-spatch-indexKey": "id",
            "items": { "$ref": "#/$defs/track" }
        }
    },
    "$defs": {
        "track": {
            "properties": {
                "levels": {
                    "x-spatch-indexKey": "id",
                    "items": { "$ref": "#/$defs/level" }
                }
            }
        },
        "level": {
            "properties": {
                "rewards": {
                    "x-spatch-indexKey": "id",
                    "items": { "$ref": "#/$defs/reward" }
                }
            }
        },
        "reward": { "properties": { "amount": {} } }
    }
});

let before = json!({"tracks": [{"id": "free", "levels": [{
    "id": 1,
    "xp": 100,
    "rewards": [{"id": "reward-1", "amount": 100}]
}]}]});

let after = json!({"tracks": [{"id": "free", "levels": [{
    "id": 1,
    "xp": 150,
    "rewards": [{"id": "reward-1", "amount": 250}]
}]}]});

let patch = diff(
    &before,
    &after,
    DiffOptions::new().with_schema(&schema).granular(),
)?;
```

Example paths from that patch include a numeric level identity and a nested reward
identity:

```text
/tracks/[id=free]/levels/[id=1]/xp
/tracks/[id=free]/levels/[id=1]/rewards/[id=reward-1]/amount
```

The value of the property named by `x-spatch-indexKey` may be a string, number, or boolean.
Object, array, and `null` values are rejected and reported as diff errors instead
of being encoded into semantic path filters.

#### Choose compact or granular object diffs

`DiffOptions::new()` defaults to compact mode. Compact mode keeps patches small
and may replace a parent object when that is shorter than many nested operations.
When schema-aware diffing produces semantic paths, compact mode keeps those
semantic operations instead of collapsing them away, so identity filters such as
`[id=item-2]` or `[id=1]` remain visible in the patch.

```rust
use serde_json::json;
use spatch::diff::{diff, DiffOptions};

let before = json!({
    "settings": {
        "theme": "light",
        "language": "en",
        "notifications": true
    }
});

let after = json!({
    "settings": {
        "theme": "dark",
        "language": "pl",
        "notifications": false
    }
});

let compact_patch = diff(&before, &after, DiffOptions::new().compact())?;
```

When you care about readability, choose granular mode. Spatch keeps walking into
objects and emits the specific fields that changed:

```rust
let granular_patch = diff(&before, &after, DiffOptions::new().granular())?;
```

Example granular output:

```json
[
  { "op": "replace", "path": "/settings/language", "value": "pl" },
  { "op": "replace", "path": "/settings/notifications", "value": false },
  { "op": "replace", "path": "/settings/theme", "value": "dark" }
]
```

Both modes use the same operations and paths. You can pick the representation
that is best for your users without changing the patch format your system stores
or transmits.

## Why This Exists

JSON Patch is a solid standard, but **index‑based array addressing is brittle**:

- Reordering arrays produces large, noisy diffs
- Insertions shift indices and invalidate patches
- Logical identity is lost

This crate keeps the operations of JSON Patch, and uses JSON Schema to recover **semantic
identity** for array elements, producing patches that are:

- More stable
- Easier to review
- Safer to apply
