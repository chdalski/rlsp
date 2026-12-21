// SPDX-License-Identifier: MIT

use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Position, Range, TextEdit};

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::schema::{resolve_scalar, scalar_value};
use rlsp_yaml_parser::{Document, LineIndex, ScalarStyle, ScalarValue, Schema, Span};

use crate::editing::formatter::{Directives, YamlFormatOptions, format_subtree};
use crate::version_readings;

use super::make_action;

/// The action that removes the quotes of a quoted scalar under the cursor
/// whose text, without quotes, is a boolean in the YAML version of its
/// document.
///
/// The parser says what a boolean is: the schema of the scalar's document
/// reads the text as a plain scalar.  The action is not offered where its
/// result would not be that boolean and nothing more:
///
/// - on a scalar with a tag the author wrote, because the tag fixes the type
///   and the text without quotes keeps it;
/// - on a key whose mapping already has a key that reads as the same boolean,
///   because the two keys would become one for a program that loads the file.
///   The keys are compared as a reader of YAML 1.2 and as a reader of YAML 1.1
///   takes them, whatever the version of the document: a program may ignore
///   the `%YAML` directive.  An alias key and a merge key `<<` count as such
///   a key, because this check does not follow what they bring in;
/// - on a scalar inside a key that is a collection, because that key could
///   become equal to another key of its mapping, which this check does not
///   compare.
pub(super) fn quoted_bool_to_unquoted(
    docs: &[Document<Span>],
    text: &str,
    line_idx: usize,
    col: usize,
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
) -> Option<CodeAction> {
    let parser_line = line_idx + 1;
    let (found, doc) = docs.iter().find_map(|doc| {
        let found = find_quoted_scalar(&doc.root, parser_line, col, doc.line_index())?;
        Some((found, doc))
    })?;
    let scalar = found.scalar;
    let idx = doc.line_index();

    let Node::Scalar { value, loc, .. } = scalar else {
        return None;
    };
    if scalar.tag_loc().is_some() || found.inside_a_key {
        return None;
    }
    version_readings::boolean(doc.schema, value)?;
    let other_keys = found.other_keys.unwrap_or_default();
    let collides = [Schema::Core, Schema::Yaml11].into_iter().any(|reader| {
        version_readings::boolean(reader, value).is_some_and(|boolean| {
            other_keys
                .iter()
                .any(|key| may_read_as(key, boolean, reader))
        })
    });
    if collides {
        return None;
    }

    let mut plain = scalar.clone();
    // The edit range covers only the scalar token (not the preceding anchor prefix).
    // Clear properties from the clone so format_subtree does not re-emit them in new_text,
    // which would double them — the source buffer already preserves the single occurrence.
    if let Node::Scalar {
        style, tag, meta, ..
    } = &mut plain
    {
        *style = ScalarStyle::Plain;
        *tag = None;
        if let Some(m) = meta.as_mut() {
            m.anchor = None;
            m.anchor_loc = None;
            m.tag_loc = None;
        }
    }

    let base_indent = idx.line_column(loc.start).1 as usize;
    let new_text = format_subtree(&plain, text, Directives::of(doc), options, base_indent);

    let edit_range = Range::new(
        Position::new(
            idx.line_column(loc.start).0.saturating_sub(1),
            idx.line_column(loc.start).1,
        ),
        Position::new(
            idx.line_column(loc.end).0.saturating_sub(1),
            idx.line_column(loc.end).1,
        ),
    );

    Some(make_action(
        format!("Convert quoted string to {value}"),
        uri,
        vec![TextEdit {
            range: edit_range,
            new_text,
        }],
        CodeActionKind::QUICKFIX,
        None,
    ))
}

/// The tag of the YAML 1.1 merge key (<https://yaml.org/type/merge.html>).
const MERGE_TAG: &str = "tag:yaml.org,2002:merge";

