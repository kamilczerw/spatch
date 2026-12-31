# Design

## Decisions to confirm

Unless noted, each one takes the option that keeps existing paths working.

1. **Quoted filter values match strings with exactly that content, and nothing else.** `[id='11']`
   selects `"11"`, never the number. This breaks 0.7 patches for IDs that themselves start and end
   with quotes, such as `'a'`: they no longer apply. Reading them the old way as a second attempt
   could change the wrong item, and an error is better than that.
2. **`diff` quotes every value with `/` or `~`**: `[id='a~1b']` for `a/b`. The unquoted form is
   ambiguous, because 0.7 wrote `[id=a~1b]` for the ID `a~1b`.
3. **`~0` and `~1` are decoded inside filters too.** In an unquoted value, the literal reading of 0.7
   stays as a fallback. An unescaped `/`, or a `~` not followed by `0` or `1`, is still accepted
   there.
4. **Unquoted values match any scalar with the same text**, so `[id=11]` selects `11` or `"11"`. In
   RFC 9535 an unquoted 11 is only a number, but `diff` has always written string IDs unquoted.
5. **On an object, a token in brackets is a member name**, as RFC 6901 requires. The parser can
   therefore no longer reject `/foo[bar=baz]` as a typo: it names the member `foo[bar=baz]`. Such a
   path still fails when it is applied, except in an `add`, which creates that member.
6. **If several items match, the first one wins**, as today.
7. **Printed quotes are single quotes.** Both kinds are read.
8. **Two filters are equal when they are written the same way.** In 0.7, `[ id=x ]` equalled `[id=x]`,
   but on an object they name different members.
9. **The next release is 0.8.0**, because `Segment::Filter` changes type and some selections change,
   see "Compatibility". The version bump is left to the release commit, as usual in this repo.

## Which RFC decides what

A path is a JSON Pointer. Its only extension is that a reference token can be a filter.

| Part | Rule |
| --- | --- |
| Reference tokens | RFC 6901 §3: `~` is written `~0`, `/` is written `~1`. Nothing else is escaped. |
| Meaning of a token | RFC 6901 §4: on an object it is a member name. On an array it is an index or, in spatch, a filter. |
| Quoted text in a filter | RFC 9535 §2.3.1.1 `string-literal`: single or double quotes, backslash escapes. |
| How spatch writes quoted text | RFC 9535 §2.7: single quotes and one fixed escape per character. In a JSON file this avoids `\"`. |

An own syntax, such as backslash escapes without quotes, was rejected: `[id=a\,b=c]` already parses
today with another meaning, and readers would have to learn it.

### Order of the layers

Writing: build the filter text, then escape it as a reference token, then as a JSON string
(RFC 6901 §5) if it goes into a patch file. Reading reverses that: split on `/`, decode `~1` and then
`~0`, then read the filter.

| ID | Filter text | In the path |
| --- | --- | --- |
| `q13` | `[id=q13]` | `/items/[id=q13]` |
| `a,b` | `[id='a,b']` | `/items/[id='a,b']` |
| `a/b` | `[id='a/b']` | `/items/[id='a~1b']` |
| `it's, ok` | `[id='it\'s, ok']` | `/items/[id='it\'s, ok']` |

A value is quoted when it is empty, has whitespace at either end, contains `,`, `]`, `/` or `~`, or
starts with a quote. A field name is quoted unless it consists of letters, digits, `_` and `-`:
`['item id'=a]`. Everything else is printed as before.

A value that starts and ends with the same quote but isn't a valid literal, such as `'\uD83C'`, makes
the token not a filter. That can't be a parse error, because by RFC 6901 the same token is a valid
member name. On an array the error says that the token is not a valid filter.

### Unescaped `/` in a filter

0.7 wrote `/items/[id=a/b]`, and such patches keep working. The parser first reads the whole path by
the 0.7 grammar and accepts an unescaped `/` in a filter only if that succeeds. Trying it at every
segment instead takes quadratic time, because each unclosed `[a=x` could end anywhere after it.

The same text is also the JSON Pointer for the member `b]` of the member `[id=a`. If the path reaches
an object that has a member `[id=a`, it is read that way (RFC 6901 §4 also evaluates a token by the
type of the value it is applied to). In 0.7 a filter on an object was always an error, so this
changes no path that worked.

### Distance from RFC 9535

