## ADDED Requirements

### Requirement: Every operation matches filters the same way
`query`, `add`, `remove`, `replace`, `move`, `copy` and `test` SHALL select the same array item for the same filter.

#### Scenario: Remove by number
- **WHEN** `remove /items/[id=11]` is applied to `{ "items": [{ "id": 11 }] }`
- **THEN** the item is removed

#### Scenario: Move by boolean
- **WHEN** a `move` has the `from` path `/items/[id=true]` and an item has the ID `true`
- **THEN** the item is moved

#### Scenario: Composite filter with a number
- **WHEN** `remove /items/[region=eu,code=1]` is applied and an item has region `"eu"` and code `1`
- **THEN** the item is removed

### Requirement: The closest match wins
An unquoted value SHALL match a string, number or boolean with the same JSON text. Only when no item matches that way SHALL a looser match be used: numerically equal numbers, and booleans regardless of case.

#### Scenario: String next to a boolean
- **WHEN** `[id=TRUE]` is applied to an array with the IDs `true` (boolean) and `"TRUE"`, in that order
- **THEN** it selects the item with ID `"TRUE"`

#### Scenario: Loose match alone
- **WHEN** `[enabled=True]` is applied and only a boolean `true` is present
- **THEN** it selects that item

### Requirement: Quoted values match strings only
A quoted value SHALL match a string with that exact content and SHALL NOT match a number or boolean.

#### Scenario: String ID that looks like a number
- **WHEN** `[id='11']` is applied to an array with the IDs `11` and `"11"`
- **THEN** it selects the item with ID `"11"`

#### Scenario: Next to an unquoted value
- **WHEN** `[id='a',on=TRUE]` is applied to an item with the ID `a` and `on` set to the boolean `true`
- **THEN** it selects that item

### Requirement: Values without a text form never match
`null`, arrays and objects SHALL NOT match any filter value.

#### Scenario: Null ID
- **WHEN** `[id=null]` is applied to an item whose ID is `null`
- **THEN** nothing is selected
