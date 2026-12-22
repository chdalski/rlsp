// SPDX-License-Identifier: MIT

//! What a code action that rewrites a scalar needs to know when the scalar
//! is a mapping key: the other keys of its mapping, and whether one of them
//! may be the same key as the rewritten one.
//!
//! Two keys that become one are one entry for a program that loads the file,
//! and a value is lost without a message.  An action that rewrites a key
//! asks here before it offers its edit.

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::schema::resolve_scalar;
use rlsp_yaml_parser::{ScalarStyle, Schema, Span};

use crate::mapping_keys::{KeyReading, MERGE_TAG, scalar_reading};

/// A scalar of a document, and where it stands.
pub(super) struct Found<'a> {
    pub(super) scalar: &'a Node<Span>,
    /// The other keys of the scalar's mapping, when the scalar is a key.
    pub(super) other_keys: Option<Vec<&'a Node<Span>>>,
    /// Whether the scalar lies inside a key that is a collection.
    pub(super) inside_a_key: bool,
}

/// The first scalar under `node`, keys before their values, that
/// `is_the_scalar` takes.  The caller's test sees scalars only.
pub(super) fn find_scalar<'a>(
    node: &'a Node<Span>,
    is_the_scalar: &dyn Fn(&Node<Span>) -> bool,
) -> Option<Found<'a>> {
    match node {
        Node::Scalar { .. } if is_the_scalar(node) => Some(Found {
            scalar: node,
            other_keys: None,
            inside_a_key: false,
        }),
        Node::Scalar { .. } | Node::Alias { .. } => None,
        Node::Mapping { entries, .. } => entries.iter().enumerate().find_map(|(at, (k, v))| {
            if let Some(found) = find_scalar(k, is_the_scalar) {
                // The found scalar is this key itself, or lies inside it.
                let is_this_key = std::ptr::eq(found.scalar, k);
                return Some(if is_this_key {
                    Found {
                        scalar: k,
                        other_keys: Some(
                            entries
                                .iter()
                                .enumerate()
                                .filter(|(other, _)| *other != at)
                                .map(|(_, (key, _))| key)
                                .collect(),
                        ),
                        inside_a_key: false,
                    }
                } else {
                    Found {
                        inside_a_key: true,
                        ..found
                    }
                });
            }
            find_scalar(v, is_the_scalar)
        }),
        Node::Sequence { items, .. } => items
            .iter()
            .find_map(|item| find_scalar(item, is_the_scalar)),
    }
}

