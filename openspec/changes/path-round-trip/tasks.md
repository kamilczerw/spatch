# Tasks

## 1. One filter matcher

- [x] 1.1 Failing tests: `remove` and `move` with number, boolean and composite filters; `[id=TRUE]` and `[id=1e2]` next to a loosely equal item
- [x] 1.2 Add `resolve::find_item` and use it in the resolver and in `remove`
- [x] 1.3 Share the "JSON value to filter text" function between `diff` and the matcher

## 2. Paths that read back

- [ ] 2.1 Failing tests: every key, ID and field name from the proposal, through `diff` and `apply`
- [ ] 2.2 Escape reference tokens (RFC 6901) when printing; accept `[` in member names
- [ ] 2.3 Add `Filter` with quoted values and field names (RFC 9535), keeping the 0.7 reading as fallback
- [ ] 2.4 Treat a bracket token on an object as a member name in every operation
- [ ] 2.5 Property tests: print then parse, and diff then apply
- [ ] 2.6 Test which 0.7 paths keep their meaning, and compare with 0.7.2 on random paths
- [ ] 2.7 Document the path syntax in the README
- [ ] 2.8 Read paths in linear time, with a test

## 3. README claims

- [ ] 3.1 Correct what the README says about RFC 6902 output and about applying patches from the CLI
- [ ] 3.2 Document the list order limitation
- [ ] 3.3 Replace the README examples with real output