/// Whether a reader with the schema `reader` takes the key `key` for `boolean`,
/// or may do so: an alias and a merge key (a plain `<<`, or a key with the
/// merge tag) stand for nodes this check does not follow, so they count.
///
/// A key without a written tag is read anew with `reader`; a written tag
/// stays.
fn may_read_as(key: &Node<Span>, boolean: bool, reader: Schema) -> bool {
    match key {
        Node::Scalar {
            value, style, tag, ..
        } => {
            let is_boolean =
                |tag: &str| scalar_value(reader, tag, value) == Some(ScalarValue::Bool(boolean));
            if key.tag_loc().is_some() {
                // A key with the merge tag is a merge key whatever its text.
                return tag
                    .as_deref()
                    .is_some_and(|tag| tag == MERGE_TAG || is_boolean(tag));
            }
            if *style == ScalarStyle::Plain && value == "<<" {
                return true;
            }
            // A reading that is not known counts as a collision.
            resolve_scalar(reader, *style, value, None)
                .ok()
                .flatten()
                .is_none_or(|tag| is_boolean(tag.as_str()))
        }
        Node::Alias { .. } => true,
        Node::Mapping { .. } | Node::Sequence { .. } => false,
    }
}

/// A quoted scalar under the cursor.
struct Found<'a> {
    scalar: &'a Node<Span>,
    /// The other keys of the scalar's mapping, when the scalar is a key.
    other_keys: Option<Vec<&'a Node<Span>>>,
    /// Whether the scalar lies inside a key that is a collection.
    inside_a_key: bool,
}

