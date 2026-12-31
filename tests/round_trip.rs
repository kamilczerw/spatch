//! A patch written by `diff`, sent as JSON and read back, must produce the target document.

use assert2::check;
use proptest::prelude::*;
use serde_json::{Value, json};
use spatch::{
    diff::{DiffOptions, PatchOp, diff},
    patch::apply,
    path::{Segment, Spath},
};

/// Diffs with the array `items` keyed by `index_key`, and returns the patch as JSON text.
fn diff_to_text(left: &Value, right: &Value, index_key: &Value) -> String {
    let schema = json!({"properties": {"items": {"x-spatch-indexKey": index_key}}});
    let options = DiffOptions::new().with_schema(&schema).granular();
    serde_json::to_string(&diff(left, right, options).unwrap()).unwrap()
}

fn apply_text(doc: &Value, patch: &str) -> Value {
    let ops: Vec<PatchOp> = serde_json::from_str(patch).unwrap_or_else(|e| panic!("{patch}: {e}"));
    apply(doc, &ops).unwrap_or_else(|e| panic!("{patch}: {e}"))
}

#[test]
fn ids_with_special_characters_should_round_trip() {
    for (id, filter) in [
        ("plain", "[id=plain]"),
        ("a,b", "[id='a,b']"),
        ("a]b", "[id='a]b']"),
        ("a ", "[id='a ']"),
        (" a", "[id=' a']"),
        ("", "[id='']"),
        ("'a'", r"[id='\'a\'']"),
        ("a/b", "[id='a~1b']"),
        ("a~1b", "[id='a~01b']"),
        ("x,type=y", "[id='x,type=y']"),
        ("TRUE", "[id=TRUE]"),
        ("1e2", "[id=1e2]"),
    ] {
        let with = |v: u8| {
            // Items that the path selected instead before it was escaped.
            json!({"items": [
                {"id": "a", "v": 0}, {"id": "x", "type": "y", "v": 0},
                {"id": true, "v": 0}, {"id": 100.0, "v": 0},
                {"id": id, "v": v}
            ]})
        };

        let patch = diff_to_text(&with(1), &with(2), &json!("id"));

        let expected = json!([{"op": "replace", "path": format!("/items/{filter}/v"), "value": 2}]);
        check!(serde_json::from_str::<Value>(&patch).unwrap() == expected);
        check!(apply_text(&with(1), &patch) == with(2), "{id:?}");
    }
}

#[test]
fn index_key_names_with_special_characters_should_round_trip() {
    for name in ["$id", "item.id", "item id", "a/b", "a~b", "名", "", "a=b"] {
        let with = |v: u8| json!({"items": [{name: "a", "v": v}]});

        let patch = diff_to_text(&with(1), &with(2), &json!(name));

        check!(apply_text(&with(1), &patch) == with(2), "{name:?}");
    }
}