`[id='x']` is shorthand for the JSONPath selector `[?@.id=='x']`, and `[a=1,b=2]` for
`[?@.a==1 && @.b==2]`. The differences: one `=`, no `?@.`, a comma for "and", unquoted strings, and a
single result. Numbers also match by text, so `11` doesn't match `11.0`. Accepting the `?@.` form as
input later is possible, because such a token never selects an array item today. It is worth doing
when someone needs to paste JSONPath, and not before.

## Matching

`resolve::find_item` replaces both the resolver's loop and `remove`'s own function. It makes two
passes over the array:

1. **Exactly.** A quoted value equals a string. An unquoted value equals a string, number or boolean
   whose JSON text is the same. This is also how `diff` identifies items, and `diff` rejects two items
   with the same text, so a generated path finds exactly the item it was made for.
2. **As in 0.7**, only when nothing matched, and only for unquoted values: the literal text without
   decoding, and the looser comparison (`TRUE` matches `true`, `1e2` matches `100.0`). Quoted values
   must still match exactly. Each condition is compared by itself, so quoting one doesn't change what
   another one matches.

A single pass is not enough. With today's loose comparison, `[id=TRUE]` picks the boolean `true` when
that comes first. `null`, arrays and objects never match; `diff` rejects them as IDs.

An array holding both `11` and `"11"` stays a `duplicate index key` error in `diff`. By hand,
`[id='11']` selects the string; `[id=11]` selects whichever comes first.

## Types

`Segment::Filter` holds a `Filter` with private fields: the conditions, each quoted or not, and the
text as written. `Filter::new(pairs)` and `From<Vec<(String, String)>>` build one, `pairs()` reads it.
Private fields mean that a filter which can't be printed can't be built, except an empty one, which
prints `[]` as it does today.

A filter that was read is printed unchanged, so storing a 0.7 patch again doesn't change its meaning.
Equality compares the text. Equal filters therefore always select the same.

The text is also needed because it can be a member name. For `{ "[id=x]": 1 }`, `diff` writes
`/[id=x]`, which is the correct JSON Pointer, and `apply` looks up the member with that name. If the
object has no such member, the error stays a type mismatch, since the path was probably meant for an
array.

## Compatibility

- **Old paths, new version.** Compared with 0.7.2 on random paths: 1.7 million paths in a document made
  for each of them, and 1.4 million filters on arrays of IDs that are easy to confuse. These
  selections change, and no others:

  | Path | Array of IDs | 0.7.2 | Now |
  | --- | --- | --- | --- |
  | `[id=TRUE]` | `true`, `"TRUE"` | `true` | `"TRUE"` |
  | `[id=1e2]` | `100.0`, `"1e2"` | `100.0` | `"1e2"` |
  | `[id=a~1b]` | `"a~1b"`, `"a/b"` | `"a~1b"` | `"a/b"` |
  | `[id='a']` | `"'a'"`, `"a"` | `"'a'"` | `"a"` |
  | `[id='a']` | `"'a'"` | `"'a'"` | not found |
  | `[id='a'b']` | `"'a'b'"` | `"'a'b'"` | error: not a valid filter |

  `remove`, and the removal in `move`, only knew strings in 0.7. For them `[id=11]` on `11`, `"11"`
  now removes `11`, which every other operation already selected; it used to remove `"11"`.
- **Typos, new version.** `add /foo[bar=baz]` used to be a parse error and now creates the member
  `foo[bar=baz]`.
- **New paths, old version.** 0.7 rejects `[id='a,b']` and `['item id'=a]` as syntax errors. It
  parses `[id=' a']` and `[id='a~1b']` but looks for that literal text, quotes included, so it reports
  "not found".
- **Broken patches already stored** can't be repaired: `/a/b` written for the key `a/b` looks like
  any other path.

## Known limitation: list order

`diff` writes a new keyed item as `add /items/-` and nothing for a move, so list order is lost. The
options are to document it (keyed arrays are sets), to report it as a warning, or to emit positions
(`add /items/3`, `move`), which brings back the index problem spatch exists to avoid. This needs its
own proposal.

## Later work

- **`spatch apply`**: small, since `patch::apply` exists. The most useful next step.
- **Compiling to RFC 6902**: resolve every filter against a given document and write indexes. Only
  valid for that exact document, but it lets any JSON Patch library apply the result.

## Tests

Every row in the proposal's table becomes a test that fails before its fix. Two property tests cover
the rest, both with keys and values made of special characters, including keys that start with `[`:

- Printing and parsing a path gives the same path.
- `diff`, then writing and reading the patch as JSON, then `apply` gives the target document, for
  arrays that keep their order.

A test counts the characters that the parser looks at, so that quadratic parsing fails without
measuring time.
