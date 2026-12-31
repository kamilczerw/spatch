use super::{Segment, parser};

/// Selects an array item by the values of its fields, as in `/items/[id=foo]`.
///
/// ```rust
/// use spatch::path::Filter;
///
/// let filter = Filter::new([("id", "a,b"), ("type", "quest")]);
///
/// assert_eq!(filter.to_string(), "[id='a,b',type=quest]");
/// assert_eq!(filter.pairs().collect::<Vec<_>>(), [("id", "a,b"), ("type", "quest")]);
/// ```
///
/// Two filters are equal when they are written the same way. How a filter is written can change
/// what it selects: `[id='11']` never selects a number, and `[id=11]` does.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Filter {
    conditions: Vec<Condition>,
    /// The filter as it appears in a path. A filter that was read is printed unchanged.
    source: String,
}

/// One `name=value` pair of a [`Filter`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Condition {
    pub(crate) name: String,
    pub(crate) value: Literal,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Literal {
    /// Only matches a string with this content.
    Quoted(String),
    /// Matches any scalar with this text, or else what version 0.7 matched.
    Unquoted {
        text: String,
        /// The text as 0.7 read it, without decoding `~0` and `~1`.
        text_0_7: String,
    },
}

impl Filter {
    /// Builds a filter from `(field name, value)` pairs, quoting only what needs it.
    ///
    /// ```rust
    /// use spatch::path::Filter;
    ///
    /// assert_eq!(Filter::new([("id", "11")]).to_string(), "[id=11]");
    /// assert_eq!(Filter::new([("item id", "")]).to_string(), "['item id'='']");
    /// ```
    pub fn new(pairs: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>) -> Self {
        let conditions: Vec<_> = pairs
            .into_iter()
            .map(|(name, value)| Condition {
                name: name.into(),
                value: Literal::new(value.into()),
            })
            .collect();
        let written: Vec<_> = conditions.iter().map(Condition::to_string).collect();

        Filter {
            source: parser::escape_token(&format!("[{}]", written.join(","))),
            conditions,
        }
    }

    /// Reads a filter as it appears in a path, or returns `None` if it isn't one.
    pub(super) fn parse(source: &str) -> Option<Self> {
        Some(Filter {
            conditions: parse_conditions(source)?,
            source: source.to_string(),
        })
    }

    /// The `(field name, value)` pairs, in the order written.
    ///
    /// ```rust
    /// use spatch::path::Filter;
    ///
    /// let filter = Filter::new([("id", "foo")]);
    /// assert_eq!(filter.pairs().next(), Some(("id", "foo")));
    /// ```
    pub fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.conditions
            .iter()
            .map(|c| (c.name.as_str(), c.value.text()))
    }

    pub(crate) fn conditions(&self) -> &[Condition] {
        &self.conditions
    }

    /// The object member this filter names if it is applied to an object (RFC 6901, section 4).
    ///
    /// ```text
    /// /[id=x]    -> "[id=x]"
    /// /[id=a~b]  -> None, `~b` is not allowed in a JSON Pointer
    /// /[id=a/b]  -> None, these are two tokens, see `tokens`
    /// ```
    pub(crate) fn member_name(&self) -> Option<String> {
        match self.tokens()?.as_slice() {
            [_] => parser::unescape_token(&self.source),
            _ => None,
        }
    }

    /// Whether the filter contains an unescaped `/`, which only version 0.7 wrote.
    pub(crate) fn spans_tokens(&self) -> bool {
        self.source.contains('/')
    }

    /// The path segments that a JSON Pointer reader sees in this filter, or `None` if it is not a
    /// valid JSON Pointer.
    ///
    /// ```text
    /// [id=a/b] -> "[id=a", "b]"
    /// ```
    pub(crate) fn tokens(&self) -> Option<Vec<Segment>> {
        self.source.split('/').map(parser::parse_token).collect()
    }
}

impl From<Vec<(String, String)>> for Filter {
    fn from(pairs: Vec<(String, String)>) -> Self {
        Filter::new(pairs)
    }
}

/// Writes the filter as it appears in a path, so with `~` and `/` escaped.
impl std::fmt::Display for Filter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.source)
    }
}

impl std::fmt::Display for Condition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match parser::parse_ident(&self.name) {
            Ok(("", name)) => f.write_str(name)?,
            _ => f.write_str(&quote(&self.name))?,
        }
        f.write_str("=")?;
        match &self.value {
            Literal::Quoted(text) => f.write_str(&quote(text)),
            Literal::Unquoted { text, .. } => f.write_str(text),
        }
    }
}

impl Literal {
    fn new(text: String) -> Self {
        if needs_quotes(&text) {
            Literal::Quoted(text)
        } else {
            Literal::Unquoted {
                text_0_7: text.clone(),
                text,
            }
        }
    }

