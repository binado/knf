//! Splitting a string value into literal text and reference bodies.

use std::borrow::Cow;

/// What a string value holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scanned<'a> {
    /// No reference: the text, with each `$$` unescaped.
    Plain(Cow<'a, str>),
    /// Exactly one reference and nothing else: its raw body.
    Whole(&'a str),
    /// References, well formed or not, possibly among literal text.
    Template(Vec<Piece<'a>>),
}

/// One span of a [`Scanned::Template`]. `Ref` bodies are left unparsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece<'a> {
    Literal(&'a str),
    Ref(&'a str),
    Malformed(ScanError),
}

/// A reference the scanner cannot delimit or accept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScanError {
    /// `${` with no `}` after it.
    #[error("unterminated `${{` at offset {offset}")]
    Unterminated { offset: usize },
    /// A body too large for the expression parser.
    #[error("expression exceeds {MAX_BYTES} bytes at offset {offset}")]
    TooLong { offset: usize },
    /// `${}` — a reference to nothing.
    #[error("empty reference `${{}}`")]
    EmptyRef,
}

const MAX_BYTES: usize = 4096;

/// Classifies `s`. A malformed reference becomes [`Piece::Malformed`]; an
/// unterminated one consumes the rest of the string.
pub fn scan(s: &str) -> Scanned<'_> {
    if !s.contains('$') {
        return Scanned::Plain(Cow::Borrowed(s));
    }
    let pieces = pieces(s);
    if let [Piece::Ref(body)] = pieces[..] {
        return Scanned::Whole(body);
    }
    let literals: Option<String> = pieces
        .iter()
        .map(|piece| match piece {
            Piece::Literal(text) => Some(*text),
            Piece::Ref(_) | Piece::Malformed(_) => None,
        })
        .collect();
    match literals {
        Some(text) => Scanned::Plain(Cow::Owned(text)),
        None => Scanned::Template(pieces),
    }
}

fn pieces(s: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut cursor = 0; // where the next `$` is searched from
    let mut literal = 0; // start of the pending literal run

    while let Some(rel) = s[cursor..].find('$') {
        let at = cursor + rel;
        match s.as_bytes().get(at + 1) {
            Some(b'$') => {
                push_literal(&mut pieces, &s[literal..at]);
                pieces.push(Piece::Literal("$"));
                cursor = at + 2;
                literal = cursor;
            }
            Some(b'{') => {
                push_literal(&mut pieces, &s[literal..at]);
                let body_start = at + 2;
                let Some(rel_end) = closing_brace(&s[body_start..]) else {
                    pieces.push(Piece::Malformed(ScanError::Unterminated { offset: at }));
                    literal = s.len();
                    break;
                };
                let body = &s[body_start..body_start + rel_end];
                pieces.push(if body.len() > MAX_BYTES {
                    Piece::Malformed(ScanError::TooLong { offset: at })
                } else if body.is_empty() {
                    Piece::Malformed(ScanError::EmptyRef)
                } else {
                    Piece::Ref(body)
                });
                cursor = body_start + rel_end + 1;
                literal = cursor;
            }
            // A bare `$` is ordinary text.
            _ => cursor = at + 1,
        }
    }
    push_literal(&mut pieces, &s[literal..]);
    pieces
}

/// Ignore braces in strings and keep unsupported constructs in one diagnostic.
fn closing_brace(body: &str) -> Option<usize> {
    let mut quoted = false;
    let mut depth = 0;
    let mut bytes = body.bytes().enumerate();
    while let Some((i, byte)) = bytes.next() {
        match byte {
            b'\\' if quoted => {
                bytes.next();
            }
            b'"' => quoted = !quoted,
            b'{' if !quoted => depth += 1,
            b'}' if !quoted && depth == 0 => return Some(i),
            b'}' if !quoted => depth -= 1,
            _ => {}
        }
    }
    None
}

fn push_literal<'a>(pieces: &mut Vec<Piece<'a>>, s: &'a str) {
    if !s.is_empty() {
        pieces.push(Piece::Literal(s));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(s: &str) -> Piece<'_> {
        Piece::Literal(s)
    }

    fn re(s: &str) -> Piece<'_> {
        Piece::Ref(s)
    }

    fn malformed<'a>(error: ScanError) -> Piece<'a> {
        Piece::Malformed(error)
    }

    fn plain(s: &str) -> Scanned<'_> {
        Scanned::Plain(s.into())
    }

    fn template(s: &str) -> Vec<Piece<'_>> {
        match scan(s) {
            Scanned::Template(pieces) => pieces,
            other => panic!("{s}: {other:?}"),
        }
    }

    #[test]
    fn a_string_without_a_dollar_is_plain_and_borrowed() {
        for s in ["plain text", ""] {
            assert!(matches!(scan(s), Scanned::Plain(Cow::Borrowed(text)) if text == s));
        }
    }

    #[test]
    fn a_whole_string_reference_is_whole() {
        assert_eq!(scan("${db.host}"), Scanned::Whole("db.host"));
        assert_eq!(scan("${env:PORT}"), Scanned::Whole("env:PORT"));
    }

    #[test]
    fn embedded_references_keep_their_surroundings() {
        assert_eq!(
            template("http://${host}:${port}/health"),
            [
                lit("http://"),
                re("host"),
                lit(":"),
                re("port"),
                lit("/health"),
            ]
        );
    }

    #[test]
    fn adjacent_references_have_no_literal_between_them() {
        assert_eq!(template("${a}${b}"), [re("a"), re("b")]);
    }

    #[test]
    fn dollar_dollar_is_a_literal_dollar() {
        assert_eq!(scan("$$"), plain("$"));
        assert_eq!(scan("$${a}"), plain("${a}"));
        assert_eq!(scan("a$$b"), plain("a$b"));
        assert_eq!(template("$$${a}"), [lit("$"), re("a")]);
    }

    #[test]
    fn a_bare_dollar_is_ordinary_text() {
        for s in ["USD $5", "$", "$ {a}", "a$"] {
            assert_eq!(scan(s), plain(s));
        }
    }

    #[test]
    fn malformed_references_are_returned_as_pieces() {
        assert_eq!(
            template("a ${b"),
            [lit("a "), malformed(ScanError::Unterminated { offset: 2 })]
        );
        assert_eq!(template("${}"), [malformed(ScanError::EmptyRef)]);
        assert_eq!(
            template("${a${b}"),
            [malformed(ScanError::Unterminated { offset: 0 })]
        );
    }

    #[test]
    fn braces_and_escaped_quotes_in_strings() {
        assert_eq!(scan(r#"${"a\"}"}"#), Scanned::Whole(r#""a\"}""#));
        assert_eq!(scan("${{a: 1}}"), Scanned::Whole("{a: 1}"));
    }

    #[test]
    fn expression_size_limit() {
        let body = "x".repeat(MAX_BYTES);
        assert_eq!(scan(&format!("${{{body}}}")), Scanned::Whole(&body));
        assert_eq!(
            template(&format!("${{{body}x}}")),
            [malformed(ScanError::TooLong { offset: 0 })]
        );
    }

    #[test]
    fn scanning_continues_around_malformed_references() {
        assert_eq!(
            template("${before} ${} ${after}"),
            [
                re("before"),
                lit(" "),
                malformed(ScanError::EmptyRef),
                lit(" "),
                re("after"),
            ]
        );
        assert_eq!(
            template("${before} ${after"),
            [
                re("before"),
                lit(" "),
                malformed(ScanError::Unterminated { offset: 10 }),
            ]
        );
    }

    #[test]
    fn non_ascii_literals_survive() {
        assert_eq!(
            template("héllo ${who} ☃"),
            [lit("héllo "), re("who"), lit(" ☃")]
        );
    }
}
