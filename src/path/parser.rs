use nom::{
    IResult, Parser,
    branch::alt,
    bytes::complete::take_while1,
    character::complete::{char, multispace0, satisfy},
    combinator::{all_consuming, eof, map, value},
    error::{ErrorKind, ParseError, context},
    multi::{many0, separated_list0, separated_list1},
    sequence::{delimited, preceded, separated_pair},
};
use nom_language::error::VerboseError;

use super::{Filter, Segment, Spath};

// A path is a JSON Pointer (RFC 6901) whose tokens may also be filters.
//
// /foo/bar/baz - simple path
// /foo//bar - the middle token is the empty key
// /foo/a~1b - the key `a/b`
// /foo/[id=123]/bar - filter
// /foo/[ id=123, type=active ]/bar - filter with two conditions
// /foo/[id='a,b']/bar - filter with a quoted value, see `Filter`
// /foo/[id=12/3]/bar - filter with an unescaped `/`, see `parse_path_0_7`
// /foo/[id=]/bar, /foo/x[id=1] - keys, because they are not valid filters
// foo/bar/bas - not allowed, missing leading `/`
// /foo/a~b - not allowed, `~` must be `~0`
pub(crate) fn parse_path(input: &str) -> IResult<&str, Spath, VerboseError<&str>> {
    context(
        "expected a path starting with '/' or empty input",
        alt((
            // exactly empty input
            value(Spath { segments: vec![] }, eof),
            // normal path: starts with '/'
            |i| {
                if let Some(path) = parse_path_0_7(i) {
                    return Ok(("", path));
                }
                let (rest, segments) =
                    preceded(char('/'), separated_list0(char('/'), parse_segment)).parse(i)?;
                Ok((rest, Spath { segments }))
            },
        )),
    )
    .parse(input)
}

/// Reads a path in which version 0.7 wrote a `/` in a filter without escaping it. Returns `None`
/// for all other paths.
///
/// ```text
/// /items/[id=a/b]/v  -> "items", [id=a/b], "v"
/// /items/[id=a~1b]/v -> None, no unescaped `/`
/// /[id=a/b]/x[y      -> None, 0.7 rejects the path, so it didn't write it
/// ```
///
/// This decides for the path as a whole. Trying the same at every segment takes quadratic time for
/// a path such as `/[a=x/[a=x/[a=x`, where each filter could end anywhere after it.
fn parse_path_0_7(input: &str) -> Option<Spath> {
    let (_, segments) = all_consuming(preceded(char('/'), separated_list0(char('/'), segment_0_7)))
        .parse(input)
        .ok()?;

    if !segments.iter().any(|segment| segment.contains('/')) {
        return None;
    }
    let segments = segments.into_iter().map(|segment| {
        if segment.contains('/') {
            Filter::parse(segment).map(Segment::Filter)
        } else {
            parse_token(segment)
        }
    });
    Some(Spath {
        segments: segments.collect::<Option<_>>()?,
    })
}

// helper: wrap a parser and eat optional whitespace around it
fn ws<'a, O, F, E>(inner: F) -> impl Parser<&'a str, Output = O, Error = E>
where
    F: Parser<&'a str, Output = O, Error = E>,
    E: ParseError<&'a str>,
{
    delimited(multispace0, inner, multispace0)
}

fn parse_segment(input: &str) -> IResult<&str, super::Segment, VerboseError<&str>> {
    context("segment", alt((parse_filter_token, parse_key_segment))).parse(input)
}

fn parse_key_segment(input: &str) -> IResult<&str, Segment, VerboseError<&str>> {
    // One decoded char inside a key token.
    // - `~` must be escaped (~0 or ~1), so we exclude raw '~' here.
    // - '/' terminates the token.
    let key_char = alt((unescape_json_pointer, satisfy(|c| c != '/' && c != '~')));
    context(
        "key segment",
        map(many0(key_char), |chars: Vec<char>| {
            Segment::Field(chars.into_iter().collect::<String>())
        }),
    )
    .parse(input)
}

