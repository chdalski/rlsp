// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Document, Span};

use crate::parser::parse_yaml_with_limit;

/// Whether `after_text`, the text an edit leaves, loads to the same data and
/// holds the same comments as the text before the edit.
///
/// `before` are the documents loaded from `before_text`.  The same data: as
/// many documents, and in each the same nodes with the same tags, anchors,
/// values and alias names, in the same order; style and position do not
/// count.  The same comments: the same comment texts, each as often.
///
/// `false` whenever that is not shown: `after_text` does not load within
/// `max_nesting_depth`, or a comment's span does not fit its text.  The caller
/// then offers no edit.
pub(super) fn keeps_data_and_comments(
    before: &[Document<Span>],
    before_text: &str,
    after_text: &str,
    max_nesting_depth: usize,
) -> bool {
    let after = parse_yaml_with_limit(after_text, max_nesting_depth);
    after.diagnostics.is_empty()
        && before.len() == after.documents.len()
        && before
            .iter()
            .zip(&after.documents)
            .all(|(a, b)| same_node(&a.root, &b.root))
        && comment_texts(before, before_text)
            .zip(comment_texts(&after.documents, after_text))
            .is_some_and(|(a, b)| a == b)
}

/// Whether two nodes are the same data.  A pair of lists is walked only when
/// both are as long, so that no entry at the end goes uncompared.
fn same_node(a: &Node<Span>, b: &Node<Span>) -> bool {
    match (a, b) {
        (
            Node::Scalar {
                value: value_a,
                tag: tag_a,
                ..
            },
            Node::Scalar {
                value: value_b,
                tag: tag_b,
                ..
            },
        ) => tag_a == tag_b && a.anchor() == b.anchor() && value_a == value_b,
        (
            Node::Mapping {
                entries: entries_a,
                tag: tag_a,
                ..
            },
            Node::Mapping {
                entries: entries_b,
                tag: tag_b,
                ..
            },
        ) => {
            tag_a == tag_b
                && a.anchor() == b.anchor()
                && entries_a.len() == entries_b.len()
                && entries_a
                    .iter()
                    .zip(entries_b)
                    .all(|((key_a, value_a), (key_b, value_b))| {
                        same_node(key_a, key_b) && same_node(value_a, value_b)
                    })
        }
        (
            Node::Sequence {
                items: items_a,
                tag: tag_a,
                ..
            },
            Node::Sequence {
                items: items_b,
                tag: tag_b,
                ..
            },
        ) => {
            tag_a == tag_b
                && a.anchor() == b.anchor()
                && items_a.len() == items_b.len()
                && items_a
                    .iter()
                    .zip(items_b)
                    .all(|(item_a, item_b)| same_node(item_a, item_b))
        }
        (Node::Alias { name: name_a, .. }, Node::Alias { name: name_b, .. }) => name_a == name_b,
        _ => false,
    }
}