    pub(crate) fn text(&self) -> &str {
        match self {
            Literal::Quoted(text) | Literal::Unquoted { text, .. } => text,
        }
    }
}

/// Whether `value` would read back differently, or not at all, without quotes.
///
/// Values with `/` or `~` are quoted too. Unquoted, they would also select what version 0.7 read:
/// `[id=a~1b]` can mean the ID `a/b` or the ID `a~1b`, `[id='a~1b']` is always `a/b`.
///
/// ```text
/// foo, 11, a=b, it's -> false    "", " a", a,b, a]b, 'a', a/b, a~b -> true
/// ```
fn needs_quotes(value: &str) -> bool {
    value.is_empty()
        || value != value.trim()
        || value.contains([',', ']', '/', '~'])
        || value.starts_with(['\'', '"'])
}

/// Writes `text` as an RFC 9535 normalized string literal (section 2.7).
///
/// ```text
/// a,b -> 'a,b'    it's -> 'it\'s'    a\b -> 'a\\b'
/// ```
fn quote(text: &str) -> String {
    let mut quoted = String::from("'");
    for c in text.chars() {
        match c {
            '\'' => quoted.push_str(r"\'"),
            '\\' => quoted.push_str(r"\\"),
            '\u{8}' => quoted.push_str(r"\b"),
            '\u{c}' => quoted.push_str(r"\f"),
            '\n' => quoted.push_str(r"\n"),
            '\r' => quoted.push_str(r"\r"),
            '\t' => quoted.push_str(r"\t"),
            c if c < ' ' => quoted.push_str(&format!(r"\u{:04x}", c as u32)),
            c => quoted.push(c),
        }
    }
    quoted.push('\'');
    quoted
}

/// Reads an RFC 9535 string literal (section 2.3.1.1) at the start of `input`, and returns it
/// with the rest of the input. `~0` and `~1` are decoded first.
///
/// ```text
/// 'a\'b',c -> (a'b, ",c")    "a~1b"] -> (a/b, "]")    'a -> None
/// ```
fn parse_string_literal(input: &str) -> Option<(String, &str)> {
    let mut chars = parser::TokenChars(input);
    let quote = chars.next().filter(|c| matches!(c, '\'' | '"'))?;
    let mut text = String::new();
    loop {
        match chars.next()? {
            c if c == quote => return Some((text, chars.0)),
            '\\' => text.push(match chars.next()? {
                c if c == quote => c,
                c @ ('/' | '\\') => c,
                'b' => '\u{8}',
                'f' => '\u{c}',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'u' => parse_unicode_escape(&mut chars)?,
                _ => return None,
            }),
            c if c < ' ' => return None,
            c => text.push(c),
        }
    }
}

/// Reads what follows `\u`: four hex digits, or a surrogate pair such as `D83C\uDC41`.
fn parse_unicode_escape(chars: &mut parser::TokenChars<'_>) -> Option<char> {
    let first = parse_hex4(chars)?;
    if !(0xD800..0xDC00).contains(&first) {
        // Fails for a low surrogate, which is not a character on its own.
        return char::from_u32(first);
    }
    if chars.next()? != '\\' || chars.next()? != 'u' {
        return None;
    }
    let second = parse_hex4(chars)?;
    if !(0xDC00..0xE000).contains(&second) {
        return None;
    }
    char::from_u32(0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00))
}

fn parse_hex4(chars: &mut parser::TokenChars<'_>) -> Option<u32> {
    (0..4).try_fold(0, |value, _| Some(value * 16 + chars.next()?.to_digit(16)?))
}

/// Reads a whole filter, such as `[ id = foo, 'item type'="a,b" ]`.
fn parse_conditions(source: &str) -> Option<Vec<Condition>> {
    let mut rest = source.trim_start_matches(is_space).strip_prefix('[')?;
    let mut conditions = Vec::new();
    loop {
        let (name, after_name) = parse_name(rest.trim_start_matches(is_space))?;
        let value_start = after_name
            .trim_start_matches(is_space)
            .strip_prefix('=')?
            .trim_start_matches(is_space);
        let (value, after_value) = parse_value(value_start)?;
        conditions.push(Condition { name, value });

        if let Some(next) = after_value.strip_prefix(',') {
            rest = next;
        } else {
            let end = after_value.strip_prefix(']')?;
            return end
                .trim_start_matches(is_space)
                .is_empty()
                .then_some(conditions);
        }
    }
}

fn parse_name(input: &str) -> Option<(String, &str)> {
    parse_string_literal(input).or_else(|| {
        let (rest, name) = parser::parse_ident(input).ok()?;
        Some((name.to_string(), rest))
    })
}