/// The quoted scalar on `parser_line` that covers the column `col`.
fn find_quoted_scalar<'a>(
    node: &'a Node<Span>,
    parser_line: usize,
    col: usize,
    idx: &LineIndex,
) -> Option<Found<'a>> {
    match node {
        Node::Scalar {
            style: ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted,
            loc,
            ..
        } if idx.line_column(loc.start).0 as usize == parser_line
            && col >= idx.line_column(loc.start).1 as usize
            && col <= idx.line_column(loc.end).1 as usize =>
        {
            Some(Found {
                scalar: node,
                other_keys: None,
                inside_a_key: false,
            })
        }
        Node::Scalar { .. } | Node::Alias { .. } => None,
        Node::Mapping { entries, .. } => entries.iter().enumerate().find_map(|(at, (k, v))| {
            if let Some(found) = find_quoted_scalar(k, parser_line, col, idx) {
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
            find_quoted_scalar(v, parser_line, col, idx)
        }),
        Node::Sequence { items, .. } => items
            .iter()
            .find_map(|item| find_quoted_scalar(item, parser_line, col, idx)),
    }
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types::CodeActionKind;

    use super::super::code_actions;
    use rstest::rstest;

    use rlsp_yaml_parser::node::Node;
    use rlsp_yaml_parser::{ResolvedTag, ScalarStyle, Span};

    use super::super::test_helpers::{
        apply_quoted_bool_edit, apply_text_edit, cursor_range, docs_for, every_quote_setting,
    };
    use crate::editing::formatter::YamlFormatOptions;
    use crate::server::YamlVersion;
    use crate::test_utils::{parse_docs_as, test_uri};

    fn count(haystack: &str, needle: &str) -> usize {
        let mut count = 0;
        let mut start = 0;
        while let Some(pos) = haystack[start..].find(needle) {
            count += 1;
            start += pos + needle.len();
        }
        count
    }

    // The edit range covers only the scalar token (not the preceding anchor/tag prefix).
    // The fix clears properties from the cloned node before formatting, so new_text
    // contains zero occurrences — the source buffer preserves the single occurrence.
    // The final document therefore contains exactly one occurrence.

    #[test]
    fn quoted_bool_prints_plain_with_every_quote_setting() {
        for text in ["enabled: \"true\"\n", "enabled: 'false'\n"] {
            for options in every_quote_setting() {
                let actions = code_actions(
                    &docs_for(text),
                    text,
                    cursor_range(0, 10),
                    &[],
                    &test_uri(),
                    &options,
                );
                let action = actions
                    .iter()
                    .find(|a| a.title.contains("Convert quoted"))
                    .unwrap();
                let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];

                assert!(
                    ["true", "false"].contains(&edits[0].new_text.as_str()),
                    "{options:?}: {:?}",
                    edits[0].new_text
                );
            }
        }
    }

    #[test]
    fn a_yaml_1_1_boolean_word_prints_plain_with_every_quote_setting() {
        for (text, word) in [("enabled: \"yes\"\n", "yes"), ("enabled: 'Off'\n", "Off")] {
            for options in every_quote_setting() {
                let options = YamlFormatOptions {
                    yaml_version: YamlVersion::V1_1,
                    ..options
                };
                let (_, new_text) = converted_with(text, YamlVersion::V1_1, (0, 10), &options)
                    .unwrap_or_else(|| panic!("{options:?}: an action"));

                assert_eq!(new_text, word, "{options:?}");
            }
        }
    }

    // ---- which text is a boolean: the parser's answer for the document ----

    /// `yaml`, loaded as a file of `version`, after the action at `cursor`
    /// (line, column), and the text the action writes; `None` when the action
    /// is not offered.
    fn converted_with(
        yaml: &str,
        version: YamlVersion,
        cursor: (u32, u32),
        options: &YamlFormatOptions,
    ) -> Option<(String, String)> {
        let actions = code_actions(
            &parse_docs_as(yaml, version),
            yaml,
            cursor_range(cursor.0, cursor.1),
            &[],
            &test_uri(),
            options,
        );
        let action = actions
            .iter()
            .find(|a| a.title.contains("Convert quoted"))?;
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits.len(), 1);
        Some((apply_text_edit(yaml, &edits[0]), edits[0].new_text.clone()))
    }

    /// `yaml` after the action at `cursor`, with the options of a file of
    /// `version`.
    fn converted(yaml: &str, version: YamlVersion, cursor: (u32, u32)) -> Option<String> {
        let options = YamlFormatOptions {
            yaml_version: version,
            ..YamlFormatOptions::default()
        };
        converted_with(yaml, version, cursor, &options).map(|(result, _)| result)
    }

    /// The style and the tag of the scalar `node`.
    fn style_and_tag(node: &Node<Span>) -> (ScalarStyle, String) {
        match node {
            Node::Scalar { style, tag, .. } => {
                (*style, tag.as_deref().unwrap_or_default().to_owned())
            }
            Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                panic!("a scalar: {node:?}")
            }
        }
    }

    /// The key and the value of the last pair of the last document of `yaml`,
    /// loaded as a file of `version`, each as style and tag.
    fn last_pair(yaml: &str, version: YamlVersion) -> [(ScalarStyle, String); 2] {
        let docs = parse_docs_as(yaml, version);
        let Node::Mapping { entries, .. } = &docs.last().expect("a document").root else {
            panic!("a mapping at the root of {yaml:?}");
        };
        let (key, value) = entries.last().expect("a pair");
        [style_and_tag(key), style_and_tag(value)]
    }

    fn plain_boolean_node() -> (ScalarStyle, String) {
        (ScalarStyle::Plain, ResolvedTag::Bool.as_str().to_owned())
    }

    // YAML 1.2.2 section 10.3.2: the booleans of the Core schema are `true`,
    // `True`, `TRUE`, `false`, `False`, `FALSE`.  The YAML 1.1 bool page adds
    // `y`, `yes`, `on`, `n`, `no`, `off`, each in lower, title and upper case.
    #[rstest]
    #[case::lower_case("a: \"true\"\n", YamlVersion::V1_2, "a: true\n")]
    #[case::title_case("a: \"True\"\n", YamlVersion::V1_2, "a: True\n")]
    #[case::upper_case("a: \"FALSE\"\n", YamlVersion::V1_2, "a: FALSE\n")]
    #[case::single_quoted("a: 'false'\n", YamlVersion::V1_2, "a: false\n")]
    #[case::written_with_an_escape("a: \"\\x74rue\"\n", YamlVersion::V1_2, "a: true\n")]
    #[case::yaml_1_1_true("a: \"true\"\n", YamlVersion::V1_1, "a: true\n")]
    #[case::yaml_1_1_yes("a: \"yes\"\n", YamlVersion::V1_1, "a: yes\n")]
    #[case::yaml_1_1_on("a: \"on\"\n", YamlVersion::V1_1, "a: on\n")]
    #[case::yaml_1_1_n("a: \"n\"\n", YamlVersion::V1_1, "a: n\n")]
    #[case::yaml_1_1_off_title_case("a: \"Off\"\n", YamlVersion::V1_1, "a: Off\n")]
    #[case::yaml_1_1_y_upper_case("a: 'Y'\n", YamlVersion::V1_1, "a: Y\n")]
    fn a_quoted_value_that_is_a_boolean_without_quotes_becomes_that_boolean(
        #[case] yaml: &str,
        #[case] version: YamlVersion,
        #[case] expected: &str,
    ) {
        let result = converted(yaml, version, (0, 4)).expect("an action");

        assert_eq!(result, expected);
        assert_eq!(last_pair(&result, version)[1], plain_boolean_node());
    }

    #[rstest]
    #[case::yaml_1_1_word_yes("a: \"yes\"\n", YamlVersion::V1_2)]
    #[case::yaml_1_1_word_on("a: \"on\"\n", YamlVersion::V1_2)]
    #[case::yaml_1_1_word_y("a: \"y\"\n", YamlVersion::V1_2)]
    #[case::leading_blank("a: \" yes\"\n", YamlVersion::V1_1)]
    #[case::trailing_blank("a: \"yes \"\n", YamlVersion::V1_1)]
    #[case::mixed_case_yes("a: \"YeS\"\n", YamlVersion::V1_1)]
    #[case::mixed_case_true("a: \"tRUE\"\n", YamlVersion::V1_2)]
    #[case::mixed_case_true_in_yaml_1_1("a: \"tRUE\"\n", YamlVersion::V1_1)]
    #[case::empty("a: \"\"\n", YamlVersion::V1_2)]
    #[case::null_tilde("a: \"~\"\n", YamlVersion::V1_2)]
    #[case::null_word("a: \"null\"\n", YamlVersion::V1_1)]
    #[case::one("a: \"1\"\n", YamlVersion::V1_1)]
    #[case::zero("a: \"0\"\n", YamlVersion::V1_2)]
    #[case::line_break_after_the_word("a: \"true\\n\"\n", YamlVersion::V1_2)]
    #[case::word("a: \"push\"\n", YamlVersion::V1_2)]
    fn a_quoted_value_that_is_no_boolean_without_quotes_gets_no_action(
        #[case] yaml: &str,
        #[case] version: YamlVersion,
    ) {
        assert_eq!(converted(yaml, version, (0, 4)), None);
    }

    // The `%YAML` directive chooses the version of its own document.
    #[test]
    fn each_document_is_judged_by_its_own_version() {
        let directive_in_a_file_of_1_2 = "%YAML 1.1\n---\na: \"yes\"\n...\n---\nb: \"yes\"\n";
        assert_eq!(
            converted(directive_in_a_file_of_1_2, YamlVersion::V1_2, (2, 4)).as_deref(),
            Some("%YAML 1.1\n---\na: yes\n...\n---\nb: \"yes\"\n")
        );
        assert_eq!(
            converted(directive_in_a_file_of_1_2, YamlVersion::V1_2, (5, 4)),
            None
        );

        let directive_in_a_file_of_1_1 = "%YAML 1.2\n---\na: \"yes\"\n";
        assert_eq!(
            converted(directive_in_a_file_of_1_1, YamlVersion::V1_1, (2, 4)),
            None
        );
    }

    #[rstest]
    #[case::true_in_yaml_1_2("\"true\": 1\n", YamlVersion::V1_2, "true: 1\n")]
    #[case::on_in_yaml_1_1("\"on\": 1\n", YamlVersion::V1_1, "on: 1\n")]
    #[case::beside_the_other_boolean("no: 1\n\"on\": 2\n", YamlVersion::V1_1, "no: 1\non: 2\n")]
    #[case::beside_a_quoted_merge_key(
        "\"<<\": 1\n\"on\": 2\n",
        YamlVersion::V1_1,
        "\"<<\": 1\non: 2\n"
    )]
    #[case::beside_a_word_no_version_reads_as_a_boolean(
        "maybe: 1\n\"True\": 2\n",
        YamlVersion::V1_2,
        "maybe: 1\nTrue: 2\n"
    )]
    #[case::beside_the_same_word_in_quotes(
        "\"yes\": 1\n\"on\": 2\n",
        YamlVersion::V1_1,
        "\"yes\": 1\non: 2\n"
    )]
    fn a_quoted_key_that_is_a_boolean_without_quotes_becomes_that_boolean(
        #[case] yaml: &str,
        #[case] version: YamlVersion,
        #[case] expected: &str,
    ) {
        let line = u32::try_from(yaml.lines().count() - 1).unwrap();
        let result = converted(yaml, version, (line, 1)).expect("an action");

        assert_eq!(result, expected);
        assert_eq!(last_pair(&result, version)[0], plain_boolean_node());
    }

    // A program that loads the file would take the two keys for one and drop
    // a value, so the action is not offered.
    #[rstest]
    #[case::same_boolean_in_yaml_1_2("true: a\n\"True\": b\n", YamlVersion::V1_2, (1, 1))]
    #[case::same_boolean_in_yaml_1_1("yes: a\n\"on\": b\n", YamlVersion::V1_1, (1, 1))]
    #[case::key_before_the_other("\"on\": b\nyes: a\n", YamlVersion::V1_1, (0, 1))]
    #[case::flow_mapping("{y: 1, \"yes\": 2}\n", YamlVersion::V1_1, (0, 8))]
    #[case::tagged_key_of_the_same_boolean("!!bool \"true\": a\n\"TRUE\": b\n", YamlVersion::V1_2, (1, 1))]
    #[case::alias_key("x: &k true\n*k : a\n\"true\": b\n", YamlVersion::V1_2, (2, 1))]
    #[case::merge_key_in_yaml_1_1(
        "base: &b {on: 1}\nm:\n  <<: *b\n  \"on\": 2\n",
        YamlVersion::V1_1,
        (3, 3)
    )]
    #[case::merge_key_in_yaml_1_2(
        "base: &b {true: 1}\nm:\n  <<: *b\n  \"True\": 2\n",
        YamlVersion::V1_2,
        (3, 3)
    )]
    #[case::tagged_merge_key(
        "base: &b {on: 1}\nm:\n  !!merge <<: *b\n  \"on\": 2\n",
        YamlVersion::V1_1,
        (3, 3)
    )]
    #[case::merge_key_with_a_verbatim_tag(
        "base: &b {on: 1}\nm:\n  !<tag:yaml.org,2002:merge> <<: *b\n  \"on\": 2\n",
        YamlVersion::V1_1,
        (3, 3)
    )]
    #[case::tagged_merge_key_in_yaml_1_2(
        "base: &b {true: 1}\nm:\n  !!merge <<: *b\n  \"True\": 2\n",
        YamlVersion::V1_2,
        (3, 3)
    )]
    #[case::merge_tag_on_another_word(
        "base: &b {on: 1}\nm:\n  !!merge x: *b\n  \"on\": 2\n",
        YamlVersion::V1_1,
        (3, 3)
    )]
    #[case::yaml_1_1_reader_of_a_yaml_1_2_document(
        "%YAML 1.2\n---\nyes: a\n\"True\": b\n",
        YamlVersion::V1_1,
        (3, 1)
    )]
    #[case::yaml_1_1_reader_of_a_file_of_yaml_1_2("yes: a\n\"True\": b\n", YamlVersion::V1_2, (1, 1))]
    #[case::yaml_1_1_document_in_a_file_of_yaml_1_2(
        "%YAML 1.1\n---\nyes: a\n\"on\": b\n",
        YamlVersion::V1_2,
        (3, 1)
    )]
    fn a_quoted_key_beside_a_key_of_the_same_boolean_gets_no_action(
        #[case] yaml: &str,
        #[case] version: YamlVersion,
        #[case] cursor: (u32, u32),
    ) {
        assert_eq!(converted(yaml, version, cursor), None);
    }

    // The key as a whole could become equal to another key of its mapping,
    // and the check compares scalar keys only: no action inside a key that is
    // a collection, with or without such a neighbour.
    #[rstest]
    #[case::flow_sequence_keys("{[yes]: a, [\"on\"]: b}\n", YamlVersion::V1_1, (0, 13))]
    #[case::explicit_block_keys("? [yes]\n: a\n? [\"on\"]\n: b\n", YamlVersion::V1_1, (2, 4))]
    #[case::flow_sequence_keys_in_yaml_1_2(
        "{[true]: a, [\"True\"]: b}\n",
        YamlVersion::V1_2,
        (0, 15)
    )]
    #[case::key_of_a_mapping_key(
        "{{yes: 1}: a, {\"on\": 1}: b}\n",
        YamlVersion::V1_1,
        (0, 16)
    )]
    #[case::value_of_a_mapping_key(
        "{{k: yes}: a, {k: \"on\"}: b}\n",
        YamlVersion::V1_1,
        (0, 19)
    )]
    #[case::alone("{[\"on\"]: b}\n", YamlVersion::V1_1, (0, 3))]
    fn a_quoted_scalar_inside_a_collection_key_gets_no_action(
        #[case] yaml: &str,
        #[case] version: YamlVersion,
        #[case] cursor: (u32, u32),
    ) {
        assert_eq!(converted(yaml, version, cursor), None);
    }

    // A collection that is a value is no key: the action is offered there.
    #[test]
    fn a_quoted_scalar_inside_a_collection_value_gets_the_action() {
        assert_eq!(
            converted("a: [\"on\", {k: \"yes\"}]\n", YamlVersion::V1_1, (0, 5)).as_deref(),
            Some("a: [on, {k: \"yes\"}]\n")
        );
    }

    // The tag the author wrote fixes the type: without quotes the scalar
    // would keep it, and the action would not do what its title says.
    #[rstest]
    #[case::string_tag("a: !!str \"true\"\n", YamlVersion::V1_2, 10)]
    #[case::string_tag_in_yaml_1_1("a: !!str \"yes\"\n", YamlVersion::V1_1, 10)]
    #[case::boolean_tag("a: !!bool \"true\"\n", YamlVersion::V1_2, 11)]
    #[case::local_tag("a: !mytag \"true\"\n", YamlVersion::V1_2, 11)]
    #[case::anchor_and_local_tag("a: &x !mytag \"true\"\n", YamlVersion::V1_2, 14)]
    fn a_quoted_scalar_with_a_written_tag_gets_no_action(
        #[case] yaml: &str,
        #[case] version: YamlVersion,
        #[case] col: u32,
    ) {
        assert_eq!(converted(yaml, version, (0, col)), None);
    }

    #[rstest]
    #[case::two_byte_character_before_the_scalar("\u{e4}: \"yes\"\n", (0, 4), Some("\u{e4}: yes\n"))]
    #[case::cursor_on_the_key("a: \"yes\"\n", (0, 0), None)]
    #[case::cursor_past_the_end_of_the_line("a: \"yes\"\n", (0, 99), None)]
    #[case::line_past_the_end_of_the_file("a: \"yes\"\n", (7, 4), None)]
    fn the_cursor_chooses_the_scalar(
        #[case] yaml: &str,
        #[case] cursor: (u32, u32),
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(
            converted(yaml, YamlVersion::V1_1, cursor).as_deref(),
            expected
        );
    }

    #[test]
    fn quoted_bool_new_text_does_not_duplicate_anchor() {
        let text = "enabled: &myanchor \"true\"\n";
        let (result, edit) = apply_quoted_bool_edit(text, 19);
        assert_eq!(
            count(&edit.new_text, "&myanchor"),
            0,
            "new_text must not contain the anchor (source buffer preserves it): {:?}",
            edit.new_text
        );
        assert_eq!(
            count(&result, "&myanchor"),
            1,
            "final document must contain the anchor exactly once: {result:?}"
        );
    }

    #[test]
    fn quoted_bool_edit_range_is_scalar_span_not_full_line() {
        let text = "enabled: \"true\"  # keep this comment\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            cursor_range(0, 10),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("Convert quoted"))
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "true");
        assert_eq!(
            edits[0].range.start.character, 9,
            "edit range must start at the opening-quote column: {:?}",
            edits[0].range
        );
        assert_eq!(
            edits[0].range.end.character, 15,
            "edit range end must be the exclusive end of the scalar, not the full line: {:?}",
            edits[0].range
        );
    }

    #[test]
    fn quoted_bool_action_not_offered_for_empty_docs() {
        let actions = code_actions(
            &[],
            "enabled: \"true\"\n",
            cursor_range(0, 10),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert!(actions.iter().all(|a| !a.title.contains("Convert quoted")));
    }

    #[test]
    fn quoted_bool_action_kind_is_quickfix() {
        let text = "enabled: \"true\"\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            cursor_range(0, 10),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("Convert quoted"))
            .unwrap();
        assert_eq!(
            action.kind,
            Some(CodeActionKind::QUICKFIX),
            "action kind must be QUICKFIX"
        );
    }
}
