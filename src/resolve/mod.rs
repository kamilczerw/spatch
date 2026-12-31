use std::borrow::Cow;
mod ext;

pub use crate::diff::SchemaResolver;
use crate::path::{Condition, Filter, Literal, PathError, Segment, Spath};
pub use ext::SerdeValueExt;
use std::{ops::Deref, str::FromStr};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ResolveError {
    #[error("Invalid path format")]
    InvalidPath(#[from] PathError),

    #[error("Field or item not found")]
    NotFound,

    #[error("Type mismatch encountered during resolution, expected {expected}, found {actual}")]
    TypeMismatch {
        expected: String,
        actual: String,
        path: Spath,
    },
}

impl ResolveError {
    pub fn type_mismatch(expected: &str, found: &str, path: &Spath) -> Self {
        ResolveError::TypeMismatch {
            expected: expected.to_string(),
            actual: found.to_string(),
            path: path.clone(),
        }
    }
}

pub trait ValueAccess<'a> {
    type Out: Deref<Target = serde_json::Value> + 'a;
    type ArrayIter: Iterator<Item = Self::Out> + 'a;

    fn is_object(&self) -> bool;
    fn is_array(&self) -> bool;

    fn get_key(self, key: &str) -> Option<Self::Out>;
    fn get_index(self, index: usize) -> Option<Self::Out>;

    fn array_iter(self) -> Option<Self::ArrayIter>;
}

impl<'a> ValueAccess<'a> for &'a serde_json::Value {
    type Out = &'a serde_json::Value;
    type ArrayIter = std::slice::Iter<'a, serde_json::Value>;

    fn is_object(&self) -> bool {
        serde_json::Value::is_object(self)
    }
    fn is_array(&self) -> bool {
        serde_json::Value::is_array(self)
    }
    fn get_key(self, key: &str) -> Option<Self::Out> {
        self.get(key)
    }
    fn get_index(self, index: usize) -> Option<Self::Out> {
        self.get(index)
    }
    fn array_iter(self) -> Option<Self::ArrayIter> {
        self.as_array().map(|v| v.iter())
    }
}

impl<'a> ValueAccess<'a> for &'a mut serde_json::Value {
    type Out = &'a mut serde_json::Value;
    type ArrayIter = std::slice::IterMut<'a, serde_json::Value>;

    fn is_object(&self) -> bool {
        serde_json::Value::is_object(self)
    }
    fn is_array(&self) -> bool {
        serde_json::Value::is_array(self)
    }
    fn get_key(self, key: &str) -> Option<Self::Out> {
        self.get_mut(key)
    }
    fn get_index(self, index: usize) -> Option<Self::Out> {
        self.get_mut(index)
    }
    fn array_iter(self) -> Option<Self::ArrayIter> {
        self.as_array_mut().map(|v| v.iter_mut())
    }
}

pub fn resolve_ref<'a>(
    doc: &'a serde_json::Value,
    path: &Spath,
) -> Result<&'a serde_json::Value, ResolveError> {
    resolve_inner(doc, &split_member_names(doc, path))
}

pub fn resolve_mut<'a>(
    doc: &'a mut serde_json::Value,
    path: &'a Spath,
) -> Result<&'a mut serde_json::Value, ResolveError> {
    let path = split_member_names(doc, path);
    resolve_inner(doc, &path)
}

