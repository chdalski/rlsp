// SPDX-License-Identifier: MIT

use std::borrow::Cow;

use rlsp_yaml_parser::Span;
use rlsp_yaml_parser::node::Node;

use super::options::{Print, SecondaryHandle};
use super::scalar_render::is_core_schema_tag;

/// The tag the Core schema gives a mapping that has none.
const MAPPING_TAG: &str = "tag:yaml.org,2002:map";
/// The tag the Core schema gives a sequence that has none.
const SEQUENCE_TAG: &str = "tag:yaml.org,2002:seq";
/// The Core schema tag of a set.
const SET_TAG: &str = "tag:yaml.org,2002:set";
/// The Core schema tag of null.
const NULL_TAG: &str = "tag:yaml.org,2002:null";
/// The Core schema tag of a string.
const STR_TAG: &str = "tag:yaml.org,2002:str";

/// The tag of `node` as the loader resolved it.
fn resolved_tag(node: &Node<Span>) -> Option<&str> {
    match node {
        Node::Scalar { tag, .. } | Node::Mapping { tag, .. } | Node::Sequence { tag, .. } => {
            tag.as_deref()
        }
        Node::Alias { .. } => None,
    }
}

/// Whether the empty scalar `node` prints a tag in place of its text.  An
/// empty scalar resolves to no tag by its text alone, so `tag_text` needs no
/// tag to compare with.
pub(super) fn empty_scalar_prints_tag(node: &Node<Span>, print: Print<'_>) -> bool {
    tag_text(node, print, || "").is_some()
}

/// Whether `node` is a set (`!!set`), whose members print as `? key`.
pub(super) fn is_set(node: &Node<Span>) -> bool {
    resolved_tag(node) == Some(SET_TAG)
}

/// The text of the tag `node` prints, if it prints one.  The one place that
/// decides whether a tag prints and how it is spelled.
///
/// A written tag prints as it stands in the source, so a shorthand keeps the
/// handle its `%TAG` line declares; a tag the schema added prints nothing,
/// except the null tag of a scalar printed as `""` (see `unwritten_tag`).
/// With `format_remove_redundant_tags` a written tag that says nothing is
/// dropped (see `says_nothing`).  `untagged` gives the tag the printed text of
/// `node` resolves to without a tag of its own.
///
/// The loader keeps the span of a written tag and none for a tag the schema
/// added.  The text at the span is the tag only where the node is as loaded:
/// a caller that removes or changes the tag of a node removes its span too.  Where the text at the span is no tag — out of the
/// source, not starting with `!`, or holding white space or a line break —
/// the tag prints in its verbatim form, which means the same under every
/// `%TAG` line.  The loader resolves a bare `!` to a Core schema tag, so the
/// verbatim form is never the invalid `!<!>`.
pub(super) fn tag_text<'a>(
    node: &Node<Span>,
    print: Print<'a>,
    untagged: impl FnOnce() -> &'static str,
) -> Option<Cow<'a, str>> {
    let tag = resolved_tag(node)?;
    let Some(span) = node.tag_loc() else {
        return unwritten_tag(tag, print, untagged);
    };
    let written = print
        .tree
        .source
        .get(span.start as usize..span.end as usize)
        .filter(|text| text.starts_with('!') && !text.contains([' ', '\t', '\r', '\n']));
    if print.options.format_remove_redundant_tags && says_nothing(node, tag, written, untagged) {
        return None;
    }
    Some(written.map_or_else(|| Cow::Owned(format!("!<{tag}>")), Cow::Borrowed))
}

/// The tag the schema gave a node, where its printed text would load to
/// another one: an empty plain scalar prints as `""` in a flow sequence, which
/// reads as a string, so its null tag is spelled out.  That tag is `!!null`
/// where `!!` is the Core schema handle, and the verbatim form below a
/// `%TAG !!` line that gives the handle another meaning.
///
/// Only the null tag is spelled: other text that a reader resolves apart from
/// the Core schema (`yes` in YAML 1.1, a merge key `<<`) prints as written,
/// with no tag nobody wrote.
fn unwritten_tag<'a>(
    tag: &str,
    print: Print<'_>,
    untagged: impl FnOnce() -> &'static str,
) -> Option<Cow<'a, str>> {
    (tag == NULL_TAG && untagged() == STR_TAG).then(|| match print.secondary() {
        SecondaryHandle::Core => Cow::Borrowed("!!null"),
        SecondaryHandle::Redefined => Cow::Owned(format!("!<{NULL_TAG}>")),
    })
}

/// Whether the written tag of `node`, which resolved to `tag`, says nothing
/// the node does not say without it.
///
/// - A scalar: a Core schema tag that the printed scalar resolves to anyway
///   (`!!str hello`, `!!int 1`).  An empty scalar keeps its tag, which stands
///   in for its text.
/// - A collection: the tag of its own kind (`!!map`, `!!seq`).  The bare `!`
///   is kept: the loader resolves it to the kind's tag, and only its text
///   tells the collection from one written without a tag.
fn says_nothing(
    node: &Node<Span>,
    tag: &str,
    written: Option<&str>,
    untagged: impl FnOnce() -> &'static str,
) -> bool {
    match node {
        Node::Scalar { value, .. } => {
            is_core_schema_tag(tag) && !value.is_empty() && untagged() == tag
        }
        Node::Mapping { .. } | Node::Sequence { .. } => written != Some("!") && untagged() == tag,
        Node::Alias { .. } => false,
    }
}