fn parse_filter_token(input: &str) -> IResult<&str, Segment, VerboseError<&str>> {
    let (token, rest) = input.split_at(input.find('/').unwrap_or(input.len()));
    match Filter::parse(token) {
        Some(filter) => Ok((rest, Segment::Filter(filter))),
        None => Err(nom::Err::Error(VerboseError::from_error_kind(
            input,
            ErrorKind::Verify,
        ))),
    }
}

/// The text of a segment, by the rules of version 0.7.
fn segment_0_7(input: &str) -> IResult<&str, &str, VerboseError<&str>> {
    let key_char = alt((unescape_json_pointer, satisfy(|c| !"/[~".contains(c))));
    let (rest, ()) =
        alt((value((), parse_filter_segment), value((), many0(key_char)))).parse(input)?;
    // nom's `recognize` would leave out whitespace at the end of the input.
    Ok((rest, &input[..input.len() - rest.len()]))
}

/// Reads one reference token, or returns `None` if it contains a `~` that isn't `~0` or `~1`.
pub(super) fn parse_token(token: &str) -> Option<Segment> {
    let (_, segment) = all_consuming(parse_segment).parse(token).ok()?;
    Some(segment)
}

/// Decodes a reference token, whether or not it is a filter.
pub(super) fn unescape_token(token: &str) -> Option<String> {
    match all_consuming(parse_key_segment).parse(token) {
        Ok((_, Segment::Field(name))) => Some(name),
        _ => None,
    }
}

/// Escapes a reference token (RFC 6901, section 3).
pub(super) fn escape_token(text: &str) -> String {
    text.replace('~', "~0").replace('/', "~1")
}

/// The characters of a filter in a path, with `~0` and `~1` decoded. The field is the text that
/// is still to be read. Unlike in a key, any other `~` stands for itself, because version 0.7
/// didn't escape it.
pub(super) struct TokenChars<'a>(pub(super) &'a str);

impl Iterator for TokenChars<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        let c = self.0.chars().next()?;
        let (rest, decoded) =
            unescape_json_pointer(self.0).unwrap_or_else(|_| (&self.0[c.len_utf8()..], c));
        self.0 = rest;
        Some(decoded)
    }
}

/// Reads a filter the way version 0.7 did: no quotes and no escapes.
fn parse_filter_segment(input: &str) -> IResult<&str, Vec<(String, String)>, VerboseError<&str>> {
    delimited(
        ws(char('[')),
        separated_list1(ws(char(',')), parse_condition),
        ws(char(']')),
    )
    .parse(input)
}

fn parse_condition(input: &str) -> IResult<&str, (String, String), VerboseError<&str>> {
    map(
        separated_pair(ws(parse_ident), ws(char('=')), ws(parse_value)),
        |(k, v)| (k.trim().to_string(), v.trim().to_string()),
    )
    .parse(input)
}

// identifier for field names in conditions
pub(super) fn parse_ident(input: &str) -> IResult<&str, &str, VerboseError<&str>> {
    let is_ident_char = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    take_while1(is_ident_char).parse(input)
}

// value inside conditions (simple unescaped token)
fn parse_value(input: &str) -> IResult<&str, &str, VerboseError<&str>> {
    // can't contain '&' or ']' because they delimit conditions and filters
    let is_val_char = |c: char| {
        #[cfg(test)]
        tests::VALUE_CHARS_READ.set(tests::VALUE_CHARS_READ.get() + 1);
        c != ',' && c != ']'
    };
    take_while1(is_val_char).parse(input)
}

fn unescape_json_pointer(input: &str) -> IResult<&str, char, VerboseError<&str>> {
    let (rest, _) = char('~').parse(input)?;
    let (rest, esc) = alt((char('0'), char('1'))).parse(rest)?;

    let decoded_char = match esc {
        '0' => '~',
        '1' => '/',
        _ => unreachable!(),
    };

    Ok((rest, decoded_char))
}

#[cfg(test)]
mod tests {
    use assert2::{assert, check};

    use super::*;

