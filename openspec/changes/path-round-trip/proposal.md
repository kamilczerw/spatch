# Proposal

## Why

`spatch diff` can write a patch that `spatch::patch::apply` rejects or, worse, applies to the wrong
place without an error. All of these were reproduced on 0.7.2:

| Input | Path written by `diff` | Result of applying it |
| --- | --- | --- |
| Remove the item with ID `11`, `true` or `1.5` | `/items/[id=11]` | not found |
| Edit the item with ID `a` plus a trailing space, next to an item `a` | `/items/[id=a ]/v` | **edits item `a`** |
| Edit the item with ID `x,type=y`, next to an item with ID `x` and type `y` | `/items/[id=x,type=y]/v` | **edits the other item** |
| Edit the item with ID `TRUE`, after an item with ID `true` (boolean) | `/items/[id=TRUE]/v` | **edits the boolean one** |
| Edit the item with ID `a,b`, `a]b` or an empty string | `/items/[id=a,b]/v` | path doesn't parse |
| Index key field named `$id`, `item.id` or `item id` | `/items/[$id=a]/v` | path doesn't parse |
| Edit key `a/b` of an object that also has `a.b` | `/a/b` | **edits `a.b`** |
| Edit key `a~b` or `a[b` | `/a~b`, `/a[b` | path doesn't parse |
| Edit key `[id=x]` | `/[id=x]` | read as a filter, type mismatch |

There are two causes. `remove` (and so `move`) has its own filter matcher that only knows strings,
and paths are printed without escaping anything.

The README also promises things spatch doesn't do: that semantic paths are compiled down to
RFC 6902, that patches are always valid JSON Patch, and that the CLI can apply a patch.

## What Changes

- One filter matcher, used by every operation.
- Paths follow existing RFCs instead of a new escaping syntax: RFC 6901 for reference tokens, and
  RFC 9535 string literals for filter values that need quoting: `/items/[id='a,b']/v`.
- Paths written by 0.7 keep working, except for IDs that start and end with quotes. `design.md` lists
  every selection that changes.
- **BREAKING** (library): `Segment::Filter` holds a `Filter` instead of a `Vec<(String, String)>`.
- **BREAKING**: `add /foo[bar=baz]` creates a member instead of failing to parse.
- The README says what the patches are and what the CLI can do.

## Capabilities

### New Capabilities
- `path-syntax`: how paths are written and read.
- `filter-matching`: which array item a filter selects.

### Modified Capabilities

## Impact

- `src/path/`, `src/resolve/mod.rs`, `src/patch/remove.rs`, `src/patch/add.rs`, one helper moved out
  of `src/diff/engine.rs`, README.
- New dev-dependency for property tests: `proptest`.
- Patches change only for keys and IDs with special characters. Older versions reject the new forms
  or find nothing; see `design.md`.

## Out of scope

List order. `diff` always appends new keyed items and ignores reordering, so an insert in the middle
or a swap doesn't reproduce the target. See "Known limitation" in `design.md`.