/// Whether the tag of `node` stands before its anchor in the source.  Without
/// both positions the anchor comes first.
fn tag_is_written_first(node: &Node<Span>) -> bool {
    matches!(
        (node.tag_loc(), node.anchor_loc()),
        (Some(tag), Some(anchor)) if tag.start < anchor.start
    )
}

/// The anchor and the tag `node` prints, in the order written and with a space
/// between them: `&anchor !tag`, `!tag &anchor`, or one of them.  `None` when
/// it prints neither.  `untagged` is as for `tag_text`.
pub(super) fn properties(
    node: &Node<Span>,
    print: Print<'_>,
    untagged: impl FnOnce() -> &'static str,
) -> Option<String> {
    let anchor = node.anchor().map(|name| format!("&{name}"));
    match (anchor, tag_text(node, print, untagged)) {
        (Some(anchor), Some(tag)) if tag_is_written_first(node) => Some(format!("{tag} {anchor}")),
        (Some(anchor), Some(tag)) => Some(format!("{anchor} {tag}")),
        (Some(anchor), None) => Some(anchor),
        (None, Some(tag)) => Some(tag.into_owned()),
        (None, None) => None,
    }
}

/// The properties the collection `node` prints (see `properties`).
pub(super) fn collection_properties(node: &Node<Span>, print: Print<'_>) -> Option<String> {
    properties(node, print, || match node {
        Node::Mapping { .. } => MAPPING_TAG,
        Node::Sequence { .. } => SEQUENCE_TAG,
        Node::Scalar { .. } | Node::Alias { .. } => "",
    })
}

#[cfg(test)]
mod tests {
    use rlsp_yaml_parser::load;
    use rstest::rstest;

    use super::*;
    use crate::editing::formatter::options::Tree;
    use crate::editing::formatter::{Directives, YamlFormatOptions};

    /// The root of the one document of `yaml`.
    fn root_of(yaml: &str) -> Node<Span> {
        let mut documents = load(yaml).unwrap();
        documents.remove(0).root
    }

    /// The tag `tag_text` prints for the root of `loaded_from`, read against
    /// `source`.
    fn printed_tag(loaded_from: &str, source: &str) -> Option<String> {
        let node = root_of(loaded_from);
        let options = YamlFormatOptions::default();
        let tree = Tree::of(&node, source);
        let print = Print {
            options: &options,
            tree: &tree,
            directives: Directives::NONE,
        };
        tag_text(&node, print, || "").map(Cow::into_owned)
    }

    #[rstest]
    #[case::shorthand_with_an_escape("!e!a%21b c", "!e!a%21b")]
    #[case::verbatim("!<tag:x> c", "!<tag:x>")]
    #[case::non_specific("! c", "!")]
    #[case::non_specific_on_a_collection("! [c]", "!")]
    fn written_tag_prints_as_written(#[case] yaml: &str, #[case] expected: &str) {
        let yaml = if yaml.starts_with("!e!") {
            format!("%TAG !e! tag:x.com:\n---\n{yaml}\n")
        } else {
            format!("{yaml}\n")
        };
        assert_eq!(printed_tag(&yaml, &yaml).as_deref(), Some(expected));
    }

    // A span that does not fit the source gives no tag text: the tag prints in
    // its verbatim form, which loads the same under every `%TAG` line.  The
    // loader resolves a bare `!`, so the verbatim form is never `!<!>`.
    #[rstest]
    #[case::span_past_the_end("!!str x\n", "", "!<tag:yaml.org,2002:str>")]
    #[case::span_inside_a_multi_byte_character(
        "!!str x\n",
        "\u{e9}\u{e9}\u{e9}",
        "!<tag:yaml.org,2002:str>"
    )]
    #[case::text_not_starting_with_the_tag_indicator(
        "!!str x\n",
        "abcdefg",
        "!<tag:yaml.org,2002:str>"
    )]
    #[case::text_with_a_space("!!str x\n", "! a b x", "!<tag:yaml.org,2002:str>")]
    #[case::text_with_a_tab("!!str x\n", "!a\tb x", "!<tag:yaml.org,2002:str>")]
    #[case::text_with_a_line_break("!!str x\n", "!a\nb x", "!<tag:yaml.org,2002:str>")]
    #[case::text_with_a_carriage_return("!!str x\n", "!a\rb x", "!<tag:yaml.org,2002:str>")]
    #[case::non_specific_scalar("! x\n", "x", "!<tag:yaml.org,2002:str>")]
    #[case::non_specific_mapping("! {a: 1}\n", "{", "!<tag:yaml.org,2002:map>")]
    #[case::non_specific_sequence("! [a]\n", "[", "!<tag:yaml.org,2002:seq>")]
    fn tag_whose_span_does_not_fit_the_source_prints_verbatim(
        #[case] loaded_from: &str,
        #[case] source: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(printed_tag(loaded_from, source).as_deref(), Some(expected));
    }

    #[test]
    fn tag_the_schema_added_prints_nothing() {
        assert_eq!(printed_tag("x\n", "x\n"), None);
        assert_eq!(printed_tag("{a: 1}\n", "{a: 1}\n"), None);
    }
}
