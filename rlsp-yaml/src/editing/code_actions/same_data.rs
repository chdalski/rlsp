// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Document, ResolvedTag, Span};

use crate::parser::ReadAs;

/// Whether `after_text`, the text an edit leaves, loads to the same data and
/// holds the same comments as the text before the edit.
///
/// `before` are the documents loaded from `before_text`.  The same data: as
/// many documents, and in each the same nodes with the same tags, anchors,
/// values and alias names, in the same order; style and position do not
/// count.  The same comments: the same comment texts, each as often.
///
/// `after_text` is loaded as `read_as` says, which is how `before_text` was
/// loaded: with its nesting limit, and each document with the schema of its
/// YAML version, so an edit that changes what a scalar reads as is not the
/// same data.
///
/// `false` whenever that is not shown: `after_text` does not load so, or a
/// comment's span does not fit its text.  The caller then offers no edit.
pub(super) fn keeps_data_and_comments(
    before: &[Document<Span>],
    before_text: &str,
    after_text: &str,
    read_as: ReadAs,
) -> bool {
    let after = read_as.parse(after_text);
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

/// Whether `after_text`, the text an edit leaves, loads to the documents
/// before without the entry `removed`, and to nothing else that differs: the
/// same nodes otherwise, the same comments, and for every document the same
/// markers, directives and schema.
///
/// `false` whenever that is not shown, as for [`keeps_data_and_comments`].
pub(super) fn keeps_all_but_the_entry(
    before: &[Document<Span>],
    before_text: &str,
    after_text: &str,
    read_as: ReadAs,
    removed: &Entry,
) -> bool {
    keeps_all_but(
        before,
        before_text,
        after_text,
        read_as,
        Except::TheEntry(removed),
    )
}

/// Whether `after_text`, the text an edit leaves, loads to the documents
/// before with the scalar `key` as a string of the same text and anchor, and
/// to nothing else that differs: the same nodes otherwise, the same comments,
/// and for every document the same markers, directives and schema.
///
/// `false` whenever that is not shown, as for [`keeps_data_and_comments`].
pub(super) fn keeps_all_but_the_key_as_text(
    before: &[Document<Span>],
    before_text: &str,
    after_text: &str,
    read_as: ReadAs,
    key: &Node<Span>,
) -> bool {
    let Node::Scalar { value, .. } = key else {
        return false;
    };
    keeps_all_but_the_scalar(
        before,
        before_text,
        after_text,
        read_as,
        Rewritten {
            scalar: key,
            tag: ResolvedTag::Str.as_str(),
            value,
        },
    )
}

/// A scalar of the documents before an edit, and what the edit makes of it.
#[derive(Clone, Copy)]
pub(super) struct Rewritten<'a> {
    /// That very scalar of the documents before, not one equal to it.
    pub(super) scalar: &'a Node<Span>,
    /// The tag the scalar has after the edit.
    pub(super) tag: &'a str,
    /// The text the scalar has after the edit.
    pub(super) value: &'a str,
}

/// Whether `after_text`, the text an edit leaves, loads to the documents
/// before with the scalar of `rewritten` as the edit means it, with the anchor
/// it had, and to nothing else that differs: the same nodes otherwise, the
/// same comments, and for every document the same markers, directives and
/// schema.
///
/// `false` whenever that is not shown, as for [`keeps_data_and_comments`].
pub(super) fn keeps_all_but_the_scalar(
    before: &[Document<Span>],
    before_text: &str,
    after_text: &str,
    read_as: ReadAs,
    rewritten: Rewritten<'_>,
) -> bool {
    keeps_all_but(
        before,
        before_text,
        after_text,
        read_as,
        Except::TheScalar(rewritten),
    )
}