#[test]
fn object_keys_with_special_characters_should_round_trip() {
    for (key, path) in [
        ("a/b", "/a~1b"),
        ("a~b", "/a~0b"),
        ("a~1b", "/a~01b"),
        ("a[b", "/a[b"),
        ("a[b=c]", "/a[b=c]"),
        ("[id=x]", "/[id=x]"),
        ("[id=x/y]", "/[id=x~1y]"),
        (" [q", "/ [q"),
        ("[x=", "/[x="),
    ] {
        let with = |v: u8| json!({key: v, "a": {"b": 0}});

        let replace = diff_to_text(&with(1), &with(2), &json!("id"));
        check!(
            replace.contains(&format!(r#""path":"{path}""#)),
            "{replace}"
        );
        check!(apply_text(&with(1), &replace) == with(2), "{key:?}");

        // The same key added and removed.
        let without = json!({"a": {"b": 0}});
        let add = diff_to_text(&without, &with(1), &json!("id"));
        check!(apply_text(&without, &add) == with(1), "{key:?}");
        let remove = diff_to_text(&with(1), &without, &json!("id"));
        check!(apply_text(&with(1), &remove) == without, "{key:?}");
    }
}

#[test]
fn keys_that_look_like_parts_of_a_filter_should_round_trip() {
    for (outer, inner) in [
        ("[id=a", "b]"),
        ("[x=", "]"),
        ("[x=a", "[id=y]"),
        ("[x='a", "b']"),
    ] {
        let with = |v: u8| json!({outer: {inner: {"v": v}, "keep": 0}, "[id=a/b]": 0});
        let without = json!({outer: {"keep": 0}, "[id=a/b]": 0});

        for (left, right) in [
            (with(1), with(2)),
            (with(1), without.clone()),
            (without, with(1)),
        ] {
            let patch = diff_to_text(&left, &right, &json!("id"));
            check!(apply_text(&left, &patch) == right, "{patch}");
        }
    }
}

#[test]
fn patch_should_not_change_an_item_whose_id_is_the_text_of_the_path() {
    for (id, other) in [
        ("a/b", "a~1b"),
        ("a~b", "a~0b"),
        ("", "''"),
        ("a,b", "'a,b'"),
        (" ", "' '"),
    ] {
        let left = json!({"items": [{"id": id}]});
        let patch = diff_to_text(&left, &json!({"items": []}), &json!("id"));
        let ops: Vec<PatchOp> = serde_json::from_str(&patch).unwrap();

        check!(
            apply(&json!({"items": [{"id": other}]}), &ops).is_err(),
            "{patch}"
        );
    }
}

/// Text made of the characters that mean something in a path.
fn special_text() -> impl Strategy<Value = String> {
    let part = prop::sample::select(vec![
        "a", "b", "id", "0", "1", "/", "~", "~1", "[", "]", "[id=x]", "=", ",", "\"", "'", "\\",
        " ", "\t", "\n", "\u{0}", "\u{a0}", "名", "-", "true", "TRUE", "1e2",
    ]);
    prop::collection::vec(part, 0..6).prop_map(|parts| parts.concat())
}

fn id() -> impl Strategy<Value = Value> {
    prop_oneof![
        3 => special_text().prop_map(Value::from),
        1 => (0..5).prop_map(Value::from),
        1 => (0..20).prop_map(|n| json!(f64::from(n) / 8.0)),
        1 => any::<bool>().prop_map(Value::from),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 5_000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn printed_paths_should_parse_to_the_same_path(
        segments in prop::collection::vec(
            prop_oneof![
                special_text().prop_map(Ok),
                prop::collection::vec((special_text(), special_text()), 1..3).prop_map(Err),
            ],
            0..4,
        )
    ) {
        let path = segments.into_iter().fold(Spath::default(), |path, segment| match segment {
            Ok(key) => path.push(Segment::Field(key)),
            Err(pairs) => path.push(Segment::Filter(pairs.into())),
        });

        let has_bracket_key = path.clone().into_iter().any(
            |s| matches!(s, Segment::Field(key) if key.trim_start().starts_with('[')));
        let text = path.to_string();
        let read = Spath::try_from(text.as_str()).unwrap();

        prop_assert_eq!(read.to_string(), text.clone());
        // Such a key can read back as a filter, which selects the same member of an object.
        prop_assert!(has_bracket_key || read == path, "{}", text);
    }

    #[test]
    fn applying_a_diff_should_give_the_target(
        index_keys in (special_text(), special_text()),
        content_key in special_text(),
        composite in any::<bool>(),
        // Per item: identity, old and new content, and whether the target keeps the item.
        items in prop::collection::vec(
            (id(), id(), object(), object(), any::<bool>()), 0..5),
        root_keys in (special_text(), special_text()),
    ) {
        let names = [index_keys.0, index_keys.1, content_key];
        prop_assume!(names[0] != names[1] && names[0] != names[2] && names[1] != names[2]);
        let item = |a: &Value, b: &Value, content: &Value| {
            json!({&names[0]: a, &names[1]: b, &names[2]: content})
        };
        let mut left = json!({"items": items.iter()
            .map(|(a, b, old, _, _)| item(a, b, old)).collect::<Vec<_>>()});
        let mut right = json!({"items": items.iter().filter(|(.., keep)| *keep)
            .map(|(a, b, _, new, _)| item(a, b, new)).collect::<Vec<_>>()});
        prop_assume!(root_keys.0 != "items" && root_keys.1 != "items");
        left[&root_keys.0] = json!(1);
        right[&root_keys.1] = json!(2);

        let index_key = if composite { json!([names[0], names[1]]) } else { json!(names[0]) };
        let schema = json!({"properties": {"items": {"x-spatch-indexKey": index_key}}});
        for options in [
            DiffOptions::new().with_schema(&schema).granular(),
            DiffOptions::new().with_schema(&schema).compact(),
            DiffOptions::new().granular(),
        ] {
            // Two items with the same identity are a diff error.
            let Ok(patch) = diff(&left, &right, options) else { continue };
            let text = serde_json::to_string(&patch).unwrap();
            prop_assert_eq!(apply_text(&left, &text), right.clone(), "{}", text);
        }
    }
}

fn object() -> impl Strategy<Value = Value> {
    prop::collection::hash_map(special_text(), 0..3, 0..3).prop_map(|map| json!(map))
}
