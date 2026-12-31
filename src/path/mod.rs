mod error;
mod filter;
mod parser;

use std::fmt::Display;

pub use crate::path::{error::PathError, filter::Filter};
pub(crate) use filter::{Condition, Literal};

use parser::parse_path;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Segment {
    /// Represents a field in the object.
    Field(String),

    /// Represents a filter for array elements, or an object member whose name looks like one.
    Filter(Filter),
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Hash)]
pub struct Spath {
    pub(crate) segments: Vec<Segment>,
}

impl TryFrom<&str> for Spath {
    type Error = PathError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if value.is_empty() {
            return Ok(Spath::default());
        }

        #[allow(clippy::redundant_guards)] // Cleaner to have a guard instead of nesting the if
        match parse_path(value) {
            Ok((rest, spath)) if rest.is_empty() => Ok(spath),

            Ok((rest, _)) => {
                // Parsed a valid prefix but there's junk left.
                Err(error::trailing_input_error(value, rest))
            }
            Err(nom::Err::Error(e)) | Err(nom::Err::Failure(e)) => {
                Err(error::convert_verbose_error(value, e))
            }

            Err(nom::Err::Incomplete(_)) => Err(PathError::InvalidSyntax {
                position: value.len(),
                message: "unexpected end of input".into(),
            }),
        }
    }
}

impl TryFrom<String> for Spath {
    type Error = PathError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Spath::try_from(value.as_str())
    }
}

impl TryFrom<&Spath> for Spath {
    type Error = PathError;

    fn try_from(value: &Spath) -> Result<Self, Self::Error> {
        Ok(value.clone())
    }
}

impl IntoIterator for Spath {
    type Item = Segment;
    type IntoIter = std::vec::IntoIter<Segment>;

    fn into_iter(self) -> Self::IntoIter {
        self.segments.into_iter()
    }
}

impl<'a> IntoIterator for &'a Spath {
    type Item = &'a Segment;
    type IntoIter = std::slice::Iter<'a, Segment>;

    fn into_iter(self) -> Self::IntoIter {
        self.segments.iter()
    }
}

impl Spath {
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    pub fn push(&self, segment: Segment) -> Self {
        let mut segments = self.segments.clone();
        segments.push(segment);
        Spath { segments }
    }

    pub fn push_filter(&self, key: &str, value: &str) -> Self {
        self.push_filters([(key, value)])
    }

    /// Appends one filter segment carrying every `(key, value)` pair, in the order given.
    pub fn push_filters<'a>(&self, pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        self.push(Segment::Filter(Filter::new(pairs)))
    }

    /// Returns a parent path, or None if there is no parent.
    pub fn parent(&self) -> Option<Spath> {
        if self.segments.is_empty() {
            None
        } else {
            let segments = self.segments[..self.segments.len() - 1].to_vec();
            Some(Spath { segments })
        }
    }

    pub fn field(&self) -> Option<String> {
        self.segments.last().and_then(|segment| {
            if let Segment::Field(field) = segment {
                Some(field.clone())
            } else {
                None
            }
        })
    }

    /// Name of the member that the last segment refers to if its parent is an object. Unlike
    /// [`Spath::field`], this includes filters, whose text is an ordinary name there.
    ///
    /// ```text
    /// /a/b~1c -> b/c    /a/[id=x] -> [id=x]    "" -> None
    /// ```
    pub(crate) fn member_name(&self) -> Option<String> {
        match self.segments.last()? {
            Segment::Field(field) => Some(field.clone()),
            Segment::Filter(filter) => filter.member_name(),
        }
    }

    pub fn last_segment(&self) -> Option<&Segment> {
        self.segments.last()
    }

    pub fn is_parent_of(&self, other: &Spath) -> bool {
        if self.segments.len() >= other.segments.len() {
            return false;
        }

        for (seg_self, seg_other) in self.segments.iter().zip(other.segments.iter()) {
            if seg_self != seg_other {
                return false;
            }
        }

        true
    }
}