/// The one difference an edit may leave.  Each names that very part of the
/// documents before, not one equal to it.
#[derive(Clone, Copy)]
enum Except<'a> {
    Nothing,
    /// This entry is gone.
    TheEntry(&'a Entry),
    /// This scalar has another tag and text.
    TheScalar(Rewritten<'a>),
}

fn keeps_all_but(
    before: &[Document<Span>],
    before_text: &str,
    after_text: &str,
    read_as: ReadAs,
    except: Except<'_>,
) -> bool {
    let after = read_as.parse(after_text);
    after.diagnostics.is_empty()
        && before.len() == after.documents.len()
        && before.iter().zip(&after.documents).all(|(a, b)| {
            a.explicit_start == b.explicit_start
                && a.explicit_end == b.explicit_end
                && a.version == b.version
                && a.tags == b.tags
                && a.schema == b.schema
                && same_node_except(&a.root, &b.root, except)
        })
        && comment_texts(before, before_text)
            .zip(comment_texts(&after.documents, after_text))
            .is_some_and(|(a, b)| a == b)
}

/// An entry of a mapping: its key and its value.
pub(super) type Entry = (Node<Span>, Node<Span>);

/// Whether two nodes are the same data.
fn same_node(a: &Node<Span>, b: &Node<Span>) -> bool {
    same_node_except(a, b, Except::Nothing)
}

/// Whether two nodes are the same data but for `except`, a part of `a`.  A
/// pair of lists is walked only when both are as long, so that no entry at
/// the end goes uncompared.
fn same_node_except(a: &Node<Span>, b: &Node<Span>, except: Except<'_>) -> bool {
    let same_node = |a, b| same_node_except(a, b, except);
    let removed = match except {
        Except::TheEntry(removed) => Some(removed),
        Except::Nothing | Except::TheScalar(_) => None,
    };
    let rewritten = match except {
        Except::TheScalar(rewritten) if std::ptr::eq(a, rewritten.scalar) => Some(rewritten),
        Except::Nothing | Except::TheEntry(_) | Except::TheScalar(_) => None,
    };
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
        ) => {
            let as_meant = rewritten.map_or_else(
                || tag_a == tag_b && value_a == value_b,
                |rewritten| tag_b.as_deref() == Some(rewritten.tag) && value_b == rewritten.value,
            );
            as_meant && a.anchor() == b.anchor()
        }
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
            let kept = || {
                entries_a
                    .iter()
                    .filter(|entry| !removed.is_some_and(|removed| std::ptr::eq(*entry, removed)))
            };
            let as_long = kept().count() == entries_b.len();
            tag_a == tag_b
                && a.anchor() == b.anchor()
                && as_long
                && kept()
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

    use crate::parser::parse_yaml;

    use rlsp_yaml_parser::node::Node;

    use super::{keeps_all_but_the_key_as_text, keeps_data_and_comments};
    use crate::parser::ReadAs;
    use crate::server::YamlVersion;

    /// A nesting limit no test text reaches.
    const DEEP: usize = 64;

    /// Whether `after` is `before` with the first key of its first document
    /// as text and nothing else changed.
    fn first_key_as_text(before: &str, after: &str) -> bool {
        let documents = parse_yaml(before).documents;
        let Some(Node::Mapping { entries, .. }) = documents.first().map(|doc| &doc.root) else {
            panic!("a mapping: {before:?}");
        };
        let (key, _) = entries.first().expect("an entry");
        keeps_all_but_the_key_as_text(&documents, before, after, ReadAs::at_limit(DEEP), key)
    }

    #[rstest]
    #[case::the_key_in_quotes("1: a\n", "\"1\": a\n", true)]
    #[case::the_key_with_the_string_tag("1: a\n", "!!str 1: a\n", true)]
    #[case::the_key_with_its_anchor("&x 1: a\n", "&x \"1\": a\n", true)]
    #[case::the_key_unchanged("1: a\n", "1: a\n", false)]
    #[case::another_text("1: a\n", "\"2\": a\n", false)]
    #[case::the_anchor_gone("&x 1: a\n", "\"1\": a\n", false)]
    #[case::an_equal_key_changed_instead("1: a\nm: {1: b}\n", "1: a\nm: {\"1\": b}\n", false)]
    #[case::an_equal_key_changed_too("1: a\nm: {1: b}\n", "\"1\": a\nm: {\"1\": b}\n", false)]
    #[case::a_value_changed_too("1: a\n", "\"1\": b\n", false)]
    #[case::an_entry_gone("1: a\nb: c\n", "\"1\": a\n", false)]
    #[case::a_comment_gone("1: a # c\n", "\"1\": a\n", false)]
    #[case::a_document_marker_more("1: a\n", "---\n\"1\": a\n", false)]
    #[case::another_schema("1: a\n", "%YAML 1.1\n---\n\"1\": a\n", false)]
    #[case::a_text_that_does_not_load("1: a\n", "\"1: a\n", false)]
    fn a_text_with_one_key_as_text_and_nothing_else_changed_is_told_apart(
        #[case] before: &str,
        #[case] after: &str,
        #[case] same: bool,
    ) {
        assert_eq!(first_key_as_text(before, after), same);
    }

    fn same(before: &str, after: &str) -> bool {
        keeps_data_and_comments(
            &parse_yaml(before).documents,
            before,
            after,
            ReadAs::at_limit(DEEP),
        )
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
            .find(|&limit| ReadAs::at_limit(limit).parse(text).diagnostics.is_empty())
            .expect("the text loads within some limit");
        let before = parse_yaml(text).documents;

        assert!(keeps_data_and_comments(
            &before,
            text,
            text,
            ReadAs::at_limit(limit)
        ));
        assert!(keeps_data_and_comments(
            &before,
            text,
            text,
            ReadAs::at_limit(limit + 1)
        ));
        assert!(!keeps_data_and_comments(
            &before,
            text,
            text,
            ReadAs::at_limit(limit - 1)
        ));
    }

    // The comments of the documents are read from the text they were loaded
    // from; a text they do not fit shows nothing.
    #[test]
    fn a_comment_span_off_its_text_is_not_the_same() {
        let before = parse_yaml("a: 1 # a long comment\n").documents;

        assert!(!keeps_data_and_comments(
            &before,
            "a: 1\n",
            "a: 1\n",
            ReadAs::at_limit(DEEP)
        ));
    }

    // The edited text is loaded the way the document was: in a file of YAML
    // 1.1, an edit that takes the quotes off `"yes"` makes a boolean of a
    // string.
    #[rstest]
    #[case::yaml_1_2(YamlVersion::V1_2, true)]
    #[case::yaml_1_1(YamlVersion::V1_1, false)]
    fn an_edit_is_judged_by_the_version_the_document_was_read_with(
        #[case] yaml_version: YamlVersion,
        #[case] expected: bool,
    ) {
        let read_as = ReadAs {
            max_nesting_depth: DEEP,
            yaml_version,
        };
        let before = "a: \"yes\"\n";

        assert_eq!(
            keeps_data_and_comments(
                &read_as.parse(before).documents,
                before,
                "a: yes\n",
                read_as
            ),
            expected
        );
    }

    #[test]
    fn an_edit_that_keeps_the_readings_of_yaml_1_1_is_the_same() {
        let read_as = ReadAs {
            max_nesting_depth: DEEP,
            yaml_version: YamlVersion::V1_1,
        };
        let before = "a: yes\nb: 0755\nc:\t1\n";

        assert!(keeps_data_and_comments(
            &read_as.parse(before).documents,
            before,
            "a: yes\nb: 0755\nc: 1\n",
            read_as
        ));
    }
}
