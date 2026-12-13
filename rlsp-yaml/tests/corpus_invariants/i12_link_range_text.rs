use std::path::Path;

use rlsp_yaml::decorators::document_links::find_document_links;
use rlsp_yaml_parser::{Node, ScalarStyle, Span};
use tower_lsp::lsp_types::{DocumentLink, Position, Url};

/// The source under the range of a URL link writes the URL the link opens
/// (LSP 3.17, Document Link Request: `range` is the range the link applies
/// to, `target` the URI it points to).
///
/// The characters the source writes are found without the code that places
/// the links: in a plain or block scalar they are the source text itself, in a
/// quoted scalar the value the parser loads from that text between quotes.
/// In a double-quoted scalar the source must also show the URL: under the
/// range, a backslash starts `\/` or an escaped line break and nothing else
/// (YAML 1.2.2 section 5.7; every other escape writes a code for its
/// character).
/// Links of `!include` nodes cover the node, not a URL, and are not checked.
pub fn check_i12_link_range_text(_path: &Path, text: &str) -> Result<(), String> {
    let Ok(docs) = rlsp_yaml_parser::loader::load(text) else {
        return Ok(()); // invalid YAML has no links
    };
    let mut scalars = Vec::new();
    for doc in &docs {
        collect_scalars(&doc.root, &mut scalars);
    }
    find_document_links(&docs, text, None)
        .iter()
        .filter(|link| link.tooltip.is_none())
        .try_for_each(|link| check_link(link, text, &scalars))
}

fn check_link(
    link: &DocumentLink,
    text: &str,
    scalars: &[(Span, ScalarStyle)],
) -> Result<(), String> {
    let range = link.range;
    let (Some(start), Some(end)) = (offset_of(text, range.start), offset_of(text, range.end))
    else {
        return Err(format!("link range {range:?} is not in the text"));
    };
    let source = text
        .get(start..end)
        .ok_or_else(|| format!("link range {range:?} ends before it starts"))?;
    let style = scalars
        .iter()
        .find(|(loc, _)| loc.start as usize <= start && end <= loc.end as usize)
        .map(|(_, style)| *style)
        .ok_or_else(|| format!("link range {range:?} is in no scalar"))?;
    if style == ScalarStyle::DoubleQuoted
        && let Some(escape) = hiding_escape(source)
    {
        return Err(format!(
            "link range {range:?} covers the escape {escape:?}, which hides the character it writes"
        ));
    }
    let written = written_characters(source, style)?;
    if written.contains(char::is_whitespace) {
        return Err(format!(
            "link range {range:?} covers white space: {written:?}"
        ));
    }
    let opened = Url::parse(&written)
        .map_err(|e| format!("the text {written:?} under link range {range:?} is no URL: {e}"))?;
    if Some(&opened) == link.target.as_ref() {
        Ok(())
    } else {
        Err(format!(
            "link range {range:?} covers {written:?} but the link opens {:?}",
            link.target.as_ref().map(Url::as_str)
        ))
    }
}

/// The first backslash of `source`, a part of a double-quoted scalar, that
/// starts something other than `\/` or an escaped line break, with the
/// character after it.
fn hiding_escape(source: &str) -> Option<&str> {
    let mut rest = source;
    while let Some(at) = rest.find('\\') {
        let after = rest.get(at + 1..).unwrap_or("");
        let next = after.chars().next();
        if !matches!(next, Some('/' | '\n' | '\r')) {
            let end = at + 1 + next.map_or(0, char::len_utf8);
            return rest.get(at..end);
        }
        rest = after.get(1..).unwrap_or("");
    }
    None
}

/// The characters that `source`, a part of a scalar of `style`, writes.
fn written_characters(source: &str, style: ScalarStyle) -> Result<String, String> {
    let quoted = match style {
        ScalarStyle::SingleQuoted => format!("'{source}'"),
        ScalarStyle::DoubleQuoted => format!("\"{source}\""),
        ScalarStyle::Plain | ScalarStyle::Literal(_) | ScalarStyle::Folded(_) => {
            return Ok(source.to_owned());
        }
    };
    let docs = rlsp_yaml_parser::loader::load(&quoted)
        .map_err(|e| format!("the quoted text {quoted:?} does not load: {e}"))?;
    match docs.first().map(|doc| &doc.root) {
        Some(Node::Scalar { value, .. }) => Ok(value.clone()),
        _ => Err(format!("the quoted text {quoted:?} is no scalar")),
    }
}

fn collect_scalars(node: &Node<Span>, out: &mut Vec<(Span, ScalarStyle)>) {
    match node {
        Node::Scalar { style, loc, .. } => out.push((*loc, *style)),
        Node::Mapping { entries, .. } => {
            for (key, value) in entries {
                collect_scalars(key, out);
                collect_scalars(value, out);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                collect_scalars(item, out);
            }
        }
        Node::Alias { .. } => {}
    }
}