/// Replaces filters that contain an unescaped `/` by the member names a JSON Pointer has there, if
/// the document has such a member.
///
/// Version 0.7 wrote `/[id=a/b]` for the ID `a/b`. The same text is the JSON Pointer for the
/// member `b]` of the member `[id=a`. Only the document tells which one is meant:
///
/// ```text
/// [{"id": "a/b"}]        /[id=a/b] -> [id=a/b]
/// {"[id=a": {"b]": 1}}   /[id=a/b] -> "[id=a", "b]"
/// ```
pub(crate) fn split_member_names<'p>(doc: &serde_json::Value, path: &'p Spath) -> Cow<'p, Spath> {
    let spans_tokens =
        |segment: &Segment| matches!(segment, Segment::Filter(filter) if filter.spans_tokens());
    if !path.segments.iter().any(spans_tokens) {
        return Cow::Borrowed(path);
    }

    let mut segments = Vec::new();
    let mut current = Some(doc);
    for segment in path {
        let names = match (segment, current) {
            (Segment::Filter(filter), Some(serde_json::Value::Object(object)))
                if spans_tokens(segment) =>
            {
                filter.tokens().filter(|tokens| {
                    matches!(tokens.first(), Some(Segment::Field(name)) if object.contains_key(name))
                })
            }
            _ => None,
        };
        for segment in names.unwrap_or_else(|| vec![segment.clone()]) {
            current = current.and_then(|doc| resolve_segment(doc, &segment, path).ok());
            segments.push(segment);
        }
    }
    Cow::Owned(Spath { segments })
}

fn resolve_inner<'a, 'b, A>(doc: A, path: &'b Spath) -> Result<A::Out, ResolveError>
where
    A: ValueAccess<'a, Out = A>, // output type is the same as input type
    A: std::ops::Deref<Target = serde_json::Value>,
{
    let mut current: A::Out = doc;
    let mut current_path = Spath { segments: vec![] };
    for segment in path {
        current = resolve_segment(current, segment, &current_path)?;

        current_path = current_path.push(segment.clone());
    }

    Ok(current)
}

fn resolve_segment<'a, A>(doc: A, segment: &Segment, path: &Spath) -> Result<A::Out, ResolveError>
where
    A: ValueAccess<'a>,
    A: Deref<Target = serde_json::Value>,
{
    match segment {
        Segment::Field(field) => resolve_field(doc, field, path),
        Segment::Filter(filter) => resolve_filter(doc, filter, path),
    }
}

fn resolve_field<'a, A>(doc: A, field: &str, path: &Spath) -> Result<A::Out, ResolveError>
where
    A: ValueAccess<'a>,
    A: Deref<Target = serde_json::Value>,
{
    let type_name = value_type_desc(&doc);
    if !doc.is_object() && !doc.is_array() {
        return Err(ResolveError::type_mismatch(
            "object or array",
            &type_name,
            path,
        ));
    }

    if doc.is_array() {
        // Try to parse field as an index
        if let Ok(index) = field.parse::<usize>() {
            doc.get_index(index).ok_or(ResolveError::NotFound)
        } else if field.starts_with('[') {
            Err(ResolveError::type_mismatch(
                &format!("object ('{field}' is not a valid filter)"),
                &type_name,
                path,
            ))
        } else {
            Err(ResolveError::type_mismatch("object", &type_name, path))
        }
    } else {
        doc.get_key(field).ok_or(ResolveError::NotFound)
    }
}

fn resolve_filter<'a, A>(doc: A, filter: &Filter, path: &Spath) -> Result<A::Out, ResolveError>
where
    A: ValueAccess<'a>,
    A: Deref<Target = serde_json::Value>,
{
    if doc.is_object()
        && let Some(name) = filter.member_name()
    {
        // Without such a member, the path was most likely meant for an array.
        return doc
            .get_key(&name)
            .ok_or_else(|| ResolveError::type_mismatch("array", "object", path));
    }

    let type_name = value_type_desc(&doc);
    let index = {
        let items = doc
            .as_array()
            .ok_or_else(|| ResolveError::type_mismatch("array", &type_name, path))?;
        find_item(items, filter).ok_or(ResolveError::NotFound)?
    };
    doc.get_index(index).ok_or(ResolveError::NotFound)
}

/// Index of the array item selected by a filter, or `None` if no item matches.
///
/// Every operation goes through this function, so that they all select the same item. An item
/// that matches exactly wins. Only when there is none, unquoted values are compared the way
/// version 0.7 did: loosely, and without decoding `~0` and `~1`. Quoted values never are, since
/// 0.7 didn't write them:
///
/// ```text
/// [{"id": true}, {"id": "TRUE"}]   [id=TRUE]   -> 1
/// [{"id": true}]                   [id=TRUE]   -> 0
/// [{"id": "a~1b"}]                 [id=a~1b]   -> 0
/// [{"id": "a~1b"}]                 [id='a~1b'] -> None, selects only "a/b"
/// ```
pub(crate) fn find_item(items: &[serde_json::Value], filter: &Filter) -> Option<usize> {
    let position = |matches: fn(&serde_json::Value, &Literal) -> bool| {
        items.iter().position(|item| {
            filter
                .conditions()
                .iter()
                .all(|Condition { name, value }| item.get(name).is_some_and(|v| matches(v, value)))
        })
    };

    position(matches_exactly).or_else(|| position(matches_as_in_0_7))
}

fn matches_exactly(value: &serde_json::Value, literal: &Literal) -> bool {
    match (value, literal) {
        (serde_json::Value::String(s), _) => s == literal.text(),
        (_, Literal::Quoted(_)) => false,
        (_, Literal::Unquoted { text, .. }) => filter_text(value).as_ref() == Some(text),
    }
}

fn matches_as_in_0_7(value: &serde_json::Value, literal: &Literal) -> bool {
    matches_exactly(value, literal)
        || match literal {
            Literal::Quoted(_) => false,
            Literal::Unquoted { text_0_7, .. } => value_matches_filter(value, text_0_7),
        }
}

/// Text that stands for `value` in a filter, or `None` if a filter can't express it.
///
/// ```text
/// "a" -> a    11 -> 11    true -> true    null, [], {} -> None
/// ```
pub(crate) fn filter_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Null | serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            None
        }
    }
}