/// Reads a value. The rest starts at the `,` or `]` after it.
///
/// An unquoted value runs up to the next `,` or `]`. It may start with a quote, as in
/// `[name='tis]`, but text that also ends with that quote is a broken string literal:
///
/// ```text
/// 'a,b'] -> a,b    'tis] -> 'tis    '\q'] -> None    'a'b'] -> None
/// ```
fn parse_value(input: &str) -> Option<(Literal, &str)> {
    if let Some((text, rest)) = parse_string_literal(input) {
        let rest = rest.trim_start_matches(is_space);
        if rest.starts_with([',', ']']) {
            return Some((Literal::Quoted(text), rest));
        }
    }

    let end = input.find([',', ']']).filter(|end| *end > 0)?;
    let text_0_7 = input[..end].trim();
    let looks_quoted =
        |quote| text_0_7.len() > 1 && text_0_7.starts_with(quote) && text_0_7.ends_with(quote);
    if looks_quoted('\'') || looks_quoted('"') {
        return None;
    }
    let literal = Literal::Unquoted {
        text: parser::TokenChars(text_0_7).collect(),
        text_0_7: text_0_7.to_string(),
    };
    Some((literal, &input[end..]))
}

/// The whitespace allowed around the parts of a filter.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

#[cfg(test)]
mod tests {
    use assert2::check;

    use super::*;

    fn read(token: &str) -> Option<Vec<(String, String, bool)>> {
        let conditions = parse_conditions(token)?;
        Some(
            conditions
                .into_iter()
                .map(|c| {
                    let quoted = matches!(c.value, Literal::Quoted(_));
                    (c.name, c.value.text().to_string(), quoted)
                })
                .collect(),
        )
    }

    fn one(name: &str, value: &str, quoted: bool) -> Option<Vec<(String, String, bool)>> {
        Some(vec![(name.to_string(), value.to_string(), quoted)])
    }

    #[test]
    fn filter_should_quote_only_what_needs_it() {
        for (value, written) in [
            ("foo", "[id=foo]"),
            ("a=b", "[id=a=b]"),
            ("it's", "[id=it's]"),
            (r"a\b", r"[id=a\b]"),
            ("", "[id='']"),
            (" a", "[id=' a']"),
            ("a/b", "[id='a~1b']"),
            ("a~1b", "[id='a~01b']"),
            ("a\u{a0}", "[id='a\u{a0}']"),
            ("a,b", "[id='a,b']"),
            ("a]b", "[id='a]b']"),
            ("'a'", r"[id='\'a\'']"),
            ("it's,\n\u{1}", r"[id='it\'s,\n\u0001']"),
        ] {
            check!(Filter::new([("id", value)]).to_string() == written);
            check!(read(written).unwrap()[0].1 == value, "{written}");
        }
        check!(Filter::new([("$id", "a")]).to_string() == "['$id'=a]");
    }

    #[test]
    fn string_literals_should_follow_rfc_9535() {
        check!(read(r#"[id="a\"b,\u00e9\uD83C\uDC41\/"]"#) == one("id", "a\"b,é🁁/", true));
        check!(read(r#"[ "item id" = 'x' ]"#) == one("item id", "x", true));

        for invalid in [
            r"['a\x'=b]",
            r"['\uD83C'=b]",
            r"['\uDC41'=b]",
            r"['\u12'=b]",
            "['a\n'=b]",
            r#"['a\"'=b]"#,
        ] {
            check!(read(invalid) == None, "{invalid}");
        }
    }

    #[test]
    fn incomplete_literals_should_be_unquoted_values() {
        check!(read("[id='tis]") == one("id", "'tis", false));
        check!(read("[id='a'b]") == one("id", "'a'b", false));
        check!(read("[id=']") == one("id", "'", false));
    }

    #[test]
    fn broken_literals_should_not_become_unquoted_values() {
        for token in [
            r"[id='\uD83C']",
            r"[id='\q']",
            r#"[id="\'"]"#,
            "[id='a'b']",
            r"[id='a\']",
        ] {
            check!(read(token) == None, "{token}");
        }
    }

    #[test]
    fn filters_should_be_equal_when_they_select_the_same() {
        for value in ["a/b", "a~1b", "a,b", "a", "11", "", "'a'"] {
            let filter = Filter::new([("id", value)]);
            check!(
                Filter::parse(&filter.to_string()) == Some(filter),
                "{value}"
            );
        }
        check!(Filter::parse("[id=11]") != Filter::parse("[id='11']"));
        check!(Filter::parse("[id=a~1b]") != Filter::parse("[id='a~1b']"));
    }

    #[test]
    fn malformed_filters_should_not_be_read() {
        for token in [
            "[]", "[id]", "[id=]", "[=a]", "[id=a", "[id=a,]", "[id=a]b", "id=a",
        ] {
            check!(read(token) == None, "{token}");
        }
    }
}