/// The byte offset of `position` in `text`, with lines that end at `\n`,
/// `\r\n` or a lone `\r` and columns in code points. `None` if the position is
/// past the end of its line or of the text.
fn offset_of(text: &str, position: Position) -> Option<usize> {
    let mut line = 0;
    let mut column = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((offset, ch)) = chars.next() {
        if (line, column) == (position.line, position.character) {
            return Some(offset);
        }
        let breaks = ch == '\n' || (ch == '\r' && chars.peek().is_none_or(|(_, c)| *c != '\n'));
        if breaks {
            if line == position.line {
                return None;
            }
            line += 1;
            column = 0;
        } else {
            column += 1;
        }
    }
    ((line, column) == (position.line, position.character)).then_some(text.len())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn check(text: &str) -> Result<(), String> {
        check_i12_link_range_text(Path::new("test.yaml"), text)
    }

    #[rstest]
    #[case::plain("k: see https://example.com.\n")]
    #[case::single_quoted("k: 'it''s https://example.com'\n")]
    #[case::double_quoted_after_an_escape("k: \"\\x41 https://example.com\"\n")]
    #[case::double_quoted_across_an_escaped_line_break("k: \"https://example.com/a\\\n  b\"\n")]
    #[case::double_quoted_with_escaped_slashes("k: \"https:\\/\\/example.com\\/a\"\n")]
    #[case::double_quoted_with_a_hidden_escape_gets_no_link("k: \"https:\\x2f\\x2fexample.com\"\n")]
    #[case::backslash_in_a_single_quoted_scalar("k: 'https://example.com/a b\\x41'\n")]
    #[case::literal("k: |\n  a https://example.com\n  https://example.org b\n")]
    #[case::folded_with_crlf("k: >\r\n  a https://example.com\r\n  b\r\n")]
    #[case::include_is_not_checked("k: !include https://example.com/a.yaml\n")]
    #[case::no_link("k: v\n")]
    fn a_link_over_its_url_passes(#[case] text: &str) {
        assert_eq!(check(text), Ok(()));
    }

    fn link(start: (u32, u32), end: (u32, u32), target: &str) -> DocumentLink {
        DocumentLink {
            range: tower_lsp::lsp_types::Range::new(
                Position::new(start.0, start.1),
                Position::new(end.0, end.1),
            ),
            target: Some(Url::parse(target).unwrap()),
            tooltip: None,
            data: None,
        }
    }

    #[rstest]
    #[case::range_of_the_whole_block_scalar(
        "k: |\n  a https://example.com\n",
        link((0, 3), (1, 21), "https://example.com"),
        "white space"
    )]
    #[case::range_one_character_short(
        "k: https://example.com\n",
        link((0, 3), (0, 21), "https://example.com"),
        "but the link opens"
    )]
    #[case::range_past_the_end_of_its_line(
        "k: https://example.com\n",
        link((0, 3), (0, 99), "https://example.com"),
        "not in the text"
    )]
    #[case::range_past_the_end_of_the_text(
        "k: https://example.com\n",
        link((7, 0), (7, 5), "https://example.com"),
        "not in the text"
    )]
    #[case::range_outside_every_scalar(
        "# https://example.com\nk: v\n",
        link((0, 2), (0, 21), "https://example.com"),
        "in no scalar"
    )]
    #[case::range_over_a_hidden_slash(
        "k: \"https:\\x2f\\x2fexample.com\"\n",
        link((0, 4), (0, 29), "https://example.com"),
        "hides the character"
    )]
    #[case::range_over_a_hidden_letter_after_escaped_slashes(
        "k: \"https:\\/\\/example.com\\/\\x61\"\n",
        link((0, 4), (0, 32), "https://example.com/a"),
        "hides the character"
    )]
    #[case::range_over_an_escaped_backslash_and_a_slash(
        "k: \"https://example.com/a\\\\/b\"\n",
        link((0, 4), (0, 29), "https://example.com/a"),
        "hides the character"
    )]
    #[case::target_other_than_the_text(
        "k: https://example.com\n",
        link((0, 3), (0, 22), "https://evil.example"),
        "but the link opens"
    )]
    fn a_link_that_does_not_cover_its_url_fails(
        #[case] text: &str,
        #[case] link: DocumentLink,
        #[case] reason: &str,
    ) {
        let docs = rlsp_yaml_parser::loader::load(text).unwrap();
        let mut scalars = Vec::new();
        collect_scalars(&docs[0].root, &mut scalars);

        let result = check_link(&link, text, &scalars);

        let message = result.expect_err("the link is wrong");
        assert!(message.contains(reason), "{message}");
    }
}