/// Whether a reader with the schema `reader` takes the key `key` for the same
/// key as `reading`, or may do so: an alias and a merge key (a plain `<<`, or
/// a key with the merge tag) stand for nodes this check does not follow, so
/// they count.
///
/// A key without a written tag is read anew with `reader`; a written tag
/// stays.  `reading` must be a reading under `reader` too: a reading of one
/// schema compared with keys read by the other misses the keys that become
/// one.
pub(super) fn may_be_the_same_key(
    key: &Node<Span>,
    reading: KeyReading<'_>,
    reader: Schema,
) -> bool {
    match key {
        Node::Scalar {
            value, style, tag, ..
        } => {
            let is_that_key = |tag: &str| scalar_reading(reader, Some(tag), value) == reading;
            if key.tag_loc().is_some() {
                // A key with the merge tag is a merge key whatever its text.
                return tag
                    .as_deref()
                    .is_some_and(|tag| tag == MERGE_TAG || is_that_key(tag));
            }
            if *style == ScalarStyle::Plain && value == "<<" {
                return true;
            }
            // A reading that is not known counts as a collision.
            resolve_scalar(reader, *style, value, None)
                .ok()
                .flatten()
                .is_none_or(|tag| is_that_key(tag.as_str()))
        }
        Node::Alias { .. } => true,
        Node::Mapping { .. } | Node::Sequence { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use rlsp_yaml_parser::ResolvedTag;

    use super::*;
    use crate::test_utils::parse_docs;

    /// Whether the key of the last entry of the mapping `yaml` may be the
    /// same key as `reading` for `reader`.
    fn last_key_may_be(yaml: &str, reading: KeyReading<'_>, reader: Schema) -> bool {
        let docs = parse_docs(yaml);
        let Some(Node::Mapping { entries, .. }) = docs.first().map(|doc| &doc.root) else {
            panic!("a mapping: {yaml:?}");
        };
        let (key, _) = entries.last().expect("an entry");
        may_be_the_same_key(key, reading, reader)
    }

    const ONE_AS_TEXT: KeyReading<'static> = KeyReading::Text {
        tag: Some(ResolvedTag::Str.as_str()),
        text: "1",
    };

    #[rstest]
    #[case::double_quoted("\"1\": 0\n", true)]
    #[case::single_quoted("'1': 0\n", true)]
    #[case::string_tag("!!str 1: 0\n", true)]
    #[case::plain_number("1: 0\n", false)]
    #[case::unknown_tag("!x 1: 0\n", false)]
    #[case::other_text("\"2\": 0\n", false)]
    fn a_text_reading_meets_the_keys_that_are_that_text(#[case] yaml: &str, #[case] same: bool) {
        for reader in [Schema::Core, Schema::Yaml11] {
            assert_eq!(
                last_key_may_be(yaml, ONE_AS_TEXT, reader),
                same,
                "{reader:?}"
            );
        }
    }

    #[rstest]
    #[case::hexadecimal("0x1F: 0\n", KeyReading::Int(31), Schema::Core, true)]
    #[case::hexadecimal_for_yaml_1_1("0x1F: 0\n", KeyReading::Int(31), Schema::Yaml11, true)]
    #[case::its_text("\"31\": 0\n", KeyReading::Int(31), Schema::Core, false)]
    #[case::leading_zero_is_decimal_for_yaml_1_2(
        "010: 0\n",
        KeyReading::Int(10),
        Schema::Core,
        true
    )]
    #[case::leading_zero_is_not_octal_for_yaml_1_2(
        "010: 0\n",
        KeyReading::Int(8),
        Schema::Core,
        false
    )]
    #[case::leading_zero_is_octal_for_yaml_1_1(
        "010: 0\n",
        KeyReading::Int(8),
        Schema::Yaml11,
        true
    )]
    #[case::leading_zero_is_not_decimal_for_yaml_1_1(
        "010: 0\n",
        KeyReading::Int(10),
        Schema::Yaml11,
        false
    )]
    #[case::tagged_integer("!!int 31: 0\n", KeyReading::Int(31), Schema::Core, true)]
    fn an_integer_reading_meets_the_keys_the_reader_reads_as_that_integer(
        #[case] yaml: &str,
        #[case] reading: KeyReading<'static>,
        #[case] reader: Schema,
        #[case] same: bool,
    ) {
        assert_eq!(last_key_may_be(yaml, reading, reader), same);
    }

    // What an alias or a merge key brings in is not followed: they count,
    // whatever the reading.
    #[rstest]
    #[case::alias("&a k: 0\n*a : 1\n", true)]
    #[case::plain_merge_key("x: &m {p: 1}\n<<: *m\n", true)]
    #[case::merge_tag_on_another_text("x: &m {p: 1}\n!!merge y: *m\n", true)]
    #[case::quoted_merge_text("\"<<\": 0\n", false)]
    #[case::sequence_key("? [a]\n: 0\n", false)]
    #[case::mapping_key("? {a: 1}\n: 0\n", false)]
    fn an_alias_and_a_merge_key_count_and_a_collection_key_does_not(
        #[case] yaml: &str,
        #[case] counts: bool,
    ) {
        for reader in [Schema::Core, Schema::Yaml11] {
            for reading in [ONE_AS_TEXT, KeyReading::Int(31)] {
                assert_eq!(last_key_may_be(yaml, reading, reader), counts, "{reader:?}");
            }
        }
    }

    /// The scalars `find_scalar` reports for the text `wanted` in `yaml`: the
    /// number of other keys, and whether the scalar lies inside a key.
    fn found(yaml: &str, wanted: &str) -> Option<(Option<usize>, bool)> {
        let docs = parse_docs(yaml);
        let root = &docs.first().expect("a document").root;
        let found = find_scalar(
            root,
            &|node| matches!(node, Node::Scalar { value, .. } if value == wanted),
        )?;
        Some((found.other_keys.map(|keys| keys.len()), found.inside_a_key))
    }

    #[rstest]
    #[case::value("a: x\nb: 1\n", "x", Some((None, false)))]
    #[case::key_with_its_other_keys("a: 1\nx: 2\nc: 3\n", "x", Some((Some(2), false)))]
    #[case::only_key("x: 1\n", "x", Some((Some(0), false)))]
    #[case::key_of_a_nested_mapping("m:\n  x: 1\n  b: 2\n", "x", Some((Some(1), false)))]
    #[case::item("- a\n- x\n", "x", Some((None, false)))]
    #[case::item_of_a_key("? [a, x]\n: 1\n", "x", Some((None, true)))]
    #[case::key_inside_a_key("? {x: 1, b: 2}\n: 1\n", "x", Some((Some(1), true)))]
    #[case::key_before_its_value("x: x\n", "x", Some((Some(0), false)))]
    #[case::absent("a: 1\n", "x", None)]
    fn the_lookup_says_where_the_scalar_stands(
        #[case] yaml: &str,
        #[case] wanted: &str,
        #[case] expected: Option<(Option<usize>, bool)>,
    ) {
        assert_eq!(found(yaml, wanted), expected);
    }

    #[test]
    fn the_test_of_the_caller_sees_scalars_only() {
        let docs = parse_docs("&a k: [1, {b: 2}]\n*a : 3\n");
        let root = &docs.first().expect("a document").root;

        let found = find_scalar(root, &|node| {
            assert!(matches!(node, Node::Scalar { .. }), "{node:?}");
            false
        });

        assert!(found.is_none());
    }
}