/// Writes the path as a JSON Pointer: `~` and `/` inside a segment become `~0` and `~1`. A filter
/// that was read from a path is printed unchanged.
impl Display for Spath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for segment in &self.segments {
            match segment {
                Segment::Field(field) => write!(f, "/{}", parser::escape_token(field))?,
                Segment::Filter(filter) => write!(f, "/{filter}")?,
            }
        }
        Ok(())
    }
}

impl serde::Serialize for Spath {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> serde::Deserialize<'de> for Spath {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        Spath::try_from(s.as_str()).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use assert2::check;

    use super::*;

    #[test]
    fn test_spath_try_from_str() {
        let path_str = "/field1/field2/[filterKey=filterValue]/field3";
        let spath = Spath::try_from(path_str).unwrap();

        let expected_spath = Spath {
            segments: vec![
                Segment::Field("field1".to_string()),
                Segment::Field("field2".to_string()),
                Segment::Filter(vec![("filterKey".to_string(), "filterValue".to_string())].into()),
                Segment::Field("field3".to_string()),
            ],
        };

        check!(spath == expected_spath);
    }

    #[test]
    fn test_spath_try_from_with_invalid_format_should_fail() {
        check!(
            Spath::try_from("fooba/rbaz")
                == Err(PathError::invalid_syntax(
                    0,
                    "expected a path starting with '/' or empty input"
                ))
        );
    }

    #[test]
    fn test_spath_display() {
        let spath = Spath {
            segments: vec![
                Segment::Field("field1".to_string()),
                Segment::Field("field2".to_string()),
                Segment::Filter(vec![("filterKey".to_string(), "filterValue".to_string())].into()),
                Segment::Field("field3".to_string()),
            ],
        };

        let path_str = spath.to_string();

        check!(path_str == "/field1/field2/[filterKey=filterValue]/field3");
    }

    #[test]
    fn spath_parent_should_return_parent_path() {
        let spath = Spath {
            segments: vec![
                Segment::Field("a".to_string()),
                Segment::Field("b".to_string()),
                Segment::Field("c".to_string()),
            ],
        };

        let parent = spath.parent().unwrap();

        let expected_parent = Spath {
            segments: vec![
                Segment::Field("a".to_string()),
                Segment::Field("b".to_string()),
            ],
        };

        check!(parent == expected_parent);
    }

    #[test]
    fn spath_parent_of_root_should_be_none() {
        let spath = Spath { segments: vec![] };

        let parent = spath.parent();

        check!(parent == None);
    }

    #[test]
    fn is_parent_of_should_work_correctly() {
        let parent = Spath {
            segments: vec![
                Segment::Field("a".to_string()),
                Segment::Field("b".to_string()),
            ],
        };

        let child = Spath {
            segments: vec![
                Segment::Field("a".to_string()),
                Segment::Field("b".to_string()),
                Segment::Field("c".to_string()),
            ],
        };

        let non_child = Spath {
            segments: vec![
                Segment::Field("a".to_string()),
                Segment::Field("x".to_string()),
            ],
        };

        check!(parent.is_parent_of(&child));
        check!(!parent.is_parent_of(&non_child));
        check!(!child.is_parent_of(&parent));
    }

    #[test]
    fn spath_should_accept_brackets_in_member_names() {
        for (path, name) in [
            ("/foo[bar=baz]", "foo[bar=baz]"),
            ("/foo[bar=baz", "foo[bar=baz"),
            ("/[abc]", "[abc]"),
            ("/[id=]", "[id=]"),
        ] {
            let expected = Spath::default().push(Segment::Field(name.to_string()));
            check!(Spath::try_from(path) == Ok(expected), "{path}");
        }
    }

    #[test]
    fn spath_with_an_unescaped_tilde_should_fail() {
        let error = Spath::try_from("/a~2b").unwrap_err().to_string();
        check!(
            error.contains("position 2") && error.contains("~0"),
            "{error}"
        );
    }

    #[test]
    fn spath_display_should_escape_tokens_as_json_pointer() {
        let path = Spath::default()
            .push(Segment::Field("a/b~1".to_string()))
            .push_filter("id", "x/y~");

        check!(path.to_string() == "/a~1b~01/[id='x~1y~0']");
        check!(Spath::try_from("/a~1b~01/[id='x~1y~0']") == Ok(path));
    }
}