    thread_local! {
        /// Characters looked at by `parse_value`, to notice when a path is scanned repeatedly.
        pub(super) static VALUE_CHARS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn parsing_should_take_linear_time() {
        for segment in [
            "/[a=x", "/[a='x", "/[a=x/]", "/[a=x]/b", "/[a=x,", "/ [a=x", "/a[a=x",
        ] {
            let path = segment.repeat(1_000);
            VALUE_CHARS_READ.set(0);

            let _ = parse_path(&path);

            let read = VALUE_CHARS_READ.get();
            check!(
                read <= 2 * path.len(),
                "{segment}: {read} of {}",
                path.len()
            );
        }
    }

    #[test]
    fn test_parse_path() {
        let input = "/a/b/[id=foo]/c";
        let result = parse_path(input);
        check!(result.is_ok());
        let (rest, spath) = result.unwrap();
        check!(rest == "");
        check!(spath.segments.len() == 4);
        check!(spath.segments[0] == Segment::Field(String::from("a")));
        check!(spath.segments[1] == Segment::Field(String::from("b")));
        check!(
            spath.segments[2]
                == Segment::Filter(vec![("id".to_string(), "foo".to_string())].into())
        );
        check!(spath.segments[3] == Segment::Field(String::from("c")));
    }

    #[test]
    fn test_parse_filter_segment() {
        let input = "[key1=val1,key2=val2]";
        let result = parse_filter_segment(input);
        check!(result.is_ok());
        let (rest, pairs) = result.unwrap();
        check!(rest == "");
        check!(
            pairs
                == vec![
                    ("key1".to_string(), "val1".to_string()),
                    ("key2".to_string(), "val2".to_string())
                ]
        );
    }

    #[test]
    fn test_parse_filter_segment_with_whitespaces() {
        let input = "[ key1 = val1, key2=val2]";
        let result = parse_filter_segment(input);
        check!(result.is_ok());
        let (rest, pairs) = result.unwrap();
        check!(rest == "");
        check!(
            pairs
                == vec![
                    ("key1".to_string(), "val1".to_string()),
                    ("key2".to_string(), "val2".to_string())
                ]
        );
    }

    #[test]
    fn test_parse_key_segment() {
        let input = "my_field";
        let result = parse_key_segment(input);
        check!(result.is_ok());
        let (rest, segment) = result.unwrap();
        check!(rest == "");
        check!(segment == Segment::Field(String::from("my_field")));
    }

    #[test]
    fn test_parse_condition() {
        let input = "name=JohnDoe";
        let result = parse_condition(input);
        check!(result.is_ok());
        let (rest, (key, value)) = result.unwrap();
        check!(rest == "");
        check!(key == "name");
        check!(value == "JohnDoe");
    }

    #[test]
    fn test_parse_value() {
        let input = "SomeValue123";
        let result = parse_value(input);
        check!(result.is_ok());
        let (rest, value) = result.unwrap();
        check!(rest == "");
        check!(value == "SomeValue123");
    }

    #[test]
    fn test_parse_ident() {
        let input = "field_name-1";
        let result = parse_ident(input);
        check!(result.is_ok());
        let (rest, ident) = result.unwrap();
        check!(rest == "");
        check!(ident == "field_name-1");
    }

    #[test]
    fn test_parse_path_with_whitespaces() {
        let input = "/ a / b/ [ id = foo ] /c ";
        let result = parse_path(input);
        check!(result.is_ok());
        let (rest, spath) = result.unwrap();
        check!(rest == "");
        check!(spath.segments.len() == 4);
        check!(spath.segments[0] == Segment::Field(String::from(" a ")));
        check!(spath.segments[1] == Segment::Field(String::from(" b")));
        assert!(let Segment::Filter(filter) = &spath.segments[2]);
        check!(filter.pairs().collect::<Vec<_>>() == [("id", "foo")]);
        check!(spath.segments[3] == Segment::Field(String::from("c ")));
    }

    #[test]
    fn test_parse_empty_path() {
        let input = "";
        let result = parse_path(input);

        assert!(let Ok((rest, spath)) = result);

        check!(rest == "");
        check!(spath.segments.len() == 0);
    }

    #[test]
    fn test_parse_path_with_single_slash() {
        let input = "/";
        let result = parse_path(input);

        assert!(let Ok((rest, spath)) = result);

        check!(rest == "");
        check!(spath.segments.len() == 1);
        check!(spath.segments[0] == Segment::Field(String::from("")));
    }

    #[test]
    fn test_parse_path_with_only_filters() {
        let input = "/[key=val]/[id=123]";
        let result = parse_path(input);
        check!(result.is_ok());
        let (rest, spath) = result.unwrap();
        check!(rest == "");
        check!(spath.segments.len() == 2);
        check!(
            spath.segments[0]
                == Segment::Filter(vec![("key".to_string(), "val".to_string())].into())
        );
        check!(
            spath.segments[1]
                == Segment::Filter(vec![("id".to_string(), "123".to_string())].into())
        );
    }

    #[test]
    fn test_parse_path_with_indexes() {
        let input = "/array/0/item";
        let result = parse_path(input);
        check!(result.is_ok());
        let (rest, spath) = result.unwrap();
        check!(rest == "");
        check!(spath.segments.len() == 3);
        check!(spath.segments[0] == Segment::Field(String::from("array")));
        check!(spath.segments[1] == Segment::Field(String::from("0")));
        check!(spath.segments[2] == Segment::Field(String::from("item")));
    }

    #[test]
    fn test_parse_invalid_path() {
        let input = "invalid_path";
        let result = parse_path(input);
        check!(result.is_err());
    }

    #[test]
    fn test_parse_invalid_filter() {
        let input = "[keyval]";
        let result = parse_filter_segment(input);
        check!(result.is_err());
    }

    #[test]
    fn test_parse_filter_with_invalid_condition() {
        let input = "[key=val,invalidcondition]";
        let result = parse_filter_segment(input);
        check!(result.is_err());
    }

    #[test]
    fn test_parse_filter_with_empty_condition() {
        let input = "[]";
        let result = parse_filter_segment(input);
        check!(result.is_err());
    }

    #[test]
    fn test_parse_path_with_escaped_slash() {
        let input = "/foo/a~1b/bar";
        let result = parse_path(input);
        assert!(let Ok((rest, spath)) = result);

        check!(rest == "");
        check!(spath.segments.len() == 3);
        check!(spath.segments[0] == Segment::Field(String::from("foo")));
        check!(spath.segments[1] == Segment::Field(String::from("a/b")));
        check!(spath.segments[2] == Segment::Field(String::from("bar")));
    }

    #[test]
    fn test_parse_path_with_escaped_tilde() {
        let input = "/foo/a~0b/bar";
        let result = parse_path(input);
        assert!(let Ok((rest, spath)) = result);

        check!(rest == "");
        check!(spath.segments.len() == 3);
        check!(spath.segments[0] == Segment::Field(String::from("foo")));
        check!(spath.segments[1] == Segment::Field(String::from("a~b")));
        check!(spath.segments[2] == Segment::Field(String::from("bar")));
    }

    #[test]
    fn test_parse_path_with_multiple_escaped_chars() {
        let input = "/~0foo~1bar/~1baz~0qux";
        let result = parse_path(input);
        assert!(let Ok((rest, spath)) = result);

        check!(rest == "");
        check!(spath.segments.len() == 2);
        check!(spath.segments[0] == Segment::Field(String::from("~foo/bar")));
        check!(spath.segments[1] == Segment::Field(String::from("/baz~qux")));
    }

    #[test]
    fn test_parse_path_with_multiple_slashes() {
        let input = "/foo//bar";
        let result = parse_path(input);

        assert!(let Ok((rest, spath)) = result);
        check!(rest == "");
        check!(spath.segments.len() == 3);
        check!(spath.segments[0] == Segment::Field(String::from("foo")));
        check!(spath.segments[1] == Segment::Field(String::from("")));
        check!(spath.segments[2] == Segment::Field(String::from("bar")));
    }
}
