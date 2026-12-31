## ADDED Requirements

### Requirement: Paths read back as written
A path printed by spatch SHALL select the same location when it is parsed again, for any object key, index key field name and index key value.

#### Scenario: Object key with a slash
- **WHEN** the value of key `a/b` changes in `{ "a/b": 1, "a": { "b": 1 } }`
- **THEN** the patch contains a `replace` at `/a~1b`, and applying it leaves `a.b` unchanged

#### Scenario: ID with a comma
- **WHEN** the item with ID `a,b` changes
- **THEN** the path contains `[id='a,b']`, and applying the patch changes that item

#### Scenario: ID that looks like two conditions
- **WHEN** the item with ID `x,type=y` changes and another item has ID `x` and type `y`
- **THEN** applying the patch changes only the first item

#### Scenario: Field name with a space
- **WHEN** the index key is `item id` and the item with value `a` changes
- **THEN** the path contains `['item id'=a]`, and applying the patch changes that item

#### Scenario: Key that opens a filter
- **WHEN** the member `b]` of the member `[id=a` changes
- **THEN** the path is `/[id=a/b]`, and applying the patch changes that member

#### Scenario: Plain keys and IDs
- **WHEN** keys and IDs contain no special characters
- **THEN** the patch is the same as in 0.7

### Requirement: Reference tokens follow RFC 6901
Every reference token that `diff` writes SHALL have `~` as `~0` and `/` as `~1`, including tokens that are filters. No other character SHALL be escaped at this level. A path that was read SHALL be printed unchanged.

#### Scenario: Slash in an ID
- **WHEN** the item with ID `a/b` changes
- **THEN** the path contains `[id='a~1b']`

#### Scenario: Bracket in a member name
- **WHEN** the path `/a[b` is applied to an object
- **THEN** it selects the member `a[b`

### Requirement: Quoted text follows RFC 9535
A field name or value in a filter SHALL be accepted as an RFC 9535 string literal in single or double quotes. Printed literals SHALL use single quotes and the escapes of RFC 9535 normalized paths.

#### Scenario: Both kinds of quotes
- **WHEN** `[id="a,b"]` and `[id='a,b']` are parsed
- **THEN** both select the item with ID `a,b`

#### Scenario: Invalid literal
- **WHEN** a path with `[id='\uD83C']` is applied to an array
- **THEN** it fails with an error that says the token is not a valid filter

### Requirement: Unquoted values from version 0.7 keep working
When an unquoted value selects no item, it SHALL be compared again as in 0.7: without decoding `~0` and `~1`. This SHALL NOT apply to quoted values.

#### Scenario: Unescaped slash in a filter
- **WHEN** `/items/[id=a/b]/v` is parsed
- **THEN** it selects the item with ID `a/b`

#### Scenario: Literal tilde from 0.7
- **WHEN** `[id=a~1b]` is applied to an array that has the ID `a~1b` and not `a/b`
- **THEN** it selects the item with ID `a~1b`

#### Scenario: New patch, similar ID
- **WHEN** a patch that removes the ID `a/b` is applied to an array that only has the ID `a~1b`
- **THEN** it fails, and the array is unchanged

### Requirement: Reading a path takes linear time
The time to parse a path SHALL grow linearly with its length, also for paths that are rejected or contain unclosed brackets.

#### Scenario: Many unclosed brackets
- **WHEN** a path repeats `/[a=x` many times
- **THEN** parsing looks at each character a fixed number of times

### Requirement: A bracket token on an object is a member name
When a token written in brackets is applied to an object, it SHALL name a member of that object.

#### Scenario: Member named like a filter
- **WHEN** the value of key `[id=x]` changes in an object
- **THEN** the path is `/[id=x]`, and applying the patch changes that member