fn value_matches_filter<V>(val: V, filter_value: &str) -> bool
where
    V: Deref<Target = serde_json::Value>,
{
    match val.deref() {
        serde_json::Value::String(s) => s == filter_value,
        serde_json::Value::Number(n) => value_match_number(n, filter_value),
        serde_json::Value::Bool(b) => value_match_bool(b, filter_value),
        serde_json::Value::Null => false,
        serde_json::Value::Array(_) => false,
        serde_json::Value::Object(_) => false,
    }
}

fn value_match_number(value: &serde_json::Number, filter_value: &str) -> bool {
    match serde_json::Number::from_str(filter_value) {
        Ok(parsed) => &parsed == value,
        Err(_) => false,
    }
}

fn value_match_bool(value: &bool, filter_value: &str) -> bool {
    matches!(
        (value, (filter_value.to_lowercase()).as_ref()),
        (true, "true") | (false, "false")
    )
}

pub fn value_type_desc(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => format!("boolean({b})"),
        serde_json::Value::Number(n) => format!("number({n})"),
        serde_json::Value::String(s) => format!("string({s:?})"),
        serde_json::Value::Array(_) => "array".to_string(),
        serde_json::Value::Object(_) => "object".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use assert2::check;
    use serde_json::{Number, Value, json};

    use super::*;

    #[test]
    fn test_resolve_simple_path() {
        let doc = json!({
            "a": {
                "b": {
                    "c": 42
                }
            }
        });
        let path = Spath {
            segments: vec![
                Segment::Field("a".to_string()),
                Segment::Field("b".to_string()),
                Segment::Field("c".to_string()),
            ],
        };
        let result = resolve_inner(&doc, &path);
        check!(result.is_ok());
        let result = result.unwrap();
        check!(result == &json!(42));
    }

    #[test]
    fn test_resolve_field_not_found() {
        let doc = json!({
            "a": {
                "b": {
                    "c": 42
                }
            }
        });
        let path = Spath {
            segments: vec![
                Segment::Field("a".to_string()),
                Segment::Field("x".to_string()), // 'x' does not exist
            ],
        };
        let result = resolve_inner(&doc, &path);
        check!(matches!(result, Err(ResolveError::NotFound)));
    }

    #[test]
    fn test_resolve_type_mismatch() {
        let doc = json!({
            "a": {
                "b": 42
            }
        });
        let path = Spath {
            segments: vec![
                Segment::Field("a".to_string()),
                Segment::Field("b".to_string()),
                Segment::Field("c".to_string()), // 'b' is not an object
            ],
        };
        let result = resolve_inner(&doc, &path).unwrap_err();

        check!(
            result
                == ResolveError::type_mismatch(
                    "object or array",
                    "number(42)",
                    &("/a/b".try_into().unwrap())
                )
        );
    }

    #[test]
    fn test_resolve_filter_type_mismatch() {
        let doc = json!({
            "a": {
                "b": 42
            }
        });
        let path = Spath {
            segments: vec![
                Segment::Field("a".to_string()),
                Segment::Filter(vec![("id".to_string(), "foo".to_string())].into()),
            ],
        };
        let result = resolve_inner(&doc, &path).unwrap_err();

        check!(
            result == ResolveError::type_mismatch("array", "object", &("/a".try_into().unwrap()))
        );
    }

    #[test]
    fn test_resolve_filter() {
        let doc = json!({
            "items": [
                { "id": "foo", "value": 1 },
                { "id": "bar", "value": 2 }
            ]
        });
        let path = Spath {
            segments: vec![
                Segment::Field("items".to_string()),
                Segment::Filter(vec![("id".to_string(), "foo".to_string())].into()),
            ],
        };
        let result = resolve_inner(&doc, &path);
        check!(result.is_ok());
        let result = result.unwrap();

        check!(result == &json!({"id": "foo", "value": 1}));
    }

    #[test]
    fn test_resolve_filter_should_return_inner_value() {
        let doc = json!({
            "items": [
                { "id": "foo", "value": 1 },
                { "id": "bar", "value": 2 }
            ]
        });
        let path = Spath {
            segments: vec![
                Segment::Field("items".to_string()),
                Segment::Filter(vec![("id".to_string(), "foo".to_string())].into()),
                Segment::Field("value".to_string()),
            ],
        };
        let result = resolve_inner(&doc, &path);
        check!(result.is_ok());
        let result = result.unwrap();

        check!(result == &json!(1));
    }

    #[test]
    fn test_resolve_filter_with_multiple_filters_should_return_inner_value() {
        let doc = json!({
            "items": [
                { "id": "foo", "isActive": true, "value": 1 },
                { "id": "bar", "isActive": false, "value": 2 }
            ]
        });
        let path = Spath {
            segments: vec![
                Segment::Field("items".to_string()),
                Segment::Filter(
                    vec![
                        ("id".to_string(), "foo".to_string()),
                        ("isActive".to_string(), "true".to_string()),
                    ]
                    .into(),
                ),
                Segment::Field("value".to_string()),
            ],
        };
        let result = resolve_inner(&doc, &path);
        check!(result.is_ok());
        let result = result.unwrap();

        check!(result == &json!(1));
    }

    #[test]
    fn test_resolve_filter_with_multiple_filters_and_matching_false_should_return_inner_value() {
        let doc = json!({
            "items": [
                { "id": "foo", "isActive": true, "value": 1 },
                { "id": "foo", "isActive": false, "value": 3 },
                { "id": "bar", "isActive": false, "value": 2 }
            ]
        });
        let path = Spath {
            segments: vec![
                Segment::Field("items".to_string()),
                Segment::Filter(
                    vec![
                        ("id".to_string(), "foo".to_string()),
                        ("isActive".to_string(), "false".to_string()),
                    ]
                    .into(),
                ),
                Segment::Field("value".to_string()),
            ],
        };
        let result = resolve_inner(&doc, &path);
        check!(result.is_ok());
        let result = result.unwrap();

        check!(result == &json!(3));
    }

    #[test]
    fn test_resolve_with_field_segment_should_return_array_item_by_index() {
        let doc = json!({
            "items": [
                { "id": "foo", "value": 1 },
                { "id": "bar", "value": 2 }
            ]
        });
        let path = Spath {
            segments: vec![
                Segment::Field("items".to_string()),
                Segment::Field("0".to_string()),
                Segment::Field("value".to_string()),
            ],
        };
        let result = resolve_inner(&doc, &path);
        check!(result.is_ok());
        let result = result.unwrap();

        check!(result == &json!(1));
    }

    #[test]
    fn test_resolve_with_field_segment_not_matching_type_should_return_a_type_mismatch() {
        let doc = json!({
            "items": [
                { "id": "foo", "value": 1 },
                { "id": "bar", "value": 2 }
            ]
        });
        let path = Spath {
            segments: vec![
                Segment::Field("items".to_string()),
                Segment::Field("foo".to_string()),
                Segment::Field("value".to_string()),
            ],
        };
        let result = resolve_inner(&doc, &path);

        check!(
            result
                == Err(ResolveError::type_mismatch(
                    "object",
                    "array",
                    &("/items".try_into().unwrap())
                ))
        );
    }

    #[test]
    fn test_value_matches_filter() {
        let should_match = vec![
            (Value::String("test".to_string()), "test"),
            (Value::Bool(true), "true"),
            (Value::Bool(true), "True"),
            (Value::Bool(false), "false"),
            (Value::Bool(false), "False"),
            (Value::Number(Number::from_f64(3.001).unwrap()), "3.001"),
            (Value::Number(Number::from_f64(-3.001).unwrap()), "-3.001"),
            (Value::Number(Number::from_f64(0.0).unwrap()), "0.0"),
            (Value::Number(Number::from_f64(0.0).unwrap()), "0.000"),
            (Value::Number(Number::from_u128(1).unwrap()), "1"),
            (
                Value::Number(Number::from_u128(u64::MAX as u128).unwrap()),
                "18446744073709551615",
            ),
            (Value::Number(Number::from_u128(0).unwrap()), "0"),
            (Value::Number(Number::from_i128(1).unwrap()), "1"),
            (Value::Number(Number::from_i128(-1).unwrap()), "-1"),
            (Value::Number(Number::from_i128(-0).unwrap()), "0"),
            (Value::Number(Number::from_i128(0).unwrap()), "0"),
            (
                Value::Number(Number::from_i128(i64::MAX as i128).unwrap()),
                "9223372036854775807",
            ),
            (
                Value::Number(Number::from_i128(i64::MIN as i128).unwrap()),
                "-9223372036854775808",
            ),
        ];

        let should_not_match = vec![
            (Value::String("test".to_string()), "Test"),
            (Value::String("test".to_string()), " test "),
            (Value::Bool(true), "1"),
            (Value::Bool(true), ""),
            (Value::Bool(true), "foo"),
            (Value::Bool(false), "0"),
            (Value::Bool(false), "-1"),
            // We don't support null matching
            (Value::Null, ""),
            (Value::Null, "null"),
            (Value::Null, "0"),
            (Value::Null, "true"),
            (Value::Number(Number::from_f64(3.001).unwrap()), "3.01"),
            (Value::Number(Number::from_f64(-3.001).unwrap()), "3.001"),
            (Value::Number(Number::from_f64(0.0).unwrap()), "0"),
            (Value::Number(Number::from_u128(1).unwrap()), "01"),
            (
                Value::Number(Number::from_u128(u64::MAX as u128).unwrap()),
                "18446744073709551616",
            ),
            (Value::Number(Number::from_i128(1).unwrap()), "+1"),
            (Value::Number(Number::from_i128(1).unwrap()), "++1"),
            (Value::Number(Number::from_i128(-1).unwrap()), "1"),
            (Value::Number(Number::from_i128(0).unwrap()), "--000"),
            (Value::Number(Number::from_i128(0).unwrap()), "-000"),
            (Value::Number(Number::from_i128(0).unwrap()), "00000"),
            (
                Value::Number(Number::from_i128(i64::MAX as i128).unwrap()),
                "9223372036854775808",
            ),
            (
                Value::Number(Number::from_i128(i64::MIN as i128).unwrap()),
                "9223372036854775808",
            ),
            (Value::Array(vec![]), ""),
            (Value::Array(vec![Value::Number(Number::from(1))]), "1"),
            (Value::Object(serde_json::Map::new()), ""),
        ];

        for (number, filter_str) in should_match {
            check!(
                value_matches_filter(&number, filter_str),
                "{:?} did not match {:?}",
                &number,
                filter_str
            );
        }

        for (number, filter_str) in should_not_match {
            check!(
                !value_matches_filter(&number, filter_str),
                "{:?} matched {:?}",
                &number,
                filter_str
            );
        }
    }

    #[test]
    fn value_match_bool_test() {
        check!(value_match_bool(&true, "true"));
        check!(value_match_bool(&false, "false"));

        check!(!value_match_bool(&false, "true"));
        check!(!value_match_bool(&true, "false"));

        check!(!value_match_bool(&true, "1"));
        check!(!value_match_bool(&true, "0"));
        check!(!value_match_bool(&true, "-1"));
        check!(!value_match_bool(&true, "foo"));
        check!(!value_match_bool(&true, ""));

        check!(!value_match_bool(&false, "1"));
        check!(!value_match_bool(&false, "0"));
        check!(!value_match_bool(&false, "-1"));
        check!(!value_match_bool(&false, "foo"));
        check!(!value_match_bool(&false, ""));
    }

    #[test]
    fn resolve_filter_should_return_mutable_value() {
        let mut doc = json!({
            "items": [
                { "id": "foo", "value": 1 },
                { "id": "bar", "value": 2 }
            ]
        });
        let expected = json!({"id": "foo", "value": 42});
        let path = Spath {
            segments: vec![
                Segment::Field("items".to_string()),
                Segment::Filter(vec![("id".to_string(), "foo".to_string())].into()),
            ],
        };
        let result = resolve_inner(&mut doc, &path);
        check!(result.is_ok());
        let result = result.unwrap();
        result["value"] = json!(42);

        check!(result == &expected);
        check!(doc["items"][0] == expected);
    }

    #[test]
    fn resolve_field_should_return_mutable_value() {
        let mut doc = json!({
            "items": [
                { "id": "foo", "value": 1 },
                { "id": "bar", "value": 2 }
            ]
        });
        let expected = json!({"id": "foo", "value": 42});
        let path = Spath {
            segments: vec![
                Segment::Field("items".to_string()),
                Segment::Field("0".to_string()),
            ],
        };
        let result = resolve_inner(&mut doc, &path);
        check!(result.is_ok());
        let result = result.unwrap();
        result["value"] = json!(42);

        check!(result == &expected);
        check!(doc["items"][0] == expected);
    }

    #[test]
    fn find_item_should_prefer_the_item_with_the_exact_text() {
        let find = |items: Value, text: &str| {
            find_item(items.as_array().unwrap(), &Filter::new([("id", text)]))
        };

        check!(find(json!([{"id": true}, {"id": "TRUE"}]), "TRUE") == Some(1));
        check!(find(json!([{"id": 100.0}, {"id": "1e2"}]), "1e2") == Some(1));
        check!(find(json!([{"id": true}]), "TRUE") == Some(0));
        check!(find(json!([{"id": 100.0}]), "1e2") == Some(0));
        check!(find(json!([{"id": null}, {"id": []}, 1]), "null") == None);
    }

    #[test]
    fn find_item_should_match_numbers_that_do_not_survive_parsing() {
        // serde_json reads some printed floats back as a neighbouring number.
        let id = json!(-3.597847523160892e-242);
        let text = filter_text(&id).unwrap();

        check!(find_item(&[json!({ "id": id })], &Filter::new([("id", text)])) == Some(0));
    }

    #[test]
    fn find_item_should_match_quoted_values_with_strings_only() {
        let doc = json!([{"id": 11}, {"id": "11"}]);
        let find = |path: &str| resolve_inner(&doc, &path.try_into().unwrap());

        check!(find("/[id='11']") == Ok(&json!({"id": "11"})));
        check!(find("/[id=11]") == Ok(&json!({"id": 11})));
        check!(resolve_inner(&json!([{"id": 11}]), &"/[id='11']".try_into().unwrap()).is_err());
    }

    #[test]
    fn find_item_should_fall_back_to_the_reading_of_0_7() {
        for (path, id) in [
            ("/[id=a~1b]", "a~1b"),
            ("/[id=a/b]", "a/b"),
            ("/[id=a~b]", "a~b"),
            ("/[id='tis]", "'tis"),
        ] {
            let doc = json!([{"id": "z"}, {"id": id}]);
            check!(resolve_ref(&doc, &path.try_into().unwrap()) == Ok(&json!({"id": id})));
        }

        // The new reading wins when both select an item.
        let doc = json!([{"id": "a~1b"}, {"id": "a/b"}]);
        check!(resolve_ref(&doc, &"/[id=a~1b]".try_into().unwrap()) == Ok(&json!({"id": "a/b"})));
    }

    #[test]
    fn quoted_values_should_not_fall_back_to_the_reading_of_0_7() {
        for (path, id) in [
            ("/[id='a~1b']", "a~1b"),
            ("/[id='']", "''"),
            ("/[id='a']", "'a'"),
            ("/[id=\"a\"]", "\"a\""),
        ] {
            let doc = json!([{"id": id}]);
            let found = resolve_ref(&doc, &path.try_into().unwrap());
            check!(found == Err(ResolveError::NotFound), "{path}");
        }
    }

    #[test]
    fn conditions_should_match_independently() {
        let doc = json!([{"id": "a", "on": true, "ref": "x/y", "n": 100.0}]);
        for path in [
            "/[id=a,on=TRUE]",
            "/[id='a',on=TRUE]",
            "/[ref=x~1y,on=TRUE]",
            "/[ref='x~1y',n=1e2]",
        ] {
            check!(
                resolve_ref(&doc, &path.try_into().unwrap()) == Ok(&doc[0]),
                "{path}"
            );
        }
    }

    #[test]
    fn unescaped_slash_should_separate_member_names_on_an_object() {
        let doc = json!({"[id=a": {"b]": 1}, "items": [{"id": "a/b"}]});

        check!(resolve_ref(&doc, &"/[id=a/b]".try_into().unwrap()) == Ok(&json!(1)));
        check!(resolve_ref(&doc, &"/items/[id=a/b]".try_into().unwrap()) == Ok(&doc["items"][0]));
        check!(resolve_ref(&json!({}), &"/[id=a/b]".try_into().unwrap()).is_err());
    }

    #[test]
    fn filter_on_an_object_should_select_the_member_with_that_name() {
        let doc = json!({"[id=x]": 1, "[ id=x ]": 2});

        check!(resolve_inner(&doc, &"/[id=x]".try_into().unwrap()) == Ok(&json!(1)));
        check!(resolve_inner(&doc, &"/[ id=x ]".try_into().unwrap()) == Ok(&json!(2)));
        check!(matches!(
            resolve_inner(&doc, &"/[id=y]".try_into().unwrap()),
            Err(ResolveError::TypeMismatch { .. })
        ));
    }

    #[test]
    fn malformed_filter_on_an_array_should_be_named_in_the_error() {
        let doc = json!([{"id": ""}]);
        let error = resolve_inner(&doc, &"/[id=]".try_into().unwrap()).unwrap_err();

        check!(error.to_string().contains("'[id=]' is not a valid filter"));

        // A broken string literal is not taken for the ID `'\\q'`.
        let doc = json!([{"id": r"'\q'"}]);
        let error = resolve_inner(&doc, &r"/[id='\q']".try_into().unwrap()).unwrap_err();
        check!(error.to_string().contains("is not a valid filter"));
    }
}