/// The texts of all comments of `docs` in `text`, sorted.  `None` when a
/// comment's span does not fit `text`.
fn comment_texts<'t>(docs: &[Document<Span>], text: &'t str) -> Option<Vec<&'t str>> {
    let mut texts = docs
        .iter()
        .flat_map(Document::comment_spans)
        .map(|span| text.get(usize::try_from(span.start).ok()?..usize::try_from(span.end).ok()?))
        .collect::<Option<Vec<_>>>()?;
    texts.sort_unstable();
    Some(texts)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use crate::parser::{parse_yaml, parse_yaml_with_limit};

    use super::keeps_data_and_comments;

    /// A nesting limit no test text reaches.
    const DEEP: usize = 64;

    fn same(before: &str, after: &str) -> bool {
        keeps_data_and_comments(&parse_yaml(before).documents, before, after, DEEP)
    }

    #[rstest]
    #[case::another_scalar_style("k: \"v\"\n", "k: 'v'\n")]
    #[case::block_scalar_for_a_quoted_one("k: \"v\"\nm: 1\n", "k: |-\n  v\nm: 1\n")]
    #[case::flow_for_block("k:\n  - 1\n  - 2\n", "k: [1, 2]\n")]
    #[case::other_indentation("k:\n  a: 1\n", "k:\n    a: 1\n")]
    #[case::a_comment_at_another_place("a: 1 # c\nb: 2\n", "# c\na: 1\nb: 2\n")]
    #[case::comments_in_another_order("a: 1 # c\nb: 2 # d\n", "a: 1 # d\nb: 2 # c\n")]
    #[case::anchors_and_aliases("a: &x 1\nb: *x\n", "a: &x 1\nb:   *x\n")]
    #[case::several_documents("a: 1\n---\nb: 2\n", "a: 1\n---\nb: 2\n")]
    fn text_with_the_same_data_and_comments_is_the_same(#[case] before: &str, #[case] after: &str) {
        assert!(same(before, after));
    }

    #[rstest]
    #[case::another_value("k: v\n", "k: w\n")]
    #[case::a_line_break_more_in_the_value("k: \"v\"\n", "k: |\n  v\n")]
    #[case::another_key("k: v\n", "j: v\n")]
    #[case::another_kind("k: v\n", "k: [v]\n")]
    #[case::another_tag("k: !t v\n", "k: v\n")]
    #[case::a_number_as_a_string("k: 1\n", "k: \"1\"\n")]
    #[case::an_empty_string_for_no_value("k: \"\"\n", "k:\n")]
    #[case::another_anchor("k: &a v\n", "k: &b v\n")]
    #[case::no_anchor("k: &a v\n", "k: v\n")]
    #[case::another_alias("a: &x 1\nb: &y 1\nc: *x\n", "a: &x 1\nb: &y 1\nc: *y\n")]
    #[case::a_value_for_an_alias("a: &x 1\nb: *x\n", "a: &x 1\nb: 1\n")]
    #[case::entries_in_another_order("a: 1\nb: 2\n", "b: 2\na: 1\n")]
    #[case::the_last_entry_missing("a: 1\nb: 2\n", "a: 1\n")]
    #[case::one_entry_more("a: 1\n", "a: 1\nb: 2\n")]
    #[case::the_last_item_missing("- 1\n- 2\n", "- 1\n")]
    #[case::one_item_more("- 1\n", "- 1\n- 2\n")]
    #[case::the_last_document_missing("a: 1\n---\nb: 2\n", "a: 1\n")]
    #[case::one_document_more("a: 1\n", "a: 1\n---\nb: 2\n")]
    #[case::the_last_comment_missing("a: 1 # c\nb: 2 # d\n", "a: 1 # c\nb: 2\n")]
    #[case::one_comment_more("a: 1\n", "a: 1 # c\n")]
    #[case::a_comment_twice("a: 1 # c\nb: 2\n", "a: 1 # c\nb: 2 # c\n")]
    #[case::a_comment_once_for_twice("a: 1 # c\nb: 2 # c\n", "a: 1 # c\nb: 2\n")]
    #[case::another_comment_text("a: 1 # c\n", "a: 1 # d\n")]
    #[case::a_comment_as_content("k: v\n# c\n", "k: |-\n  v\n  # c\n")]
    #[case::text_that_does_not_load("k: v\n", "k: [v\n")]
    fn text_with_other_data_or_comments_is_not_the_same(#[case] before: &str, #[case] after: &str) {
        assert!(!same(before, after));
    }

    // A text nested deeper than the limit does not load: nothing is shown, so
    // the answer is "not the same", though the data did not change.
    #[test]
    fn text_nested_deeper_than_the_limit_is_not_the_same() {
        let text = "a:\n  b:\n    c: 1\n";
        let limit = (1..DEEP)
            .find(|&limit| parse_yaml_with_limit(text, limit).diagnostics.is_empty())
            .expect("the text loads within some limit");
        let before = parse_yaml(text).documents;

        assert!(keeps_data_and_comments(&before, text, text, limit));
        assert!(keeps_data_and_comments(&before, text, text, limit + 1));
        assert!(!keeps_data_and_comments(&before, text, text, limit - 1));
    }

    // The comments of the documents are read from the text they were loaded
    // from; a text they do not fit shows nothing.
    #[test]
    fn a_comment_span_off_its_text_is_not_the_same() {
        let before = parse_yaml("a: 1 # a long comment\n").documents;

        assert!(!keeps_data_and_comments(&before, "a: 1\n", "a: 1\n", DEEP));
    }
}
