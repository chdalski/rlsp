// SPDX-License-Identifier: MIT

use std::fmt::Write as _;

use rlsp_fmt::{Doc, FormatOptions, format as fmt_format, hard_line, join, text};
use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{Event, ScalarStyle, Span};

use crate::editing::editor_config::LineEnding;

mod blank_lines;
mod dedup;
mod flow_comments;
mod mapping_render;
mod node_to_doc;
/// YAML formatting options and their defaults.
pub mod options;
mod properties;
mod scalar_render;
mod sequence_render;

pub use options::{Directives, YamlFormatOptions};

use options::{Print, Tree};

/// Format a single AST node to text.
///
/// Renders `node` using the same `rlsp-fmt` path as `format_yaml`.
/// The first output line starts at column 0; the caller is responsible for
/// positioning it within the larger document.  Every continuation line
/// (lines 2 and beyond) receives `base_indent` leading spaces so the output
/// aligns with the surrounding structure.
///
/// Empty collections (`{}`, `[]`) are emitted inline regardless of their
/// `CollectionStyle`, matching `node_to_doc`'s short-circuit behavior.
///
/// `source` is the text of the document `node` was loaded from, and
/// `directives` are that document's (`Directives::of`), which stay above the
/// text this function returns.
#[must_use]
pub fn format_subtree(
    node: &Node<Span>,
    source: &str,
    directives: Directives,
    options: &YamlFormatOptions,
    base_indent: usize,
) -> String {
    format_tree(
        node,
        directives,
        options,
        base_indent,
        &Tree::of(node, source),
    )
}

/// [`format_subtree`] for a collection whose properties stay in the text.
///
/// The anchor and tag of `node` stand in the text before the returned text,
/// and `node` no longer carries them.  A mapping prints as one below its
/// properties: a first key that is a collection keeps `?`, which the
/// properties on the line above it would otherwise belong to.
#[must_use]
pub fn format_subtree_below_properties(
    node: &Node<Span>,
    source: &str,
    directives: Directives,
    options: &YamlFormatOptions,
) -> String {
    format_tree(
        node,
        directives,
        options,
        0,
        &Tree::below_properties(node, source),
    )
}

/// The text of `node` in the tree `tree`, as [`format_subtree`] describes it.
fn format_tree(
    node: &Node<Span>,
    directives: Directives,
    options: &YamlFormatOptions,
    base_indent: usize,
    tree: &Tree<'_>,
) -> String {
    let doc = node_to_doc::node_to_doc(
        node,
        Print {
            options,
            tree,
            directives,
        },
    );
    let fmt_options = FormatOptions {
        print_width: options.print_width,
        tab_width: options.indent_width(),
        use_tabs: false,
    };
    let rendered = fmt_format(&doc, &fmt_options);
    // Strip the trailing newline that fmt_format appends, then re-join lines
    // with base_indent prepended to every continuation line.
    let text = rendered.trim_end_matches('\n');
    if base_indent == 0 {
        return text.to_string();
    }
    let indent_str = " ".repeat(base_indent);
    let mut lines = text.lines();
    lines.next().map_or_else(String::new, |first| {
        let rest = lines.fold(String::new(), |mut acc, l| {
            let _ = write!(acc, "\n{indent_str}{l}");
            acc
        });
        format!("{first}{rest}")
    })
}

/// Format a YAML document string.
///
/// Returns the formatted text. If the input fails to parse, or is nested
/// deeper than `options.max_nesting_depth`, returns the original text
/// unchanged so the caller never loses content. Otherwise the text is
/// formatted from its load, as [`format_loaded`] does.
#[must_use]
pub fn format_yaml(text_input: &str, options: &YamlFormatOptions) -> String {
    options.loader().load(text_input).map_or_else(
        |_| text_input.to_string(),
        |documents| format_loaded(text_input, documents, options),
    )
}

/// Format a YAML text from the documents it loaded to.
///
/// `documents` must be what the loader of `options` gives for `text_input`:
/// the load of exactly this text, made with `options.max_nesting_depth`. The
/// server hands in a copy of the load its document store holds; a text that
/// did not load has no such documents and is not formatted.
///
/// Every comment reaches the output from the AST: the loader stores the
/// comments around a document's root in the document (before `---`, after
/// `---`, after the root, after the last `...`) and every other comment in the
/// node it belongs to.  A stream that holds only comments loads as no
/// document, so its comments come from the parser's event stream.  A comment
/// on a `---`, `...`, or directive line moves to its own line: below the
/// `---` or `...` marker, above the directives of its document.  The
/// directives print from what the loader keeps of them (`directive_lines`).
/// The input is consulted for the text of tags and quoted scalars and to
/// restore its blank lines.
#[must_use]
pub fn format_loaded(
    text_input: &str,
    documents: Vec<Document<Span>>,
    options: &YamlFormatOptions,
) -> String {
    let documents = settle_documents(documents, options);

    let mut result = if documents.is_empty() {
        match stream_comments(text_input) {
            Some(comments) if comments.is_empty() => return String::new(),
            Some(comments) => comments
                .into_iter()
                .map(|(_, comment)| comment)
                .collect::<Vec<_>>()
                .join("\n"),
            None => return text_input.to_string(),
        }
    } else {
        render_documents(&documents, text_input, options)
    };

    // The rendered lines are joined, not terminated: end the last one.  A block
    // scalar that ends in blank lines needs this too, so the newline is not
    // conditional on how the output ends.
    result.push('\n');

    // Blank lines are not in the AST; copy them from the input.
    // restore_blank_lines always produces LF output with a trailing newline.
    result = blank_lines::restore_blank_lines(text_input, &documents, &result, options);

    // Apply line-ending substitution: replace all LF with the requested terminator.
    // restore_blank_lines produces only LF, so this replace is safe (no CR complications).
    match options.line_ending {
        LineEnding::Lf => {}
        LineEnding::Crlf => {
            result = result.replace('\n', "\r\n");
        }
        LineEnding::Cr => {
            result = result.replace('\n', "\r");
        }
    }

    // Apply insert_final_newline policy: strip exactly one trailing terminator,
    // unless the value of the last block scalar ends in it: `a: |+\n  x\n` loses
    // its line break, and with it its value, when nothing follows.
    if !options.insert_final_newline {
        let stripped = strip_final_terminator(&result, options.line_ending);
        if blank_lines::same_content(stripped, &documents, options) {
            result.truncate(stripped.len());
        }
    }

    result
}

/// `output` without its last line terminator, if it ends in one.
fn strip_final_terminator(output: &str, line_ending: LineEnding) -> &str {
    let terminator = match line_ending {
        LineEnding::Lf => "\n",
        LineEnding::Crlf => "\r\n",
        LineEnding::Cr => "\r",
    };
    output.strip_suffix(terminator).unwrap_or(output)
}

/// The comments of a stream that holds no document, in source order: for each
/// the offset of its `#` and its text from there.  `None` when the stream does
/// not parse.
fn stream_comments(stream: &str) -> Option<Vec<(u32, &str)>> {
    rlsp_yaml_parser::parse_events(stream)
        .filter_map(|event| match event {
            Ok((Event::Comment { .. }, span)) => Some(
                stream
                    .get(span.start as usize..span.end as usize)
                    .map(|comment| (span.start, comment))
                    .ok_or(()),
            ),
            Ok(_) => None,
            Err(_) => Some(Err(())),
        })
        .collect::<Result<Vec<_>, ()>>()
        .ok()
}

/// The pre-passes over the AST: duplicate-key removal when enabled, then the
/// style of the scalars that cannot print as written.
fn settle_documents(
    documents: Vec<Document<Span>>,
    options: &YamlFormatOptions,
) -> Vec<Document<Span>> {
    documents
        .into_iter()
        .map(|mut doc| {
            if options.format_remove_duplicate_keys {
                let version = Directives::of(&doc).reader_version(options);
                dedup::dedup_mapping_keys(&mut doc.root, version);
            }
            quote_block_scalars_with_indent_indicator(
                &mut doc.root,
                false,
                options.indent_width() <= MAX_INDICATOR_INDENT,
            );
            if !doc.end_comments.is_empty() {
                quote_block_scalar_without_content(&mut doc.root);
            }
            doc
        })
        .collect()
}

/// Print a block scalar that needs an indentation indicator double-quoted in
/// two places: where it is a key, since no test shows that the digit printed
/// for a value also counts right below a `?`, and where the indent width is
/// above 9, since the indicator is one digit.
fn quote_block_scalars_with_indent_indicator(
    node: &mut Node<Span>,
    is_key: bool,
    digit_fits: bool,
) {
    match node {
        Node::Scalar { value, style, .. } => {
            if matches!(style, ScalarStyle::Literal(_) | ScalarStyle::Folded(_))
                && (is_key || !digit_fits)
                && scalar_render::block_value_needs_indent_indicator(value)
            {
                *style = ScalarStyle::DoubleQuoted;
            }
        }
        Node::Mapping { entries, .. } => {
            for (key, value) in entries.iter_mut() {
                quote_block_scalars_with_indent_indicator(key, true, digit_fits);
                quote_block_scalars_with_indent_indicator(value, false, digit_fits);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                quote_block_scalars_with_indent_indicator(item, false, digit_fits);
            }
        }
        Node::Alias { .. } => {}
    }
}

/// The widest indent whose width is one digit, the most that the indentation
/// indicator of a block scalar holds.
const MAX_INDICATOR_INDENT: usize = 9;

/// Print a block scalar that has no line of content double-quoted.  At the root
/// its content may start in column 0, so the first comment line below it would be
/// content and not a comment.  `--- |1-` below which `# c` stands is the document
/// `""` and a comment; as `|-` it would be the document `# c`.
fn quote_block_scalar_without_content(root: &mut Node<Span>) {
    if let Node::Scalar { value, style, .. } = root
        && matches!(style, ScalarStyle::Literal(_) | ScalarStyle::Folded(_))
        && value.chars().all(|c| c == '\n')
    {
        *style = ScalarStyle::DoubleQuoted;
    }
}

/// The `%YAML` and `%TAG` lines of `doc`, from the data the loader keeps of
/// them: the version first, then the handles in the loader's order.
fn directive_lines(doc: &Document<Span>) -> Vec<String> {
    let version = doc
        .version
        .map(|(major, minor)| format!("%YAML {major}.{minor}"));
    let tags = doc
        .tags
        .iter()
        .map(|(handle, prefix)| format!("%TAG {handle} {prefix}"));
    version.into_iter().chain(tags).collect()
}

/// Render loaded documents with `rlsp-fmt`: for each document its comments, its
/// directives, the `---` and `...` markers its position, its directives or
/// `explicit_end` call for, and the root.
fn render_documents(
    documents: &[Document<Span>],
    source: &str,
    options: &YamlFormatOptions,
) -> String {
    let fmt_options = FormatOptions {
        print_width: options.print_width,
        tab_width: options.indent_width(),
        use_tabs: false,
    };

    // One entry per output line, except that a root renders as one entry.
    //
    // Rules:
    // - Emit `---` before a document when it has `explicit_start: true`, when
    //   it has directives, which end at the marker, when its root prints
    //   nothing, and when it follows a document without `...`: a document
    //   after `...` may start without `---` (YAML 1.2.2 §9.2).
    // - Emit `...` after a document when it has `explicit_end: true`, or when
    //   directives follow it: without the marker they would be content.
    let comment_lines =
        |comments: &[String]| -> Vec<Doc> { comments.iter().map(|c| text(c.clone())).collect() };
    let mut lines: Vec<Doc> = Vec::new();
    // Whether the document before printed `...`; the first has none before it.
    let mut after_end_marker = true;
    for (i, doc) in documents.iter().enumerate() {
        let tree = Tree::of(&doc.root, source);
        let print = Print {
            options,
            tree: &tree,
            directives: Directives::of(doc),
        };
        lines.extend(comment_lines(&doc.prefix_comments));
        let directives = directive_lines(doc);
        let has_directives = !directives.is_empty();
        lines.extend(directives.into_iter().map(text));
        // A document with nothing to print needs its `---`: without it, no
        // document is there (`&x` alone loads as one, and so does the one before
        // a `---`).
        if !after_end_marker
            || doc.explicit_start
            || has_directives
            || node_to_doc::renders_empty(&doc.root, print)
        {
            lines.push(text("---"));
        }
        lines.extend(comment_lines(&doc.comments));
        // An empty root is no line at all (YAML 1.2.2 §9.1.4: a document
        // after `---` may be empty).
        if !prints_nothing(&doc.root, print) {
            // The comment behind a flow collection that turned block is printed
            // before the comments inside it, which take the end of the lines.
            let root_comment = mapping_render::line_end_comment(&doc.root);
            let (above, line_end) = if mapping_render::is_block_collection(
                &doc.root,
                options.format_enforce_block_style,
            ) {
                (root_comment, None)
            } else {
                (None, root_comment)
            };
            lines.extend(above.map(|comment| text(comment.to_string())));
            // The parser reads a comment after a closing bracket at the start
            // of a line as a comment of the document, not of the collection:
            // a flow collection with a comment after it keeps its lines one
            // level in.
            let root_doc = if line_end.is_some() {
                mapping_render::flow_lines_in(&doc.root, print)
            } else {
                node_to_doc::node_to_doc(&doc.root, print)
            };
            lines.push(mapping_render::with_line_end_comment(root_doc, line_end));
        }
        lines.extend(comment_lines(&doc.end_comments));
        let directives_follow = documents
            .get(i + 1)
            .is_some_and(|next| !directive_lines(next).is_empty());
        after_end_marker = doc.explicit_end || directives_follow;
        if after_end_marker {
            lines.push(text("..."));
        }
        lines.extend(comment_lines(&doc.after_end_comments));
    }

    fmt_format(&join(&hard_line(), lines), &fmt_options)
}

/// Whether the formatter prints nothing for `node`: an empty plain scalar with
/// no anchor, no tag that is printed, and no trailing comment that is printed.
fn prints_nothing(node: &Node<Span>, print: Print<'_>) -> bool {
    node_to_doc::renders_empty(node, print) && mapping_render::line_end_comment(node).is_none()
}

#[cfg(test)]
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "YAML flow mappings such as `{ : }` look like format arguments"
)]
mod tests {
    use proptest::prelude::*;
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
    use rlsp_yaml_parser::{CollectionStyle, LoaderBuilder};
    use rstest::rstest;

    use super::*;
    use crate::server::YamlVersion;
    use crate::test_utils::{data_signature, data_signature_within};

    fn default_opts() -> YamlFormatOptions {
        YamlFormatOptions::default()
    }

    // ---- Group: Multi-contains checks (basic formatting) ----

    #[rstest]
    #[case::boolean_values("enabled: true\ndisabled: false\n", &["true", "false"] as &[&str])]
    #[case::numeric_values("port: 8080\nratio: 0.5\n", &["8080", "0.5"])]
    #[case::mapping_block_style("a: 1\nb: 2\n", &["a: 1", "b: 2"])]
    #[case::flow_sequence_items("items:\n  - a\n  - b\n  - c\n", &["a", "b", "c"])]
    #[case::multi_document(
        "key1: value1\n---\nkey2: value2\n",
        &["key1: value1", "---", "key2: value2"]
    )]
    #[case::float_special_values(
        "nan_val: .nan\ninf_val: .inf\nneg_inf_val: -.inf\n",
        &[".nan", ".inf", "-.inf"]
    )]
    #[case::tagged_node("tagged: !mytag some_value\n", &["!mytag", "some_value"])]
    #[case::literal_block_scalar(
        "body: |\n  line one\n  line two\n",
        &["|", "line one", "line two"]
    )]
    #[case::folded_block_scalar("body: >\n  folded line\n", &[">", "folded line"])]
    #[case::single_quoted_scalar_content("key: 'quoted value'\n", &["quoted value", "key:"])]
    #[case::double_quoted_scalar_content("key: \"quoted value\"\n", &["quoted value", "key:"])]
    fn format_yaml_multi_contains(#[case] input: &str, #[case] expected: &[&str]) {
        let result = format_yaml(input, &default_opts());
        for &s in expected {
            assert!(result.contains(s), "{s:?} missing: {result:?}");
        }
    }

    // ---- Group: Flow collections stay valid, stable, and data-preserving ----

    // A flow collection that exceeds `print_width` breaks one item per line, as
    // Prettier breaks it; its closing bracket stands deeper than the block node
    // that holds it, so the output loads again.
    #[rstest]
    #[case::flow_seq_under_top_key(
        "items: [alpha, bravo, charlie]",
        20,
        true,
        2,
        "items:\n  [\n    alpha,\n    bravo,\n    charlie,\n  ]\n"
    )]
    #[case::flow_seq_under_nested_key(
        "k:\n  items: [alpha, bravo, charlie]",
        20,
        true,
        2,
        "k:\n  items:\n    [\n      alpha,\n      bravo,\n      charlie,\n    ]\n"
    )]
    #[case::flow_map_under_key(
        "meta: {alpha: one, bravo: two, charlie: three}",
        20,
        true,
        2,
        "meta:\n  {\n    alpha: one,\n    bravo: two,\n    charlie: three,\n  }\n"
    )]
    #[case::flow_map_under_nested_key(
        "k:\n  meta: {alpha: one, bravo: two, charlie: three}",
        20,
        true,
        2,
        "k:\n  meta:\n    {\n      alpha: one,\n      bravo: two,\n      charlie: three,\n    }\n"
    )]
    #[case::flow_map_bracket_spacing_false(
        "meta: {alpha: one, bravo: two, charlie: three}",
        20,
        false,
        2,
        "meta:\n  {\n    alpha: one,\n    bravo: two,\n    charlie: three,\n  }\n"
    )]
    #[case::flow_seq_in_seq_item(
        "- [alpha, bravo, charlie]",
        20,
        true,
        2,
        "- [\n    alpha,\n    bravo,\n    charlie,\n  ]\n"
    )]
    #[case::flow_map_in_seq_item(
        "- {alpha: one, bravo: two, charlie: three}",
        20,
        true,
        2,
        "- {\n    alpha: one,\n    bravo: two,\n    charlie: three,\n  }\n"
    )]
    #[case::flow_seq_as_mapping_value_in_seq_item(
        "- key: [alpha, bravo, charlie]",
        20,
        true,
        2,
        "- key:\n    [\n      alpha,\n      bravo,\n      charlie,\n    ]\n"
    )]
    #[case::seq_of_seqs_item(
        "- - [alpha, bravo, charlie]",
        20,
        true,
        2,
        "- - [\n      alpha,\n      bravo,\n      charlie,\n    ]\n"
    )]
    #[case::nested_flow_in_flow_seq(
        "k: [[alpha, bravo], [charlie, delta]]",
        20,
        true,
        2,
        "k:\n  [\n    [alpha, bravo],\n    [\n      charlie,\n      delta,\n    ],\n  ]\n"
    )]
    #[case::flow_map_in_flow_seq(
        "k: [{a: 1, b: 2}, {c: 3, d: 4}]",
        12,
        true,
        2,
        "k:\n  [\n    {\n      a: 1,\n      b: 2,\n    },\n    {\n      c: 3,\n      d: 4,\n    },\n  ]\n"
    )]
    #[case::flow_seq_in_flow_map(
        "k: {x: [alpha, bravo], y: [charlie, delta]}",
        16,
        true,
        2,
        "k:\n  {\n    x:\n      [\n        alpha,\n        bravo,\n      ],\n    y:\n      [\n        charlie,\n        delta,\n      ],\n  }\n"
    )]
    #[case::single_overlong_item(
        "k: [averyveryverylongscalarvalue]",
        10,
        true,
        2,
        "k:\n  [\n    averyveryverylongscalarvalue,\n  ]\n"
    )]
    #[case::anchor_and_tag_before_bracket(
        "k: &a !t [alpha, bravo, charlie]",
        24,
        true,
        2,
        "k:\n  &a !t [\n    alpha,\n    bravo,\n    charlie,\n  ]\n"
    )]
    #[case::explicit_key_flow_seq(
        "? [alpha, bravo, charlie]\n: v",
        20,
        true,
        2,
        "? [\n    alpha,\n    bravo,\n    charlie,\n  ]\n: v\n"
    )]
    #[case::flow_seq_as_value_of_explicit_key(
        "? k\n: [alpha, bravo, charlie]",
        20,
        true,
        2,
        "k:\n  [\n    alpha,\n    bravo,\n    charlie,\n  ]\n"
    )]
    #[case::tab_width_4(
        "items: [alpha, bravo, charlie]",
        20,
        true,
        4,
        "items:\n    [\n        alpha,\n        bravo,\n        charlie,\n    ]\n"
    )]
    #[case::top_level_flow_seq(
        "[alpha, bravo, charlie]",
        10,
        true,
        2,
        "[\n  alpha,\n  bravo,\n  charlie,\n]\n"
    )]
    #[case::top_level_flow_map(
        "{alpha: one, bravo: two}",
        10,
        true,
        2,
        "{\n  alpha: one,\n  bravo: two,\n}\n"
    )]
    #[case::flow_seq_in_deeply_nested_mapping(
        "a:\n  b:\n    c: [alpha, bravo, charlie]",
        20,
        true,
        2,
        "a:\n  b:\n    c:\n      [\n        alpha,\n        bravo,\n        charlie,\n      ]\n"
    )]
    #[case::quoted_item_with_comma_keeps_quotes(
        "- [ a, \"Up, up and away!\", b ]\n",
        80,
        true,
        2,
        "- [a, \"Up, up and away!\", b]\n"
    )]
    #[case::quoted_item_with_comma_keeps_quotes_when_broken(
        "- [ a, \"Up, up and away!\", b ]\n",
        20,
        true,
        2,
        "- [\n    a,\n    \"Up, up and away!\",\n    b,\n  ]\n"
    )]
    #[case::quoted_mapping_value_and_key_keep_quotes(
        "a: {b: \"x, y\", \"c]d\": 1}\n",
        80,
        true,
        2,
        "a: { b: \"x, y\", \"c]d\": 1 }\n"
    )]
    #[case::single_quoted_item_with_comma("k: [ 'x, y' ]\n", 80, true, 2, "k: [\"x, y\"]\n")]
    #[case::anchored_quoted_item_with_comma(
        "k: [ &a \"x, y\" ]\n",
        80,
        true,
        2,
        "k: [&a \"x, y\"]\n"
    )]
    #[case::tagged_quoted_item_with_comma(
        "k: [ !t \"x, y\" ]\n",
        80,
        true,
        2,
        "k: [!t \"x, y\"]\n"
    )]
    #[case::quoted_trailing_colon_item_in_flow_seq(
        "k: [\"a:\", b]\n",
        80,
        true,
        2,
        "k: [\"a:\", b]\n"
    )]
    #[case::quoted_trailing_colon_value_in_flow_map(
        "k: {x: \"a:\"}\n",
        80,
        true,
        2,
        "k: { x: \"a:\" }\n"
    )]
    #[case::quoted_trailing_colon_block_value("k: \"a:\"\n", 80, true, 2, "k: \"a:\"\n")]
    #[case::quoted_trailing_colon_block_seq_item("- \"a:\"\n", 80, true, 2, "- \"a:\"\n")]
    #[case::quoted_trailing_colon_block_key("\"a:\": 1\n", 80, true, 2, "\"a:\": 1\n")]
    #[case::quoted_trailing_colon_flow_key("{\"a:\": 1}\n", 80, true, 2, "{ \"a:\": 1 }\n")]
    fn flow_output_is_valid_and_stable(
        #[case] input: &str,
        #[case] print_width: usize,
        #[case] bracket_spacing: bool,
        #[case] tab_width: usize,
        #[case] expected: &str,
    ) {
        let opts = YamlFormatOptions {
            print_width,
            tab_width,
            bracket_spacing,
            ..default_opts()
        };
        let output = format_yaml(input, &opts);
        assert_eq!(output, expected);
        assert!(
            rlsp_yaml_parser::load(&output).is_ok(),
            "output does not load: {output:?}"
        );
        assert_eq!(format_yaml(&output, &opts), output, "second format differs");

        // Same data: both sides normalise to block style, which has no layout choices.
        let block_opts = YamlFormatOptions {
            format_enforce_block_style: true,
            ..opts
        };
        assert_eq!(
            format_yaml(input, &block_opts),
            format_yaml(&output, &block_opts),
            "output carries different data than the input"
        );
    }

    // `single_quote` decides the quote style of a quoted flow item, keys
    // included, except for values holding `'`, which stay double-quoted.
    #[rstest]
    #[case::single_quoted_source("k: ['x, y']\n", "k: ['x, y']\n")]
    #[case::double_quoted_source("k: [\"x, y\"]\n", "k: ['x, y']\n")]
    #[case::value_with_apostrophe("k: [\"it's, ok\"]\n", "k: [\"it's, ok\"]\n")]
    #[case::flow_key("{\"x,y\": 1}\n", "{ 'x,y': 1 }\n")]
    fn flow_item_with_indicator_honours_single_quote(#[case] input: &str, #[case] expected: &str) {
        let opts = YamlFormatOptions {
            single_quote: true,
            ..default_opts()
        };
        let output = format_yaml(input, &opts);
        assert_eq!(output, expected);
        assert_eq!(format_yaml(&output, &opts), output, "second format differs");
    }

    // ---- Group K: Anchor preservation ----

    // K1: Anchor on a scalar value is preserved.
    #[test]
    fn anchor_scalar_preserved() {
        let result = format_yaml("key: &anchor value\n", &default_opts());
        assert_eq!(result, "key: &anchor value\n");
    }

    // K2: Anchor on a block mapping value is preserved.
    #[test]
    fn anchor_block_mapping_preserved() {
        let result = format_yaml("defaults: &defaults\n  timeout: 30\n", &default_opts());
        assert_eq!(result, "defaults: &defaults\n  timeout: 30\n");
    }

    // K3: Anchor on a block sequence value is preserved.
    #[test]
    fn anchor_block_sequence_preserved() {
        let result = format_yaml("items: &mylist\n  - a\n  - b\n", &default_opts());
        assert_eq!(result, "items: &mylist\n  - a\n  - b\n");
    }

    // K4: Anchor on a flow mapping value is preserved.
    #[test]
    fn anchor_flow_mapping_preserved() {
        let result = format_yaml("key: &anchor {a: 1}\n", &default_opts());
        assert!(result.contains("&anchor"), "anchor missing: {result:?}");
    }

    // K5: Anchor on a flow sequence value is preserved.
    #[test]
    fn anchor_flow_sequence_preserved() {
        let result = format_yaml("key: &anchor [a, b]\n", &default_opts());
        assert_eq!(result, "key: &anchor [a, b]\n");
    }

    // K6: Anchor on a block-mapping sequence item is preserved.
    #[test]
    fn anchor_sequence_item_block_mapping_preserved() {
        let result = format_yaml("items:\n  - &item\n    key: val\n", &default_opts());
        assert_eq!(result, "items:\n  - &item\n    key: val\n");
    }

    // K7: Alias reference (`*name`) is preserved (regression guard).
    #[test]
    fn alias_reference_preserved() {
        let result = format_yaml(
            "defaults: &defaults\n  timeout: 30\nservice:\n  <<: *defaults\n",
            &default_opts(),
        );
        assert!(result.contains("&defaults"), "anchor missing: {result:?}");
        assert!(result.contains("*defaults"), "alias missing: {result:?}");
    }

    // K8: Anchor+alias round-trip is idempotent.
    #[test]
    fn anchor_alias_idempotent() {
        let input = "defaults: &defaults\n  timeout: 30\nservice:\n  <<: *defaults\n";
        let first = format_yaml(input, &default_opts());
        let second = format_yaml(&first, &default_opts());
        assert_eq!(first, second, "anchor/alias not idempotent: {first:?}");
    }

    // AP-2: Anchor on a top-level plain scalar is preserved.
    #[test]
    fn anchor_on_top_level_scalar_preserved() {
        let result = format_yaml("&doc hello\n", &default_opts());
        assert_eq!(result, "&doc hello\n");
    }

    // AP-10: Anchor and alias round-trip on a sequence value.
    #[test]
    fn anchor_and_alias_round_trip_sequence() {
        let input = "base: &base\n  - x\n  - y\nextended:\n  - *base\n";
        let result = format_yaml(input, &default_opts());
        assert!(result.contains("&base"), "anchor missing: {result:?}");
        assert!(result.contains("- x"), "sequence item missing: {result:?}");
        assert!(result.contains("*base"), "alias missing: {result:?}");
    }

    // AP-12: Anchor and user tag on same scalar — anchor precedes tag (YAML spec §6.8.1).
    #[test]
    fn anchor_before_tag_on_scalar() {
        let result = format_yaml("item: &myanchor !mytag value\n", &default_opts());
        assert!(result.contains("&myanchor"), "anchor missing: {result:?}");
        assert!(result.contains("!mytag"), "tag missing: {result:?}");
        assert!(result.contains("value"), "value missing: {result:?}");
        // Anchor must precede tag in the output string (YAML spec §6.8.1).
        // Split on the tag: the prefix must contain the anchor.
        let before_tag = result.split("!mytag").next().unwrap_or("");
        assert!(
            before_tag.contains("&myanchor"),
            "anchor must precede tag per YAML spec §6.8.1: {result:?}"
        );
    }

    // AP-13: Anchor coexists with trailing inline comment.
    #[test]
    fn anchor_with_trailing_comment_preserved() {
        let result = format_yaml("key: &anchor value # inline comment\n", &default_opts());
        assert!(
            result.contains("&anchor value"),
            "anchor+value missing: {result:?}"
        );
        assert!(
            result.contains("# inline comment"),
            "comment missing: {result:?}"
        );
    }

    // AP-14: Anchor on an empty flow mapping is preserved.
    #[test]
    fn anchor_on_empty_flow_mapping_preserved() {
        let result = format_yaml("empty: &empty {}\n", &default_opts());
        assert_eq!(result, "empty: &empty {}\n");
    }

    // AP-15: Anchor on an empty flow sequence is preserved.
    #[test]
    fn anchor_on_empty_flow_sequence_preserved() {
        let result = format_yaml("empty: &empty []\n", &default_opts());
        assert_eq!(result, "empty: &empty []\n");
    }

    // AP-16: No spurious `&` sigil is injected when no anchor is defined.
    #[test]
    fn no_spurious_anchor_when_none() {
        let result = format_yaml("key: value\n", &default_opts());
        assert!(
            !result.contains('&'),
            "spurious anchor in output: {result:?}"
        );
    }

    // ---- Group L: Document marker flag emission ----

    // FM-1 (spike): Single bare document — no `---` or `...` emitted
    #[test]
    fn bare_document_emits_no_markers() {
        let result = format_yaml("key: value\n", &default_opts());
        assert!(result.contains("key: value"), "content missing: {result:?}");
        assert!(
            !result.contains("---"),
            "unexpected `---` in output: {result:?}"
        );
        assert!(
            !result.contains("..."),
            "unexpected `...` in output: {result:?}"
        );
    }

    // FM-2: Single document with explicit `---` start → `---` preserved in output
    #[test]
    fn explicit_start_marker_preserved() {
        let result = format_yaml("---\nkey: value\n", &default_opts());
        assert!(
            result.contains("---"),
            "`---` missing from output: {result:?}"
        );
    }

    // FM-3: Single document with explicit `...` end → `...` preserved in output
    #[test]
    fn explicit_end_marker_preserved() {
        let result = format_yaml("key: value\n...\n", &default_opts());
        assert!(
            result.contains("..."),
            "`...` missing from output: {result:?}"
        );
    }

    // A comment after the root scalar must not hide the `...` that follows it
    #[rstest]
    #[case::comment_line_before_marker("v\n# d\n...\n")]
    #[case::indented_comment_line_before_marker("v\n  # d\n...\n")]
    #[case::trailing_comment_before_marker("v # c\n...\n")]
    fn explicit_end_marker_preserved_after_root_scalar_with_comment(#[case] input: &str) {
        let result = format_yaml(input, &default_opts());
        assert!(
            result.trim_end().ends_with("..."),
            "`...` missing from output: {result:?}"
        );
        assert_eq!(format_yaml(&result, &default_opts()), result);
    }

    // The loader stores a block scalar's header comment as its trailing
    // comment; the formatter prints it on the header line, never after the
    // scalar's content, where it would become part of the value.
    #[rstest]
    #[case::literal_value("a: | # c\n  t\nb: 1\n", "a: | # c\n  t\nb: 1\n", "t\n")]
    #[case::folded_value("a: > # c\n  t\n", "a: > # c\n  t\n", "t\n")]
    #[case::literal_item("- | # c\n  t\n- x\n", "- | # c\n  t\n- x\n", "t\n")]
    #[case::literal_explicit_key_value("? k\n: | # c\n  t\n", "k: | # c\n  t\n", "t\n")]
    fn block_scalar_header_comment_stays_in_the_header(
        #[case] input: &str,
        #[case] expected: &str,
        #[case] value: &str,
    ) {
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, expected);
        assert!(
            scalar_values(&output).iter().any(|v| v == value),
            "the value must stay {value:?}: {output:?}"
        );
    }

    // FM-4: Single document with both `---` and `...` → both preserved
    #[test]
    fn both_markers_preserved() {
        let result = format_yaml("---\nkey: value\n...\n", &default_opts());
        assert!(
            result.contains("---"),
            "`---` missing from output: {result:?}"
        );
        assert!(
            result.contains("..."),
            "`...` missing from output: {result:?}"
        );
    }

    // FM-5: Multi-document — `---` separator always emitted between docs
    #[test]
    fn multi_document_separator_always_emitted() {
        let result = format_yaml("doc1: a\n---\ndoc2: b\n", &default_opts());
        assert!(
            result.contains("---"),
            "`---` separator missing: {result:?}"
        );
        assert!(
            result.contains("doc1: a"),
            "doc1 content missing: {result:?}"
        );
        assert!(
            result.contains("doc2: b"),
            "doc2 content missing: {result:?}"
        );
    }

    // FM-6: Multi-document — `...` terminator on first doc only, not second
    #[test]
    fn explicit_end_only_on_first_document() {
        let result = format_yaml("doc1: a\n...\n---\ndoc2: b\n", &default_opts());
        assert!(
            result.contains("---"),
            "`---` separator missing: {result:?}"
        );
        // The full output should be exactly: doc1 content, ..., ---, doc2 content.
        // The `...` appears before `doc2: b`, not after it.
        assert!(
            result.contains("..."),
            "`...` missing from output: {result:?}"
        );
        assert!(
            result.find("...") < result.find("doc2: b"),
            "`...` should appear before doc2, got: {result:?}"
        );
        // The portion after `doc2: b` must not contain `...`.
        let after_doc2 = result.find("doc2: b").map_or("", |pos| &result[pos..]);
        assert!(
            !after_doc2.contains("..."),
            "unexpected `...` after doc2: {result:?}"
        );
    }

    // FM-7: Multi-document — `...` on all documents → all preserved
    #[test]
    fn explicit_end_on_all_documents_preserved() {
        let result = format_yaml("doc1: a\n...\n---\ndoc2: b\n...\n", &default_opts());
        // Both `...` markers should be present
        let count = result.matches("...").count();
        assert_eq!(
            count, 2,
            "expected 2 `...` markers, got {count}: {result:?}"
        );
    }

    // ---- Group: multi-line plain scalar followed by a comment line ----

    #[rstest]
    #[case::before_next_key("a:\n  v\n  w\n# d\nb: 1\n", "a: v w\n# d\nb: 1\n")]
    #[case::at_end_of_input("a:\n  v\n  w\n# d\n", "a: v w\n# d\n")]
    fn comment_line_after_multiline_plain_scalar_is_stable(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let first = format_yaml(input, &default_opts());
        assert_eq!(first, expected);
        assert_eq!(format_yaml(&first, &default_opts()), first);
    }

    // ---- Group: document-level comments ----

    /// The comments around each document's root as the loader stores them
    /// (before `---`, after `---`, after the root, after `...`); a stream
    /// without a document yields its comment events as one entry.
    fn document_comment_lists(yaml: &str) -> Vec<[Vec<String>; 4]> {
        let docs = rlsp_yaml_parser::load(yaml).expect("test input must parse");
        if docs.is_empty() {
            let comments = stream_comments(yaml).expect("test input must parse");
            let comments = comments
                .into_iter()
                .map(|(_, comment)| comment.to_string())
                .collect();
            return vec![[comments, Vec::new(), Vec::new(), Vec::new()]];
        }
        docs.into_iter()
            .map(|d| {
                [
                    d.prefix_comments,
                    d.comments,
                    d.end_comments,
                    d.after_end_comments,
                ]
            })
            .collect()
    }

    /// `output` is a fixed point of `format_yaml` and holds the comments of
    /// `yaml` in the same lists.
    fn assert_comments_survive(yaml: &str, output: &str, opts: &YamlFormatOptions) {
        assert_eq!(format_yaml(output, opts), output, "output is not stable");
        assert_eq!(
            document_comment_lists(output),
            document_comment_lists(yaml),
            "comments differ between input {yaml:?} and output {output:?}"
        );
    }

    fn assert_formats_to(yaml: &str, expected: &str) {
        let output = format_yaml(yaml, &default_opts());
        assert_eq!(output, expected);
        assert_comments_survive(yaml, &output, &default_opts());
    }

    #[rstest]
    #[case::own_line_after_marker("---\n# c\na: 1\n", "---\n# c\na: 1\n")]
    #[case::prefix_before_marker("# c\n---\na: 1\n", "# c\n---\na: 1\n")]
    #[case::end_comment_before_marker("a: v\n# d\n---\nb: 1\n", "a: v\n# d\n---\nb: 1\n")]
    #[case::root_scalar_trailing_comment_before_marker("v # c\n---\nw\n", "v # c\n---\nw\n")]
    #[case::end_and_prefix_around_document_end(
        "a: 1\n# d\n...\n# e\n---\nb: 2\n",
        "a: 1\n# d\n...\n# e\n---\nb: 2\n"
    )]
    #[case::marker_line_comment_moves_below_marker("--- # c\na: 1\n", "---\n# c\na: 1\n")]
    #[case::directive_line_comment_moves_above_the_directives(
        "%YAML 1.2 # c\n---\na: 1\n",
        "# c\n%YAML 1.2\n---\na: 1\n"
    )]
    // The blank line below the directive line stood below the comment, which
    // moves above the directives: it stays out, also on a second format.
    #[case::blank_line_below_a_directive_line_comment(
        "%YAML 1.2 # c\n\t\n---\n",
        "# c\n%YAML 1.2\n---\n"
    )]
    #[case::blank_line_below_a_comment_between_directive_and_marker(
        "%YAML 1.2\n# c\n\t\n---\n",
        "# c\n\n%YAML 1.2\n---\n"
    )]
    #[case::document_end_line_comment_moves_below("a: 1\n... # c\n", "a: 1\n...\n# c\n")]
    #[case::comment_only_stream("# only\n", "# only\n")]
    #[case::second_document_after_the_end_marker_keeps_its_comment_above_it(
        "a: 1\n...\n# e\nb: 2\n",
        "a: 1\n...\n# e\nb: 2\n"
    )]
    #[case::end_comment_without_document_end(
        "a: 1\n# d\n---\nb: 1\n# e\n",
        "a: 1\n# d\n---\nb: 1\n# e\n"
    )]
    #[case::comment_after_marker_of_second_document(
        "a: 1\n---\n# x\nb: 2\n",
        "a: 1\n---\n# x\nb: 2\n"
    )]
    #[case::after_end_comments_keep_order("a: 1\n...\n# e1\n# e2\n", "a: 1\n...\n# e1\n# e2\n")]
    #[case::nested_tail_leaves_its_indent("a:\n  b: 1\n  # tail\n", "a:\n  b: 1\n# tail\n")]
    #[case::sequence_tail("- a\n- b\n# tail\n", "- a\n- b\n# tail\n")]
    #[case::comment_before_last_scalar_value_moves_after_root("a:\n  # c\n  v\n", "a: v\n# c\n")]
    #[case::root_scalar_end_comment("v\n# c\n", "v\n# c\n")]
    #[case::key_value_then_comment_line("key: value\n# next\n", "key: value\n# next\n")]
    fn document_comment_is_printed_at_its_place(#[case] input: &str, #[case] expected: &str) {
        assert_formats_to(input, expected);
    }

    #[rstest]
    #[case::comment_under_empty_value("a:\n  # c\n")]
    #[case::comment_only_with_document_end("# c\n...\n")]
    #[case::empty_documents_with_comments("# a\n---\n# b\n---\n# c\n")]
    #[case::comment_after_end_of_empty_document("---\n...\n# e\n")]
    #[case::comment_only_across_markers("# a\n---\n# b\n")]
    #[case::keep_chomp_blank_then_end_comment("a: |+\n  t\n\n# d\n")]
    #[case::comment_with_nel_stays_one_line("# a\u{85}b\na: 1\n")]
    #[case::comment_looks_like_yaml("# ---\n# ...\n# - x\n# a: \"b\na: 1\n")]
    #[case::comment_with_unbalanced_quotes("# it's \"odd\na: 1\n")]
    #[case::comment_with_inner_hash_unicode_and_trailing_spaces("# a # b ü 日本  \n---\na: 1\n")]
    #[case::hash_inside_plain_scalar_then_real_comment("a: b#c # d\n")]
    #[case::multiline_double_quoted_hash_line_is_no_comment("a: \"x\n  # y\"\nb: 1\n")]
    fn document_comment_survives_formatting(#[case] input: &str) {
        let output = format_yaml(input, &default_opts());
        assert_comments_survive(input, &output, &default_opts());
    }

    #[rstest]
    #[case::unchanged_single_line_comment("# c\na: 1\n")]
    #[case::unchanged_nel_comment("# a\u{85}b\na: 1\n")]
    #[case::unchanged_modeline_like_comment("# yaml-language-server: $schema=x\na: 1\n")]
    #[case::unchanged_comment_without_space("#nospace\na: 1\n")]
    #[case::unchanged_comment_with_two_spaces("#  two\na: 1\n")]
    #[case::unchanged_comment_with_trailing_spaces("# t  \na: 1\n")]
    #[case::unchanged_comment_with_inner_hash_and_unicode("# a # b ü 日本\na: 1\n")]
    #[case::unchanged_unbalanced_quotes("# it's \"odd\na: 1\n")]
    #[case::unchanged_yaml_looking_text("# ---\n# ...\n# - x\na: 1\n")]
    #[case::unchanged_comment_without_text("#\na: 1\n")]
    fn comment_text_is_printed_verbatim(#[case] input: &str) {
        assert_formats_to(input, input);
    }

    #[test]
    fn comment_longer_than_print_width_is_not_wrapped() {
        let comment = format!("# {}", "word ".repeat(30));
        let input = format!("{comment}\n---\n{comment}\na: 1\n{comment}\n...\n{comment}\n");
        for print_width in [20, 80] {
            let opts = YamlFormatOptions {
                print_width,
                ..default_opts()
            };
            assert_eq!(format_yaml(&input, &opts), input);
        }
    }

    #[test]
    fn modeline_after_marker_stays_a_line_of_its_own() {
        let output = format_yaml(
            "--- # yaml-language-server: $schema=x\na: 1\n",
            &default_opts(),
        );
        assert_eq!(output, "---\n# yaml-language-server: $schema=x\na: 1\n");
    }

    #[test]
    fn comments_keep_source_order_across_document_lists() {
        let input = "# one\n---\n# two\na: 1\n# three\n...\n# four\n---\n# five\nb: 2\n# six\n...\n# seven\n";
        assert_formats_to(input, input);
    }

    #[test]
    fn modeline_written_after_marker_acts_as_modeline_in_the_output() {
        let input = "--- # yaml-language-server: $schema=x\na: 1\n";
        assert_eq!(crate::schema::association::extract_schema_url(input), None);
        let output = format_yaml(input, &default_opts());
        assert_eq!(
            crate::schema::association::extract_schema_url(&output),
            Some("x".to_string())
        );
    }

    #[test]
    fn modeline_on_its_own_line_keeps_its_line() {
        let input = "# yaml-language-server: $schema=x\n---\na: 1\n";
        assert_formats_to(input, input);
        let input = "---\n# yaml-language-server: $schema=x\na: 1\n";
        assert_formats_to(input, input);
    }

    #[test]
    fn first_of_several_modelines_stays_first_across_document_lists() {
        let input = "# yaml-language-server: $schema=first\n---\n# yaml-language-server: $schema=second\na: 1\n# yaml-language-server: $schema=third\n";
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, input);
        assert_eq!(
            crate::schema::association::extract_schema_url(&output),
            Some("first".to_string())
        );
    }

    #[rstest]
    #[case::directly_above_key(
        "a: 1\n# rlsp-yaml-disable-next-line\nb: 2\n",
        "a: 1\n# rlsp-yaml-disable-next-line\nb: 2\n"
    )]
    #[case::blank_line_before_comment_is_kept(
        "a: 1\n\n# rlsp-yaml-disable-next-line\nb: 2\n",
        "a: 1\n\n# rlsp-yaml-disable-next-line\nb: 2\n"
    )]
    #[case::crlf_input(
        "a: 1\r\n\r\n# rlsp-yaml-disable-next-line\r\nb: 2\r\n",
        "a: 1\n\n# rlsp-yaml-disable-next-line\nb: 2\n"
    )]
    #[case::after_changed_line(
        "a: 'q'\n# rlsp-yaml-disable-next-line\nb: 2\n",
        "a: \"q\"\n# rlsp-yaml-disable-next-line\nb: 2\n"
    )]
    fn suppression_comment_stays_directly_above_its_line(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, expected);
        let target = output
            .lines()
            .position(|l| l == "b: 2")
            .expect("b: 2 is in the output");
        let suppression = crate::validation::suppression::build_suppression_map(&output);
        assert!(suppression.is_suppressed(u32::try_from(target).expect("fits"), "any"));
    }

    #[test]
    fn marker_line_suppression_comments_become_active_on_their_own_line() {
        let output = format_yaml("--- # rlsp-yaml-disable-file\na: 1\n", &default_opts());
        assert_eq!(output, "---\n# rlsp-yaml-disable-file\na: 1\n");
        let suppression = crate::validation::suppression::build_suppression_map(&output);
        assert!(suppression.is_suppressed(0, "any"));
    }

    // Prettier prints one space before a comment at the end of a line; the
    // comment stays at its entry and the data stays the same.
    #[rstest]
    #[case::after_a_plain_scalar("a: b   # c\n", "a: b # c\n")]
    #[case::after_a_single_quoted_scalar("a: 'x y'  # c\n", "a: \"x y\" # c\n")]
    #[case::after_a_double_quoted_scalar("a: \"x: y\"  # c\n", "a: \"x: y\" # c\n")]
    #[case::after_a_tab("a: 1\t# c\n", "a: 1 # c\n")]
    #[case::after_a_key_with_a_block_value("a:   # c\n  b: 1\n", "a: # c\n  b: 1\n")]
    #[case::after_an_anchor_alone("a: &x   # c\nb: 1\n", "a: &x # c\nb: 1\n")]
    #[case::after_a_sequence_item("- a   # c\n- b\n", "- a # c\n- b\n")]
    #[case::on_a_literal_header("a: |   # c\n  t\n", "a: | # c\n  t\n")]
    #[case::on_a_header_with_indicators("a: >2-  # c\n   t\n", "a: >2- # c\n   t\n")]
    #[case::on_a_header_with_keep("a: |+  # c\n  t\n\n", "a: |+ # c\n  t\n\n")]
    #[case::in_a_flow_sequence("[a,   # c\n b]\n", "[\n  a, # c\n  b,\n]\n")]
    #[case::in_a_flow_mapping("{a: 1   # c\n, b: 2}\n", "{\n  a: 1, # c\n  b: 2,\n}\n")]
    #[case::after_a_root_scalar("\"q: r\"   # c\n", "\"q: r\" # c\n")]
    #[case::after_the_root_of_a_marked_document("--- a   # c\n", "---\na # c\n")]
    fn one_space_stands_before_a_comment_at_the_end_of_a_line(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_formats_to(input, expected);
        assert_comments_stay_at_their_elements(input, &default_opts(), "default");
    }

    #[rstest]
    #[case::apostrophe_in_plain_scalar("a: don't # c\n", "a: don't # c\n")]
    #[case::single_quoted_with_escaped_quote("k: 'it''s' # c\n", "k: \"it's\" # c\n")]
    #[case::hash_inside_double_quotes("a: \"x # y\" # c\n", "a: \"x # y\" # c\n")]
    #[case::blank_lines_and_hash_line_in_literal(
        "a: |\n  x\n\n  # y\n\n  z\n# e\n",
        "a: |\n  x\n\n  # y\n\n  z\n# e\n"
    )]
    fn comment_like_text_in_scalars_stays_in_the_scalar(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_formats_to(input, expected);
        let values = |text: &str| -> Vec<String> {
            let docs = rlsp_yaml_parser::load(text).expect("test input must parse");
            let Node::Mapping { entries, .. } = &docs[0].root else {
                panic!("test input must be a mapping");
            };
            entries
                .iter()
                .filter_map(|(_, v)| match v {
                    Node::Scalar { value, .. } => Some(value.clone()),
                    Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => None,
                })
                .collect()
        };
        assert_eq!(values(&format_yaml(input, &default_opts())), values(input));
    }

    #[test]
    fn comment_above_each_key_is_kept() {
        assert_formats_to(
            "# first\nname: 'P'\n# second\non: x\n",
            "# first\nname: \"P\"\n# second\non: x\n",
        );
    }

    #[test]
    fn hash_line_at_end_of_block_scalar_is_content_not_a_comment() {
        assert_formats_to("a: |\n  t\n  # d\n", "a: |\n  t\n  # d\n");
    }

    #[rstest]
    #[case::hash_line_at_start("a: |\n  # d\n  t\n")]
    #[case::content_hash_line_then_end_comment("a: |\n  t\n  # d\n# e\n")]
    #[case::column_zero_comment_after_scalar("a: |\n  t\n# d\n")]
    #[case::column_zero_comment_before_next_key("a: |\n  t\n# d\nb: 1\n")]
    #[case::keep_chomp_comment_before_next_key("a: |+\n  t\n\n# d\nb: 1\n")]
    fn block_scalar_hash_lines_are_not_counted_as_comments(#[case] input: &str) {
        assert_formats_to(input, input);
    }

    #[rstest]
    #[case::header_comment_and_blank_line_kept("# h\n\na: 1\n", "# h\n\na: 1\n")]
    #[case::blank_lines_between_comment_groups_collapse(
        "# a\n\n\n# b\n\na: 1\n",
        "# a\n\n# b\n\na: 1\n"
    )]
    #[case::blank_line_before_end_comment("a: 1\n\n# d\n---\nb: 2\n", "a: 1\n\n# d\n---\nb: 2\n")]
    #[case::blank_line_between_end_comment_and_marker(
        "a: 1\n# d\n\n---\nb: 2\n",
        "a: 1\n# d\n\n---\nb: 2\n"
    )]
    #[case::blank_line_below_the_document_end_is_removed(
        "a: 1\n\n# d\n...\n\n# e\n\n# f\n",
        "a: 1\n\n# d\n...\n# e\n\n# f\n"
    )]
    #[case::comment_only_stream_keeps_blank_line("# a\n\n# b\n", "# a\n\n# b\n")]
    #[case::comment_only_stream_drops_leading_blank_lines("\n\n# a\n", "# a\n")]
    #[case::comment_only_stream_drops_trailing_blank_lines("# a\n\n\n", "# a\n")]
    #[case::comment_only_stream_drops_indent("   # ind\n#nospace\n#\n", "# ind\n#nospace\n#\n")]
    fn blank_lines_around_document_comments_are_restored(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_formats_to(input, expected);
    }

    #[rstest]
    #[case::empty("")]
    #[case::newline("\n")]
    #[case::spaces("   \n")]
    #[case::document_end_marker("...\n")]
    fn input_without_comment_formats_to_empty(#[case] input: &str) {
        assert_eq!(format_yaml(input, &default_opts()), "");
    }

    #[rstest]
    #[case::empty_root("---\n", "---\n")]
    #[case::empty_root_after_document("a: 1\n---\n", "a: 1\n---\n")]
    #[case::comment_after_empty_root_marker("--- # c\n", "---\n# c\n")]
    #[case::anchored_empty_root("--- &a\n", "---\n&a\n")]
    #[case::tagged_empty_root("--- !t\n", "---\n!t\n")]
    #[case::core_tagged_empty_root("--- !!null\n", "---\n!!null\n")]
    #[case::anchored_and_tagged_empty_root("--- &a !t\n", "---\n&a !t\n")]
    fn last_document_prints_its_root_unless_it_prints_nothing(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        for single_quote in [false, true] {
            let opts = YamlFormatOptions {
                single_quote,
                ..default_opts()
            };
            assert_eq!(format_yaml(input, &opts), expected);
        }
    }

    #[test]
    fn last_document_prints_a_quoted_empty_root() {
        let single_quote = YamlFormatOptions {
            single_quote: true,
            ..default_opts()
        };

        assert_eq!(format_yaml("--- \"\"\n", &default_opts()), "---\n\"\"\n");
        assert_eq!(format_yaml("--- \"\"\n", &single_quote), "---\n''\n");
    }

    #[test]
    fn comment_only_stream_with_unprintable_character_is_returned_unchanged() {
        let input = "# a\n# \u{1}\n";
        assert_eq!(format_yaml(input, &default_opts()), input);
    }

    #[rstest]
    #[case::comment_only("# a\r\n# b\r\n", "# a\n# b\n")]
    #[case::document_level_comments(
        "a: 1\r\n# d\r\n---\r\nb: 2\r\n# e\r\n",
        "a: 1\n# d\n---\nb: 2\n# e\n"
    )]
    #[case::prefix_and_marker_comments("# c\r\n---\r\n# m\r\na: 1\r\n", "# c\n---\n# m\na: 1\n")]
    #[case::lone_cr_line_endings("# a\r\r# b\ra: 1\r", "# a\n\n# b\na: 1\n")]
    fn crlf_input_prints_document_comments_without_carriage_returns(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, expected);
        assert!(!output.contains('\r'));
    }

    #[test]
    fn comment_only_stream_uses_the_requested_line_ending() {
        let opts = YamlFormatOptions {
            line_ending: LineEnding::Crlf,
            ..default_opts()
        };
        assert_eq!(format_yaml("# a\n\n# b\n", &opts), "# a\r\n\r\n# b\r\n");
        let opts = YamlFormatOptions {
            line_ending: LineEnding::Cr,
            ..default_opts()
        };
        assert_eq!(format_yaml("# a\n# b\n", &opts), "# a\r# b\r");
    }

    #[test]
    fn comment_only_stream_without_final_newline() {
        let opts = YamlFormatOptions {
            insert_final_newline: false,
            ..default_opts()
        };
        assert_eq!(format_yaml("# only\n", &opts), "# only");
    }

    #[test]
    fn document_comments_do_not_depend_on_style_options() {
        let input =
            "# p\n---\n# m\na: \"x\"\n# e\n...\n# z\n---\n# m2\nb: [1, 2]\n# e2\n...\n# after\n";
        let expected = format_yaml(input, &default_opts());
        for opts in [
            YamlFormatOptions {
                print_width: 20,
                ..default_opts()
            },
            YamlFormatOptions {
                format_enforce_block_style: true,
                ..default_opts()
            },
            YamlFormatOptions {
                preserve_quotes: true,
                ..default_opts()
            },
            YamlFormatOptions {
                single_quote: true,
                ..default_opts()
            },
        ] {
            let output = format_yaml(input, &opts);
            assert_eq!(
                document_comment_lists(&output),
                document_comment_lists(input)
            );
            assert_eq!(output.lines().filter(|l| l.starts_with('#')).count(), 7);
            assert_eq!(expected.lines().filter(|l| l.starts_with('#')).count(), 7);
        }
    }

    #[test]
    fn duplicate_key_removal_leaves_document_comments_in_place() {
        let opts = YamlFormatOptions {
            format_remove_duplicate_keys: true,
            ..default_opts()
        };
        let output = format_yaml("# p\n---\n# m\na: 1\na: 2\n# e\n...\n# z\n", &opts);
        assert_eq!(output, "# p\n---\n# m\na: 2\n# e\n...\n# z\n");
    }

    #[test]
    fn many_comment_lines_and_documents_format_without_blowup() {
        let comments = "# c\n".repeat(20_000);
        assert_eq!(format_yaml(&comments, &default_opts()), comments);
        let documents = "# c\n---\na: 1\n".repeat(20_000);
        let output = format_yaml(&documents, &default_opts());
        assert_eq!(output.lines().filter(|l| *l == "# c").count(), 20_000);
    }

    // ---- Group: blank lines never change a scalar value ----

    /// Every scalar value of `yaml`, keys included, in document order.
    fn scalar_values(yaml: &str) -> Vec<String> {
        fn collect(node: &Node<Span>, out: &mut Vec<String>) {
            match node {
                Node::Scalar { value, .. } => out.push(value.clone()),
                Node::Alias { name, .. } => out.push(format!("*{name}")),
                Node::Mapping { entries, .. } => {
                    for (key, value) in entries {
                        collect(key, out);
                        collect(value, out);
                    }
                }
                Node::Sequence { items, .. } => {
                    for item in items {
                        collect(item, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for doc in rlsp_yaml_parser::load(yaml).expect("test input must parse") {
            collect(&doc.root, &mut out);
        }
        out
    }

    #[rstest]
    #[case::literal_line_equals_changed_line(
        "a: 1\n\nb: 'y'\nc: |\n  b: \"y\"\n  z\n",
        "a: 1\n\nb: \"y\"\nc: |\n  b: \"y\"\n  z\n"
    )]
    #[case::folded_line_equals_changed_line(
        "a: 1\n\nb: 'y'\nc: >\n  b: \"y\"\n",
        "a: 1\n\nb: \"y\"\nc: >\n  b: \"y\"\n"
    )]
    #[case::literal_line_equals_changed_sequence_item(
        "- 1\n\n- 'x'\n- |\n  - \"x\"\n  z\n",
        "- 1\n\n- \"x\"\n- |\n  - \"x\"\n  z\n"
    )]
    #[case::literal_in_second_literal(
        "a: |\n  p: \"y\"\n  q\n\nb: |\n  r\n  p: \"y\"\n",
        "a: |\n  p: \"y\"\n  q\n\nb: |\n  r\n  p: \"y\"\n"
    )]
    #[case::multiline_double_quoted_line_equals_changed_line(
        "a: 1\n\nb: 'y'\nc: \"p\n\n  b: \\\"y\\\"\"\n",
        "a: 1\n\nb: \"y\"\nc: \"p\\nb: \\\"y\\\"\"\n"
    )]
    #[case::empty_keep_literal_after_space_only_line(
        "c: |+\n  x\n      \nc: |+\nc: |+\n",
        "c: |+\n  x\n      \nc: |+\nc: |+\n"
    )]
    #[case::empty_keep_literal_after_tab_only_line(
        "- |+\n  \t\n- |+\n- |+\n  q\n",
        "- |+\n  \t\n- |+\n- |+\n  q\n"
    )]
    #[case::empty_keep_literal_after_space_and_tab_line(
        "- |1+\n  \t\n- |+\n- |+\n  q\n",
        "- |2+\n   \t\n- |+\n- |+\n  q\n"
    )]
    #[case::folded_leading_blank_line("k: >\n\n  x y\n", "k: >\n\n  x y\n")]
    #[case::folded_strip_leading_blank_line("k: >-\n\n  z\n", "k: >-\n\n  z\n")]
    #[case::folded_leading_and_inner_blank_line("k: >\n\n  x\n\n  y\n", "k: >\n\n  x\n\n  y\n")]
    #[case::folded_keep_trailing_blank_line_before_comment(
        "b: 1\nk: >+\n  z\n\n# c\n",
        "b: 1\nk: >+\n  z\n\n# c\n"
    )]
    #[case::folded_keep_trailing_blank_line_before_key(
        "k: >+\n  z\n\nb: 1\n",
        "k: >+\n  z\n\nb: 1\n"
    )]
    #[case::two_blank_lines_inside_literal("a: |\n  x\n\n\n  y\n", "a: |\n  x\n\n\n  y\n")]
    #[case::two_leading_blank_lines_in_literal("a: |\n\n\n  x\n", "a: |\n\n\n  x\n")]
    #[case::keep_chomp_trailing_blank_lines_before_next_key(
        "a: |+\n  x\n\n\nb: 1\n",
        "a: |+\n  x\n\n\nb: 1\n"
    )]
    #[case::keep_chomp_trailing_blank_lines_at_end_of_input("a: |+\n  x\n\n", "a: |+\n  x\n\n")]
    #[case::keep_chomp_blank_lines_only("- |+\n\n\n", "- |+\n\n\n")]
    #[case::blank_line_after_clip_literal_separates_it_from_the_next_key(
        "a: |\n  x\n\n\nb: 1\n",
        "a: |\n  x\n\nb: 1\n"
    )]
    #[case::tab_only_line_inside_literal("a: |\n  x\n  \t  \n  y\n", "a: |\n  x\n  \t  \n  y\n")]
    #[case::nested_literal_blank_lines_carry_no_indentation(
        "a:\n  b:\n    - |\n      x\n\n\n      y\n    - |+\n      p\n\n\n  c: 1\n",
        "a:\n  b:\n    - |\n      x\n\n\n      y\n    - |+\n      p\n\n\n  c: 1\n"
    )]
    #[case::nested_folded_blank_line_carries_no_indentation(
        "k:\n  - >\n    t\n\n    u\n",
        "k:\n  - >\n    t\n\n    u\n"
    )]
    fn blank_line_restoration_does_not_enter_a_scalar(#[case] input: &str, #[case] expected: &str) {
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, expected);
        assert_eq!(scalar_values(&output), scalar_values(input));
    }

    #[test]
    fn blank_line_inside_literal_is_restored_only_in_the_same_literal() {
        let input = "a: |\n  x\n\n  y\nb: |\n  x\n  y\n";
        assert_formats_to(input, input);
        assert_eq!(
            scalar_values(&format_yaml(input, &default_opts())),
            scalar_values(input)
        );
    }

    #[rstest]
    #[case::top_level("a: |\n  x\n     \n  y\n", "a: |\n  x\n     \n  y\n")]
    #[case::nested_in_sequence(
        "k:\n  - |\n    x\n       \n    y\n",
        "k:\n  - |\n    x\n       \n    y\n"
    )]
    #[case::keep_chomp("a: |+\n  x\n   \n", "a: |+\n  x\n   \n")]
    fn space_only_value_line_of_a_literal_keeps_its_value(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        // The value line of spaces is content, no blank line to empty.
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, expected);
        assert_eq!(scalar_values(&output), scalar_values(input));
    }

    #[test]
    fn tab_line_of_a_literal_inside_a_sequence_keeps_its_value() {
        let input = "k:\n  - |\n    x\n    \t  \n    y\n";
        assert_formats_to(input, input);
        assert_eq!(
            scalar_values(&format_yaml(input, &default_opts())),
            scalar_values(input)
        );
    }

    #[test]
    fn literal_blank_lines_survive_removal_of_a_duplicate_key() {
        let opts = YamlFormatOptions {
            format_remove_duplicate_keys: true,
            ..default_opts()
        };
        let output = format_yaml("a: |\n  x\n\n  y\nb: |\n  p\nb: 2\n", &opts);
        assert_eq!(output, "a: |\n  x\n\n  y\nb: 2\n");
    }

    // ---- Group: blank lines come back from node and comment positions ----

    /// The lines of `text` that have a blank line above them.
    fn lines_below_a_blank_line(output: &str) -> Vec<&str> {
        let lines: Vec<&str> = output.lines().collect();
        lines
            .windows(2)
            .filter_map(|pair| match pair {
                [above, line] if above.is_empty() && !line.is_empty() => Some(*line),
                _ => None,
            })
            .collect()
    }

    #[rstest]
    #[case::after_a_line_that_is_rewritten("a: \"x\"\n\nb: 1\n\nc: 2\n")]
    #[case::after_an_explicit_entry("? a\n: 1\n\nb: 1\n\nc: 2\n")]
    fn blank_lines_after_a_rewritten_line_stay_with_each_quote_setting(#[case] input: &str) {
        for options in quote_settings() {
            let output = format_yaml(input, &options);
            assert_eq!(lines_below_a_blank_line(&output), ["b: 1", "c: 2"]);
        }
    }

    #[test]
    fn blank_lines_after_a_removed_duplicate_key_stay() {
        let opts = YamlFormatOptions {
            format_remove_duplicate_keys: true,
            ..default_opts()
        };
        let output = format_yaml("a: 1\n\nb: 2\n\nb: 3\n\nc: 4\n\nd: 5\n", &opts);
        assert_eq!(output, "a: 1\n\nb: 3\n\nc: 4\n\nd: 5\n");
    }

    #[rstest]
    #[case::after_a_value_that_gets_fewer_lines("a: x\n  y\n\nb: 1\n", "a: x y\n\nb: 1\n")]
    #[case::above_a_comment_on_its_own_line(
        "a: 1\n\n# c\nb: 2\n\n# e\n",
        "a: 1\n\n# c\nb: 2\n\n# e\n"
    )]
    #[case::several_in_a_row_print_as_one("a: 1\n\n\n\nb: 2\n", "a: 1\n\nb: 2\n")]
    #[case::file_of_comments_alone("# a\n\n\n# b\n\n# c\n", "# a\n\n# b\n\n# c\n")]
    #[case::between_a_key_and_its_content("g:\n\n  h: 1\nk: 2\n", "g:\n  h: 1\nk: 2\n")]
    #[case::around_the_document_markers(
        "a: 1\n\n\n---\n\nb: 2\n\n...\n",
        "a: 1\n\n---\nb: 2\n\n...\n"
    )]
    #[case::between_a_key_and_its_value_on_the_next_line("b:\n\n  2\n", "b: 2\n")]
    #[case::not_after_a_block_scalar_with_keep_chomping(
        "a: |+\n  x\nb: 1\n\nc: |+\n\nd: 1\n",
        "a: |+\n  x\nb: 1\n\nc: |+\n\nd: 1\n"
    )]
    fn blank_lines_follow_the_positions_of_nodes_and_comments(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_formats_to(input, expected);
    }

    // The source writes the sequence on two lines and the formatter prints it
    // on more: the comment keeps the blank line above it, and the line of the
    // closing bracket gets none.
    #[test]
    fn blank_lines_in_a_flow_collection_that_gets_more_lines() {
        let input = "k: [a, # c\n\n  # d\n  b\n\n  ]\n";
        let output = format_yaml(input, &default_opts());
        let below_a_blank_line: Vec<&str> = lines_below_a_blank_line(&output)
            .into_iter()
            .map(str::trim)
            .collect();
        assert_eq!(below_a_blank_line, ["# d"]);
        assert_comments_kept(input, &default_opts(), "default");
    }

    #[rstest]
    #[case::empty_value_at_the_end_without_a_line_break("a: 1\n\nb:", "a: 1\n\nb:\n")]
    #[case::empty_item_at_the_end_without_a_line_break("- a\n\n-", "- a\n\n-\n")]
    #[case::block_scalar_header_at_the_end("a: 1\n\nb: |", "a: 1\n\nb: |\n")]
    #[case::comment_at_the_end_without_a_line_break("a: 1\n\n# c", "a: 1\n\n# c\n")]
    #[case::after_a_byte_order_mark("\u{feff}a: 1\n\nb: 2\n", "a: 1\n\nb: 2\n")]
    #[case::multibyte_text_before_and_in_a_comment(
        "\u{e9}: \u{1f600} # \u{e9}\n\n# \u{1f600}\nb: 2\n",
        "\u{e9}: \u{1f600} # \u{e9}\n\n# \u{1f600}\nb: 2\n"
    )]
    #[case::crlf("a: 1\r\n\r\n# c\r\nb: 2\r\n", "a: 1\n\n# c\nb: 2\n")]
    #[case::lone_cr("a: 1\r\r# c\rb: 2\r", "a: 1\n\n# c\nb: 2\n")]
    fn blank_lines_at_the_limits_of_the_text(#[case] input: &str, #[case] expected: &str) {
        // Compared without white space at the end of a line: the test is
        // about the blank lines, not about how an empty value prints.
        let output = format_yaml(input, &default_opts());
        let lines: Vec<&str> = output.lines().map(str::trim_end).collect();
        assert_eq!(lines, expected.lines().collect::<Vec<_>>());
        assert!(output.ends_with('\n'));
    }

    #[test]
    fn comments_at_a_removed_duplicate_key_are_kept_once() {
        let opts = YamlFormatOptions {
            format_remove_duplicate_keys: true,
            ..default_opts()
        };
        let input =
            "# one\na: 1 # two\n\n# three\nb: 2 # four\n\n# five\nb: 3 # six\n\n# seven\nc: 4\n";
        let output = format_yaml(input, &opts);
        for comment in [
            "# one", "# two", "# three", "# four", "# five", "# six", "# seven",
        ] {
            assert_eq!(
                output.matches(comment).count(),
                1,
                "{comment} in {output:?}"
            );
        }
    }

    /// The texts under `tests/prettier/`: Prettier's output and the
    /// formatter's for the yaml-test-suite and the formatter fixtures.
    fn comparison_texts() -> Vec<(String, String)> {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/prettier");
        let mut texts: Vec<(String, String)> = ["expected", "actual"]
            .iter()
            .flat_map(|part| std::fs::read_dir(directory.join(part)).unwrap())
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "yaml")
            })
            .map(|path| {
                (
                    path.display().to_string(),
                    std::fs::read_to_string(&path).unwrap(),
                )
            })
            .collect();
        texts.sort();
        texts
    }

    // The restoration adds blank lines and nothing else, and the text with
    // them loads to the data and the comments of the text without them.
    #[test]
    fn restoring_blank_lines_adds_only_blank_lines_and_keeps_data_and_comments() {
        let without_blank_lines = |text: &str| -> Vec<String> {
            text.lines()
                .filter(|line| !line.trim().is_empty())
                .map(str::to_owned)
                .collect()
        };
        let comments_of = |text: &str| -> Vec<Vec<String>> {
            rlsp_yaml_parser::load(text)
                .unwrap()
                .iter()
                .map(|document| {
                    document
                        .comment_spans()
                        .iter()
                        .map(|span| text[span.start as usize..span.end as usize].to_string())
                        .collect()
                })
                .collect()
        };
        let texts = comparison_texts();
        assert!(texts.len() > 100, "{} texts", texts.len());
        for remove_duplicate_keys in [false, true] {
            let options = YamlFormatOptions {
                format_remove_duplicate_keys: remove_duplicate_keys,
                ..default_opts()
            };
            for (name, text) in &texts {
                let Ok(documents) = options.loader().load(text) else {
                    continue;
                };
                let documents = settle_documents(documents, &options);
                if documents.is_empty() {
                    continue;
                }
                let mut printed = render_documents(&documents, text, &options);
                printed.push('\n');
                let Ok(printed_documents) = options.loader().load(&printed) else {
                    continue;
                };
                let restored =
                    blank_lines::restore_blank_lines(text, &documents, &printed, &options);
                assert_eq!(
                    without_blank_lines(&restored),
                    without_blank_lines(&printed),
                    "{name}"
                );
                assert!(
                    blank_lines::same_content(&restored, &printed_documents, &options),
                    "{name}"
                );
                assert_eq!(comments_of(&restored), comments_of(&printed), "{name}");
            }
        }
    }

    /// A unit of a generated top-level mapping.
    #[derive(Debug, Clone)]
    enum Unit {
        Line(&'static str),
        /// A literal scalar; each content line has 0 to 2 blank lines before it.
        Literal {
            header: &'static str,
            lines: Vec<(usize, &'static str)>,
        },
        /// A folded scalar; each content line has 0 to 2 blank lines before it.
        Folded {
            header: &'static str,
            lines: Vec<(usize, &'static str)>,
        },
    }

    /// Content lines that look like the structure lines of the mapping.
    const BLOCK_LINES: [&str; 6] = ["b: \"y\"", "- \"x\"", "z", "# c", "a: 1", "c: 'q'"];

    /// Content lines of a literal: the above, and lines of spaces or a tab alone.
    const LITERAL_LINES: [&str; 8] = [
        "b: \"y\"", "- \"x\"", "z", "# c", "a: 1", "c: 'q'", "    ", "\t",
    ];

    fn unit_strategy() -> impl Strategy<Value = Unit> {
        let line = prop::sample::select(BLOCK_LINES.to_vec());
        let literal_line = prop::sample::select(LITERAL_LINES.to_vec());
        prop_oneof![
            prop::sample::select(vec![
                "a: 1",
                "b: \"y\"",
                "c: 'q'",
                "d: [1, 2]",
                "e: z",
                "# c",
            ])
            .prop_map(Unit::Line),
            (
                prop::sample::select(vec!["k: |", "k: |-", "k: |+"]),
                prop::collection::vec((0usize..=2, literal_line), 0..=3),
            )
                .prop_map(|(header, lines)| Unit::Literal { header, lines }),
            (
                prop::sample::select(vec!["k: >", "k: >-", "k: >+"]),
                prop::collection::vec((0usize..=2, line), 0..=3),
            )
                .prop_map(|(header, lines)| Unit::Folded { header, lines }),
        ]
    }

    /// One blank line between units, or none; blank lines inside block scalars.
    fn render_units(units: &[(Unit, bool)]) -> String {
        let mut text = String::new();
        for (unit, blank_before) in units {
            if *blank_before {
                text.push('\n');
            }
            match unit {
                Unit::Line(line) => {
                    text.push_str(line);
                    text.push('\n');
                }
                Unit::Literal { header, lines } | Unit::Folded { header, lines } => {
                    text.push_str(header);
                    text.push('\n');
                    for (blanks, line) in lines {
                        text.push_str(&"\n".repeat(*blanks));
                        text.push_str("  ");
                        text.push_str(line);
                        text.push('\n');
                    }
                }
            }
        }
        text
    }

    #[test]
    fn formatting_never_changes_a_scalar_value_across_blank_lines() {
        let mut runner = TestRunner::new_with_rng(
            Config {
                cases: 512,
                max_global_rejects: 8192,
                failure_persistence: None,
                ..Config::default()
            },
            TestRng::from_seed(RngAlgorithm::ChaCha, &[7; 32]),
        );
        let strategy = prop::collection::vec((unit_strategy(), any::<bool>()), 1..=8);
        let result = runner.run(&strategy, |units| {
            let input = render_units(&units);
            if rlsp_yaml_parser::load(&input).is_err() {
                return Err(TestCaseError::reject("generated input does not load"));
            }
            let output = format_yaml(&input, &default_opts());
            prop_assert_eq!(
                scalar_values(&output),
                scalar_values(&input),
                "input {:?}",
                input
            );
            prop_assert_eq!(format_yaml(&output, &default_opts()), output);
            Ok(())
        });
        result.expect("formatting changed a scalar value or was not stable");
    }

    // ---- Group FS: format_subtree unit tests ----

    fn parse_root(src: &str) -> Node<Span> {
        rlsp_yaml_parser::load(src)
            .expect("test input must parse")
            .remove(0)
            .root
    }

    // FS-1: scalar node, base_indent 0 — single line, no indent applied
    #[test]
    fn format_subtree_scalar_base_indent_zero() {
        let node = parse_root("hello");
        let result = format_subtree(&node, "hello", Directives::NONE, &default_opts(), 0);
        assert_eq!(result, "hello");
    }

    // FS-2: scalar node, base_indent 4 — first line never indented
    #[test]
    fn format_subtree_scalar_base_indent_never_indents_first_line() {
        let node = parse_root("hello");
        let result = format_subtree(&node, "hello", Directives::NONE, &default_opts(), 4);
        assert_eq!(result, "hello");
    }

    // FS-3: empty mapping emits `{}` — records mapping_to_parts short-circuit
    #[test]
    fn format_subtree_empty_mapping_emits_inline() {
        let node = parse_root("{}");
        let result = format_subtree(&node, "{}", Directives::NONE, &default_opts(), 0);
        assert_eq!(result, "{}");
    }

    // FS-4: empty sequence emits `[]` — records sequence_to_parts short-circuit
    #[test]
    fn format_subtree_empty_sequence_emits_inline() {
        let node = parse_root("[]");
        let result = format_subtree(&node, "[]", Directives::NONE, &default_opts(), 0);
        assert_eq!(result, "[]");
    }

    // FS-5 through FS-7: block mapping with various base_indent values
    #[rstest]
    #[case::indent_zero(0, "a: 1", "b: 2")]
    #[case::indent_two(2, "a: 1", "  b: 2")]
    #[case::indent_eight(8, "a: 1", "        b: 2")]
    fn format_subtree_block_mapping_base_indent(
        #[case] base_indent: usize,
        #[case] expected_line0: &str,
        #[case] expected_line1: &str,
    ) {
        let node = parse_root("a: 1\nb: 2\n");
        let result = format_subtree(
            &node,
            "a: 1\nb: 2\n",
            Directives::NONE,
            &default_opts(),
            base_indent,
        );
        match result.lines().collect::<Vec<_>>().as_slice() {
            [line0, line1, ..] => {
                assert_eq!(*line0, expected_line0, "line 0 mismatch: {result:?}");
                assert_eq!(*line1, expected_line1, "line 1 mismatch: {result:?}");
            }
            other => panic!("expected at least 2 lines, got: {other:?}"),
        }
    }

    // FS-8: block sequence, base_indent 2
    #[test]
    fn format_subtree_block_sequence_continuation_indented() {
        let node = parse_root("- x\n- y\n");
        let result = format_subtree(&node, "- x\n- y\n", Directives::NONE, &default_opts(), 2);
        match result.lines().collect::<Vec<_>>().as_slice() {
            [line0, line1, ..] => {
                assert_eq!(*line0, "- x", "line 0 mismatch: {result:?}");
                assert_eq!(*line1, "  - y", "line 1 mismatch: {result:?}");
            }
            other => panic!("expected at least 2 lines, got: {other:?}"),
        }
    }

    // FS-9: nested mapping inside sequence, base_indent 2
    #[test]
    fn format_subtree_nested_mapping_in_sequence_base_indent() {
        let node = parse_root("- a: 1\n  b: 2\n- c: 3\n");
        let result = format_subtree(
            &node,
            "- a: 1\n  b: 2\n- c: 3\n",
            Directives::NONE,
            &default_opts(),
            2,
        );
        let lines: Vec<&str> = result.lines().collect();
        // First line has no leading spaces regardless of base_indent
        let first = lines.first().expect("output must have at least one line");
        assert!(
            first.starts_with("- a: 1"),
            "first line should start with `- a: 1`: {result:?}"
        );
        // The `- c: 3` item must have two leading spaces from base_indent
        let c_line = lines
            .iter()
            .find(|l| l.contains("c: 3"))
            .copied()
            .expect("output must contain `c: 3`");
        assert!(
            c_line.starts_with("  - c: 3"),
            "`- c: 3` line should have two leading spaces: {result:?}"
        );
    }

    // FS-10: enforce_block_style option converts flow mapping to block (tests the options-flag path)
    #[test]
    fn format_subtree_enforce_block_style_option_converts_flow_to_block() {
        let node = parse_root("{a: 1, b: 2}");
        let opts = YamlFormatOptions {
            format_enforce_block_style: true,
            ..YamlFormatOptions::default()
        };
        let result = format_subtree(&node, "{a: 1, b: 2}", Directives::NONE, &opts, 2);
        match result.lines().collect::<Vec<_>>().as_slice() {
            [line0, line1, ..] => {
                assert_eq!(*line0, "a: 1", "line 0 mismatch: {result:?}");
                assert_eq!(*line1, "  b: 2", "line 1 mismatch: {result:?}");
            }
            other => panic!("expected at least 2 lines, got: {other:?}"),
        }
    }

    // FS-11: flow mapping node → block via direct style mutation (Task 2 mechanism), base_indent 2
    #[test]
    fn format_subtree_flow_mapping_style_mutation_to_block() {
        let mut node = parse_root("{a: 1, b: 2}");
        if let Node::Mapping { style, .. } = &mut node {
            *style = CollectionStyle::Block;
        }
        let result = format_subtree(&node, "{a: 1, b: 2}", Directives::NONE, &default_opts(), 2);
        match result.lines().collect::<Vec<_>>().as_slice() {
            [line0, line1, ..] => {
                assert_eq!(*line0, "a: 1", "line 0 mismatch: {result:?}");
                assert_eq!(*line1, "  b: 2", "line 1 mismatch: {result:?}");
            }
            other => panic!("expected at least 2 lines, got: {other:?}"),
        }
    }

    // FS-12: flow sequence node → block via direct style mutation, base_indent 2
    #[test]
    fn format_subtree_flow_sequence_style_mutation_to_block() {
        let mut node = parse_root("[a, b, c]");
        if let Node::Sequence { style, .. } = &mut node {
            *style = CollectionStyle::Block;
        }
        let result = format_subtree(&node, "[a, b, c]", Directives::NONE, &default_opts(), 2);
        match result.lines().collect::<Vec<_>>().as_slice() {
            [line0, line1, line2, ..] => {
                assert_eq!(*line0, "- a", "line 0 mismatch: {result:?}");
                assert_eq!(*line1, "  - b", "line 1 mismatch: {result:?}");
                assert_eq!(*line2, "  - c", "line 2 mismatch: {result:?}");
            }
            other => panic!("expected at least 3 lines, got: {other:?}"),
        }
    }

    // FS-13: nested flow mappings inside a flow sequence, both flipped to block via style mutation
    #[test]
    fn format_subtree_nested_flow_in_flow_sequence_to_block() {
        let mut node = parse_root("[{a: 1}, {b: 2}]");
        // Flip outer sequence and each inner mapping to Block — mimics Task 2's approach
        if let Node::Sequence { style, items, .. } = &mut node {
            *style = CollectionStyle::Block;
            for item in items.iter_mut() {
                if let Node::Mapping { style: ms, .. } = item {
                    *ms = CollectionStyle::Block;
                }
            }
        }
        let result = format_subtree(
            &node,
            "[{a: 1}, {b: 2}]",
            Directives::NONE,
            &default_opts(),
            2,
        );
        // Each sequence item becomes a `- key: val` block entry
        assert!(result.contains("a: 1"), "a: 1 missing: {result:?}");
        assert!(result.contains("b: 2"), "b: 2 missing: {result:?}");
        // Continuation lines must have 2 leading spaces
        let second_item_line = result
            .lines()
            .find(|l| l.contains("b: 2"))
            .expect("line with b: 2 must exist");
        assert!(
            second_item_line.starts_with("  "),
            "second item line must be indented by 2: {result:?}"
        );
    }

    // FS-14: multi-line flow mapping input converted to block via style mutation
    #[test]
    fn format_subtree_multiline_flow_mapping_to_block() {
        let mut node = parse_root("{\n  a: 1,\n  b: 2,\n}");
        if let Node::Mapping { style, .. } = &mut node {
            *style = CollectionStyle::Block;
        }
        let result = format_subtree(
            &node,
            "{\n  a: 1,\n  b: 2,\n}",
            Directives::NONE,
            &default_opts(),
            2,
        );
        match result.lines().collect::<Vec<_>>().as_slice() {
            [line0, line1, ..] => {
                assert_eq!(*line0, "a: 1", "line 0 mismatch: {result:?}");
                assert_eq!(*line1, "  b: 2", "line 1 mismatch: {result:?}");
            }
            other => panic!("expected at least 2 lines, got: {other:?}"),
        }
    }

    // ---- line_ending and insert_final_newline fields ------------------------

    // F1: LineEnding::Crlf replaces all LF with CRLF.
    #[test]
    fn line_ending_crlf_replaces_all_newlines() {
        let opts = YamlFormatOptions {
            line_ending: LineEnding::Crlf,
            ..default_opts()
        };
        let output = format_yaml("a: 1\nb: 2\n", &opts);
        assert!(output.contains("\r\n"), "output should contain CRLF");
        for (i, ch) in output.char_indices() {
            if ch == '\n' {
                assert!(
                    i > 0 && output.as_bytes()[i - 1] == b'\r',
                    "bare LF at byte {i}"
                );
            }
        }
    }

    // F2: LineEnding::Cr replaces all LF with CR.
    #[test]
    fn line_ending_cr_replaces_all_newlines() {
        let opts = YamlFormatOptions {
            line_ending: LineEnding::Cr,
            ..default_opts()
        };
        let output = format_yaml("a: 1\nb: 2\n", &opts);
        assert!(!output.contains('\n'), "output should have no LF");
        assert!(output.contains('\r'), "output should have at least one CR");
        assert!(!output.contains("\r\n"), "output should have no CRLF");
    }

    // F3: LineEnding::Lf leaves output unchanged (LF in, LF out).
    #[test]
    fn line_ending_lf_leaves_output_unchanged() {
        let opts = YamlFormatOptions {
            line_ending: LineEnding::Lf,
            ..default_opts()
        };
        let output = format_yaml("a: 1\nb: 2\n", &opts);
        assert!(!output.contains('\r'), "LF mode should produce no CR");
        assert!(output.ends_with('\n'), "LF mode should end with LF");
    }

    // F4: insert_final_newline = false strips the trailing LF.
    #[test]
    fn insert_final_newline_false_strips_trailing_newline() {
        let opts = YamlFormatOptions {
            insert_final_newline: false,
            ..default_opts()
        };
        let output = format_yaml("key: value\n", &opts);
        assert_eq!(
            output, "key: value",
            "trailing newline should be stripped; got: {output:?}"
        );
    }

    // F5: insert_final_newline = true leaves the trailing LF in place.
    #[test]
    fn insert_final_newline_true_leaves_trailing_newline() {
        let opts = YamlFormatOptions {
            insert_final_newline: true,
            ..default_opts()
        };
        let output = format_yaml("key: value\n", &opts);
        assert!(
            output.ends_with('\n'),
            "trailing newline should be preserved; got: {output:?}"
        );
    }

    // F6: insert_final_newline = false with Crlf strips the trailing CRLF.
    #[test]
    fn insert_final_newline_false_with_crlf_strips_crlf_terminator() {
        let opts = YamlFormatOptions {
            line_ending: LineEnding::Crlf,
            insert_final_newline: false,
            ..default_opts()
        };
        let output = format_yaml("key: value\n", &opts);
        assert!(
            !output.ends_with("\r\n") && !output.ends_with('\n') && !output.ends_with('\r'),
            "trailing CRLF terminator should be stripped; got: {output:?}"
        );
        assert!(
            output.ends_with("value"),
            "content should be intact; got: {output:?}"
        );
    }

    // F7: Default options still end with newline (regression guard).
    #[test]
    fn format_yaml_default_options_still_ends_with_newline() {
        let output = format_yaml("key: value\n", &default_opts());
        assert!(
            output.ends_with('\n'),
            "default options should preserve trailing newline; got: {output:?}"
        );
    }

    // ---- Group: comments at every node position ----

    /// The text of every comment of `yaml`, in source order.
    fn comment_texts(yaml: &str) -> Vec<String> {
        rlsp_yaml_parser::parse_events(yaml)
            .filter_map(|event| match event {
                Ok((Event::Comment { text }, _)) => Some(format!("#{text}")),
                _ => None,
            })
            .collect()
    }

    /// Where every comment of `yaml` is attached: the comments of each document,
    /// and for each node, named by its path, its leading comments and its
    /// trailing comment.
    fn comment_attachment(yaml: &str, max_nesting_depth: usize) -> String {
        fn walk(node: &Node<Span>, path: &mut String, out: &mut String) {
            if !node.leading_comments().is_empty() || node.trailing_comment().is_some() {
                let _ = writeln!(
                    out,
                    "{path} above {:?} line end {:?}",
                    node.leading_comments(),
                    node.trailing_comment()
                );
            }
            let len = path.len();
            match node {
                Node::Mapping { entries, .. } => {
                    for (index, (key, value)) in entries.iter().enumerate() {
                        let _ = write!(path, "/{index}k");
                        walk(key, path, out);
                        path.truncate(len);
                        let _ = write!(path, "/{index}v");
                        walk(value, path, out);
                        path.truncate(len);
                    }
                }
                Node::Sequence { items, .. } => {
                    for (index, item) in items.iter().enumerate() {
                        let _ = write!(path, "/{index}");
                        walk(item, path, out);
                        path.truncate(len);
                    }
                }
                Node::Scalar { .. } | Node::Alias { .. } => {}
            }
        }
        let mut out = String::new();
        let loader = LoaderBuilder::new()
            .max_nesting_depth(max_nesting_depth)
            .build();
        for doc in loader.load(yaml).expect("test input must parse") {
            let _ = writeln!(
                out,
                "document {:?} {:?} {:?} {:?}",
                doc.prefix_comments, doc.comments, doc.end_comments, doc.after_end_comments
            );
            walk(&doc.root, &mut String::new(), &mut out);
        }
        out
    }

    /// Formatting `yaml` keeps the comments (see `assert_comments_kept`), each at
    /// the node and in the slot that carried it.
    fn assert_comments_stay_at_their_elements(yaml: &str, opts: &YamlFormatOptions, label: &str) {
        assert_comments_kept(yaml, opts, label);
        let output = format_yaml(yaml, opts);
        let limit = opts.max_nesting_depth;
        assert_eq!(
            comment_attachment(&output, limit),
            comment_attachment(yaml, limit),
            "{label}: a comment changed its element: input {yaml:?}, output {output:?}"
        );
    }

    /// Formatting `input` gives output that loads to the same data, holds the
    /// same comments in the same order, and does not change when formatted again.
    fn assert_comments_kept(yaml: &str, opts: &YamlFormatOptions, label: &str) {
        let output = format_yaml(yaml, opts);
        let context = format!("{label}: input {yaml:?}, output {output:?}");
        let limit = opts.max_nesting_depth;
        assert!(
            opts.loader().load(&output).is_ok(),
            "output does not load: {context}"
        );
        assert_eq!(
            data_signature_within(&output, limit),
            data_signature_within(yaml, limit),
            "data differs: {context}"
        );
        let (before, after) = (comment_texts(yaml), comment_texts(&output));
        assert_eq!(
            after,
            before,
            "comments differ ({} in, {} out): {context}",
            before.len(),
            after.len()
        );
        assert_eq!(
            format_yaml(&output, opts),
            output,
            "output is not stable: {context}"
        );
    }

    /// Every position a comment can take at a node, for `assert_comments_kept`.
    const COMMENT_POSITIONS: &[&str] = &[
        // After a value, on the value's line.
        "a: v # c\n",
        "a: \"q\" # c\nb: 1\n",
        "a: 'q' # c\n",
        "x: &x 1\na: *x # c\n",
        "a: ~ # c\n",
        "a: {} # c\n",
        "a: [] # c\n",
        "a: [1, 2] # c\n",
        "a: {x: 1} # c\n",
        "- v # c\n",
        "- \"q\" # c\n",
        "- [1] # c\n",
        "a: v\t# c\n",
        // On a key's line.
        "k: # c\nb: 1\n",
        "k: # c\n",
        "k: # c\n  sub: 1\n",
        "k: # c\n  - 1\n",
        "k: # c\n- 1\n",
        "k: &x # c\n  - 1\n",
        "k: !t # c\n  a: 1\n",
        "k: &x # c\n  v\n",
        "k: # c\n  \"q\"\n",
        "k: # c\n  [1, 2]\n",
        "k: !!str # c\n",
        "k: &x # c\n",
        "*a : # c\n",
        "<<: # c\n  a: 1\n",
        "a: # c\n  b: # d\n    c: 1\n",
        // On a key's line and on its value's line.
        "k: # c\n  v # d\n",
        "k: # c\n  \"q\" # d\n",
        "k: # c\n  [1] # d\n",
        "k: &x # c\n  v # d\n",
        "# lead\nk: # c\n  v # d\n",
        "x:\n  # lead\n  k: # c\n    v # d\n",
        "a: 1\nb: # c\n  v # d\nc: 2\n",
        // In a sequence.
        "- # c\n  a: 1\n",
        "- # c\n  v\n",
        "- # c\n",
        "- # c\n- x\n",
        "- &x # c\n  a: 1\n",
        "- !t # c\n  a: 1\n",
        "- # c\n  - 1\n",
        "- - # c\n    a: 1\n",
        "- k: # c\n    v # d\n",
        "- k: # c\n    v\n",
        "- k: # c\n    sub: 1\n",
        "- a: 1\n  k: # c\n    v # d\n",
        "- - k: # c\n      v # d\n",
        "a:\n  - k: # c\n      v # d\n",
        "# lead\n- k: # c\n    v # d\n",
        "- - # c\n    x\n",
        // The dash line of a later item, and the `?` of a later key.
        "- a: 1\n- # d\n  b: 2\n",
        "- # c\n  a: 1\n- # d\n  b: 2\n",
        "- # c\n  k: # e\n    v # f\n- # g\n  l: 1\n",
        "a:\n  - b: 1\n  - # d\n    c: 2\nd: 3\n",
        "- - a: 1\n  - # d\n    b: 1\n",
        "a:\n  y: 1\n? # d\n  z\n: 1\n",
        "- # c\n- # d\n",
        "- !!str # c\n- # d\n- x\n",
        "- &x # c\n- # d\n",
        "- !!str\n# d\n- x\n",
        "a: &x\n# d\nb: 1\n",
        "a:\n- # c\n- # d\n",
        // A multi-line quoted scalar followed by a comment.
        "a: \"x\n  y\" # c\nb: 1\n",
        "- 'x\n  y' # c\n- b\n",
        // Explicit keys.
        "? k # c\n: v\n",
        "? k # c\n: v # d\n",
        "? k\n: v # c\n",
        "? # c\n  k\n: v\n",
        "? # c\n: v\n",
        "? k # c\n:\n",
        "? k\n: # c\n",
        "? k\n: # c\n  v\n",
        "? k\n# c\n: v\n",
        "? [a, b] # c\n: v # d\n",
        "? - a # c\n  - b\n: v\n",
        "? a: 1 # c\n  b: 2\n: v\n",
        "? a: # c\n    v # d\n  b: 1\n: x\n",
        "? | # c\n  k\n: | # d\n  v\n",
        "? > # c\n  k\n: v # d\n",
        "? k\n: # c\n  - 1\n",
        "? k\n: # c\n  a: 1\n",
        "- ? k # c\n  : v\n",
        // The empty key.
        ": v # c\n",
        ": # c\n  v\n",
        ": | # c\n  t\n",
        ": # c\n  a: 1\n",
        ": # c\n  - 1\n",
        "? # c\n: # d\n  a: 1\n",
        ": &x # c\n  a: 1\n",
        // Block scalar headers.
        "a: | # c\n  t\n",
        "a: |- # c\n  t\n",
        "a: |+ # c\n  t\n\nb: 1\n",
        "a: > # c\n  t\n",
        "a: >- # c\n  t\n",
        "a: |2 # c\n   t\n",
        "a: | # c\n  # d\n  t\n",
        "a: | # |- x: y\n  t\n",
        "a: | # c\nb: 1\n",
        "a: &x | # c\n  t\n",
        "a: !!str | # c\n  t\n",
        "a: |+ # c\n  x\n   \nb: 1\n",
        "- | # c\n  t\n- x\n",
        "- |+ # c\n  x\n   \n",
        "- k: | # c\n    t\n",
        "k: # c\n  | # d\n  t\n",
        "k: # c\n  |\n  t\n",
        "a: | # c\n  t\n---\nb: | # d\n  u\n",
        "--- | # c\n  x\n",
        "--- >- # c\n  x\n",
        "| # c\n  x\n",
        // The root and several documents.
        "--- \"q\" # c\n",
        "--- &x # c\na: 1\n",
        "--- !t # c\na: 1\n",
        "--- &x # c\n- 1\n",
        "--- v # c\n--- w # d\n",
        // Comments between entries and around block scalars.
        "a: |+ # c\n  x\n# d\nb: 1\n",
        "a:\n  b: |\n    x\n  # d\nz: 1\n",
        // Several lines of a plain or quoted scalar.
        "a:\n  v\n  w # c\n",
        "a: v\n\n  w # c\n",
        // Comments inside flow collections.
        "a: [\n  # c\n  1\n  ]\n",
        "a: {\n  # c\n  b: 1\n  }\n",
        "[ # c\n 1]\n",
        "[1,\n # c\n 2]\n",
        "a: [1, # c\n 2]\n",
        "a: [1 # c\n , 2]\n",
        "a: {b: # c\n 1}\n",
        "{ # c\n b: 1}\n",
        "{b: 1, # c\n d: 2}\n",
        "[\n # a\n # b\n 1, # c\n 2 # d\n]\n",
        "- [ # c\n  1]\n- x\n",
        "- k: [ # c\n    1]\n",
        "- { # c\n  k: 1}\n- x\n",
        "{a: [ # c\n 1]}\n",
        "? [ # c\n  a, b]\n: v\n",
        "? { # c\n  a: 1}\n: v\n",
        // A comment on a flow collection itself, or around it, keeps it flow.
        "# c\na: [1]\n",
        "# c\n[1, 2]\n",
        "[1, 2] # c\n",
        "- [1] # c\n- [2]\n",
        "x: 1 # c\ny: [1, 2]\n",
        // A comment before the closing bracket is not a comment of an item.
        "a: [1,\n # c\n ]\nb: 2\n",
        "a: {b\n # c\n : 1}\n",
        // Nested flow collections.
        "a: [x, [ # c\n y], z]\n",
        "[ # c\n [1, 2], {a: 1}]\n",
        "[[ # c\n 1], [2]]\n",
        "[[1] # c\n, 2]\n",
        "{a: [1] # c\n, b: 2}\n",
        "[[[ # c\n 1]]]\n",
        "{a: [ {b: 1, # c\n d: 2} ], e: 3}\n",
        // Properties, aliases, and flow-only syntax.
        "a: &x [ # c\n 1]\n",
        "a: !t [ # c\n 1]\n",
        "a: &x !t { # c\n b: 1}\n",
        "x: &y 1\na: [ # c\n *y, &z 2, *z]\n",
        "{ # c\n a, b: , c: 1}\n",
        "[ # c\n a: 1, b]\n",
        "x: &a k\ny: { # c\n *a : 1}\n",
        // Scalars that are quoted or plain for the flow context.
        "[ # c\n \"a,b\", \"[x]\", \"{y}\", \"a: b\", \"- z\", \"#x\"]\n",
        "[ # c\n a:b, ?x, -y, \":\", \"\", \"null\", \"123\"]\n",
        "[ # c\n \"x\n  y\", a\n b]\n",
        "[ # c\n [aaaa, bbbb, cccc, dddd], 1]\n",
        "a: [1, 2]\nb: [ # c\n 3]\n",
    ];

    /// The option sets a comment must survive.  Each is applied to the input as
    /// written, except the line-ending set, whose input uses CRLF.
    fn option_sets() -> Vec<(&'static str, YamlFormatOptions)> {
        let base = default_opts;
        vec![
            ("default", base()),
            (
                "enforce block style",
                YamlFormatOptions {
                    format_enforce_block_style: true,
                    ..base()
                },
            ),
            (
                "narrow",
                YamlFormatOptions {
                    print_width: 20,
                    ..base()
                },
            ),
            (
                "indentless sequences",
                YamlFormatOptions {
                    format_indent_sequences: false,
                    ..base()
                },
            ),
            (
                "preserve quotes",
                YamlFormatOptions {
                    preserve_quotes: true,
                    ..base()
                },
            ),
            (
                "single quote",
                YamlFormatOptions {
                    single_quote: true,
                    ..base()
                },
            ),
            (
                "yaml 1.1",
                YamlFormatOptions {
                    yaml_version: YamlVersion::V1_1,
                    ..base()
                },
            ),
            (
                "no final newline",
                YamlFormatOptions {
                    insert_final_newline: false,
                    ..base()
                },
            ),
            (
                "remove duplicate keys",
                YamlFormatOptions {
                    format_remove_duplicate_keys: true,
                    ..base()
                },
            ),
            (
                "crlf",
                YamlFormatOptions {
                    line_ending: LineEnding::Crlf,
                    ..base()
                },
            ),
        ]
    }

    // Scalars whose quoting differs between the flow and the block context, in a
    // flow collection that holds a comment.  Each option set runs twice: as it
    // is, where the collection stays flow, and with the enforce-block-style
    // option, where it prints in block style.
    #[rstest]
    #[case::double_quoted_with_indicators(
        "[ # c\n \"&x\", \"*x\", \"!t\", \"@x\", \"`x\", \"%x\", \"|\", \">\", \"'\", \"? x\", \": x\", \"x #y\", \"x: y\", \"- x\", \" lead\", \"trail \"]\n"
    )]
    #[case::single_quoted_with_indicators(
        "[ # c\n '&x', '*x', '!t', '@x', '%x', '|', '>', '\"', '? x', ': x', 'x #y', 'x: y', '- x', ' lead', 'trail ', 'a,b', '[x]', '{y}']\n"
    )]
    #[case::words_the_core_schema_reads_as_other_types(
        "[ # c\n \"null\", \"true\", \"1e3\", \"~\", \"\", null, true, 1e3, ~, .inf]\n"
    )]
    #[case::plain_scalars_with_flow_safe_indicators("[ # c\n a:b, ?x, -y, a#b, x-y, :x]\n")]
    #[case::scalars_that_fold_over_lines("[ # c\n \"x\n  y\", 'p\n  q', a\n b]\n")]
    #[case::scalars_in_a_flow_mapping(
        "{ # c\n \"a,b\": \"[x]\", 'k: l': '{y}', \"#k\": \"v #w\", plain: text}\n"
    )]
    #[case::null_and_empty_entries("{ # c\n a, b: , c: 1}\n")]
    #[case::empty_key("{ # c\n : x, y: 1}\n")]
    #[case::single_pair_mapping_in_a_sequence("[ # c\n a: 1, b, : d, [e]: f]\n")]
    #[case::tagged_and_anchored_items("[ # c\n !!null \"\", !t x, &a !t y, &b z, *b]\n")]
    #[case::tagged_and_anchored_keys_and_values(
        "{ # c\n !!null : v, &a k: &b v, !t x: w, ? !!str z: x, *a : *b}\n"
    )]
    #[case::alias_keys_and_values("x: &a k\ny: &b v\nz: { # c\n *a : *b, k: *b}\n")]
    #[case::flow_collections_as_keys("{ # c\n [a, b]: 1, [ # d\n e]: 3}\n")]
    #[case::empty_double_quoted_key("{ # c\n \"\": 1}\n")]
    #[case::empty_single_quoted_key("{ # c\n '': 1}\n")]
    #[case::anchored_empty_string_key("{ # c\n &a \"\": x, y: *a}\n")]
    #[case::anchored_empty_plain_key("{ # c\n &a : x, y: *a}\n")]
    #[case::anchored_flow_mapping_with_an_empty_collection_as_first_key(
        "&z { # c\n {}: 1, [] : 2}\n"
    )]
    #[case::anchored_flow_mapping_with_an_empty_sequence_as_first_key("&z { # c\n []: 1}\n")]
    #[case::tagged_flow_mapping_with_a_tagged_empty_collection_as_first_key(
        "!u { # c\n !u [] : 1}\n"
    )]
    #[case::anchored_flow_mapping_value_with_an_empty_collection_as_first_key(
        "k: &z { # c\n {}: 1}\n"
    )]
    #[case::anchored_flow_mapping_item_with_an_empty_collection_as_first_key(
        "- &z { # c\n {}: 1}\n"
    )]
    #[case::anchored_flow_sequence_at_the_root("&z [ # c\n a]\n")]
    #[case::tagged_flow_mapping_at_the_root("!t { # c\n a: 1}\n")]
    #[case::anchored_and_tagged_flow_sequence_at_the_root("&z !t [ # c\n a]\n")]
    #[case::anchored_flow_sequence_as_item("- &z [ # c\n a]\n")]
    #[case::tagged_empty_key_after_an_empty_value("{ a, !t : 1, # c\n}\n")]
    #[case::tagged_empty_core_key_after_an_empty_value("{ # c\n a: , !!null : 1}\n")]
    #[case::empty_key_after_an_empty_value("{ # c\n a, : x, c: 1}\n")]
    #[case::anchored_empty_key_after_an_empty_value("{ # c\n a, &k : 1, c: *k}\n")]
    #[case::empty_key_with_an_empty_value_after_an_empty_value("{ # c\n a, : , b: 1}\n")]
    #[case::alias_key_after_an_empty_value("x: &p k\ny: { # c\n a, *p : 1, b}\n")]
    #[case::alias_key_with_an_anchored_block_value("x: &a k\ny: { # c\n *a : &y [ 1 ]}\n")]
    #[case::tagged_empty_key_with_an_anchored_block_value("{ # c\n !t : &y [ 1 ]}\n")]
    #[case::tagged_empty_key_with_an_anchored_and_tagged_mapping_value(
        "{ # c\n !t : &y !u { b: 1 }}\n"
    )]
    #[case::empty_collections_beside_the_comment("[ # c\n [], {}, [[]], {a: []}]\n")]
    fn flow_collection_with_comment_keeps_its_data(#[case] input: &str) {
        for (name, opts) in option_sets() {
            let input = if opts.line_ending == LineEnding::Crlf {
                input.replace('\n', "\r\n")
            } else {
                input.to_string()
            };
            assert_comments_kept(&input, &opts, name);
            let block = YamlFormatOptions {
                format_enforce_block_style: true,
                ..opts
            };
            assert_comments_kept(&input, &block, &format!("{name}, enforce block style"));
        }
    }

    // An implicit key of the longest length the parser accepts stays one, in the
    // flow mapping and in the block mapping the enforce-block-style option
    // prints.
    #[rstest]
    #[case::flow(false)]
    #[case::enforce_block_style(true)]
    fn flow_mapping_with_comment_keeps_a_key_of_the_longest_accepted_length(
        #[case] format_enforce_block_style: bool,
    ) {
        let key = "k".repeat(1024);
        let opts = YamlFormatOptions {
            format_enforce_block_style,
            ..default_opts()
        };
        let input = format!("{{ # c\n {key}: 1}}\n");
        assert!(!format_yaml(&input, &opts).contains("? "));
        assert_comments_kept(&input, &opts, "longest key");
    }

    // A key written in flow style stays flow, whatever collections surround it
    // and whatever the enforce-block-style option says, and the comments inside
    // it stay inside it.
    #[rstest]
    #[case::mapping_key_after_the_first_entry("{ x: 1, { # c\n a: 1}: v }\n")]
    #[case::mapping_key_with_nested_comments("{ x: 1, { # c\n a: 1, b: [ # d\n 2]}: v, y: 2 }\n")]
    #[case::mapping_key_in_a_sequence_item("- { x: 1, { # c\n a: 1}: v }\n- { y: 2 }\n")]
    #[case::mapping_key_in_a_mapping_value("k: { x: 1, { # c\n a: 1}: v }\n")]
    #[case::mapping_key_with_a_comment_after_the_bracket("{ x: 1, { # c\n a: 1} # d\n : v }\n")]
    #[case::mapping_key_as_the_first_entry("{ { # c\n a: 1}: v, x: 1 }\n")]
    #[case::mapping_key_with_properties_and_an_empty_collection_as_first_key(
        "? &z { # c\n {}: 1}\n: v\n"
    )]
    #[case::mapping_key_whose_first_key_is_a_collection("{ { # c\n [a]: 1}: v, x: 1 }\n")]
    #[case::sequence_key_after_the_first_entry("{ x: 1, [ # c\n a]: v }\n")]
    #[case::sequence_key_holding_a_mapping_with_a_collection_key("{ [ { [ a ]: #c\n b } ]: v }\n")]
    #[case::flow_source_sequence_key_holding_a_mapping_with_a_collection_key(
        "? [ { [ a ]: #c\n b } ]\n: v\n"
    )]
    #[case::sequence_key_with_properties_holding_collection_keys(
        "&z { # c\n &k [ {}, { {a: 1}: !u 2 } ]: v }\n"
    )]
    #[case::sequence_key_in_a_mapping_value("k: { [ { [ a ]: #c\n b } ]: v }\n")]
    #[case::sequence_key_in_a_sequence_item("- { [ { [ a ]: #c\n b } ]: v }\n")]
    #[case::mapping_key_in_a_sequence_key("{ x: 1, [ { # c\n a: 1} ]: v }\n")]
    fn flow_collection_key_keeps_its_comments(#[case] input: &str) {
        for (name, opts) in option_sets() {
            let input = if opts.line_ending == LineEnding::Crlf {
                input.replace('\n', "\r\n")
            } else {
                input.to_string()
            };
            assert_comments_kept(&input, &opts, name);
        }
    }

    // A flow-collection key below a blank line or a comment line prints without
    // `?`: the output is valid YAML with the same data, also where Prettier
    // could not read it back.  Each comment stays at its node, and a second
    // format changes nothing.
    #[rstest]
    #[case::below_a_blank_line("x: 1\n\n? [a]\n: v\n", "x: 1\n\n[a]: v\n")]
    #[case::below_a_comment_line("x: 1\n# c\n? [a]\n: v\n", "x: 1\n# c\n[a]: v\n")]
    #[case::in_a_nested_mapping(
        "x:\n  y: 1\n\n  # c\n  ? [a]\n  : v\n",
        "x:\n  y: 1\n\n  # c\n  [a]: v\n"
    )]
    #[case::in_a_sequence_item("- x: 1\n\n  ? [a]\n  : v\n", "- x: 1\n\n  [a]: v\n")]
    #[case::anchor_on_the_key("x: 1\n\n? &k [a]\n: v\n", "x: 1\n\n&k [a]: v\n")]
    #[case::tag_on_a_flow_mapping_key("x: 1\n\n? !t {a: b}\n: v\n", "x: 1\n\n!t { a: b }: v\n")]
    #[case::after_a_block_scalar("x: |\n  t\n\n? [a]\n: v\n", "x: |\n  t\n\n[a]: v\n")]
    #[case::after_a_keep_block_scalar("x: |+\n  t\n\n? [a]\n: v\n", "x: |+\n  t\n\n[a]: v\n")]
    #[case::after_an_empty_value("x:\n\n? [a]\n: v\n", "x:\n\n[a]: v\n")]
    #[case::flow_mapping_key("x: 1\n\n? { a: 1 }\n: v\n", "x: 1\n\n{ a: 1 }: v\n")]
    #[case::key_with_a_comment_of_its_own("x: 1\n# c\n? [a]\n: v # d\n", "x: 1\n# c\n[a]: v # d\n")]
    fn flow_collection_key_below_a_blank_or_comment_line_prints_without_a_question_mark(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        for (name, opts) in option_sets() {
            let input = if opts.line_ending == LineEnding::Crlf {
                input.replace('\n', "\r\n")
            } else {
                input.to_string()
            };
            assert_comments_stay_at_their_elements(&input, &opts, name);
        }
    }

    // Below a blank or comment line, a flow-collection key that cannot be an
    // implicit key still prints with `?`: one wider than the line breaks over
    // several lines, and one past 1024 characters is too long.
    #[rstest]
    #[case::below_a_blank_line("x: 1\n\n")]
    #[case::below_a_comment_line("x: 1\n# c\n")]
    fn flow_collection_key_that_cannot_be_implicit_keeps_its_question_mark_below_a_blank_or_comment_line(
        #[case] above: &str,
    ) {
        let wide = format!(
            "{above}[aaaaaaaaaaaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbbbbbbbbbbbbb, cccccccccccccccccccccccc, ddddd]: v\n"
        );
        assert_eq!(
            format_yaml(&wide, &default_opts()),
            format!(
                "{above}? [\n    aaaaaaaaaaaaaaaaaaaaaaaaa,\n    bbbbbbbbbbbbbbbbbbbbbbbbbbbbb,\n    cccccccccccccccccccccccc,\n    ddddd,\n  ]\n: v\n"
            )
        );
        assert_comments_stay_at_their_elements(&wide, &default_opts(), "wide");
        let long_key = format!("[{}]", "x".repeat(1023));
        let long = format!("{above}? {long_key}\n: v\n");
        let opts = YamlFormatOptions {
            print_width: usize::MAX,
            ..default_opts()
        };
        assert_eq!(format_yaml(&long, &opts), long);
        assert_comments_stay_at_their_elements(&long, &opts, "past 1024 characters");
    }

    // The comment after the closing bracket of a flow collection that holds
    // another comment stays after the bracket.
    #[rstest]
    #[case::sequence_value_of_a_flow_key(
        "{ [ a ]: [ x #c\n ] #d\n }\n",
        "{\n  [a]: [\n      x, #c\n    ], #d\n}\n"
    )]
    #[case::mapping_value_of_a_flow_key(
        "{ [ a ]: { # c\n b: 1 } #d\n }\n",
        "{\n  [a]: {\n      # c\n      b: 1,\n    }, #d\n}\n"
    )]
    #[case::sequence_value_of_an_implicit_key("k: [ x #c\n ] #d\n", "k: [\n    x, #c\n  ] #d\n")]
    fn comment_after_the_bracket_of_a_flow_collection_with_a_comment_stays_there(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_comments_stay_at_their_elements(input, &default_opts(), "default");
    }

    // With the enforce-block-style option, the comment after the closing bracket
    // has no line of its own: it moves to the line of the key, also of a key in
    // brackets, which prints without `? ` here.  It comes before the comments
    // inside the collection, which differs from the order of the input, so only
    // the comments, the data and the stability of the output are compared.
    #[rstest]
    #[case::sequence_value_of_a_flow_sequence_key(
        "{ [ a ]: [ x #c\n ] #d\n }\n",
        "[a]: #d\n  - x #c\n"
    )]
    #[case::mapping_value_of_a_flow_sequence_key(
        "{ [ a ]: { # c\n b: 1 } #d\n }\n",
        "[a]: #d\n  # c\n  b: 1\n"
    )]
    #[case::sequence_value_of_an_implicit_key("k: [ x #c\n ] #d\n", "k: #d\n  - x #c\n")]
    fn comment_after_the_bracket_moves_before_the_comments_inside_in_enforced_block_style(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let opts = YamlFormatOptions {
            format_enforce_block_style: true,
            ..default_opts()
        };
        let output = format_yaml(input, &opts);
        assert_eq!(output, expected);
        assert_eq!(data_signature(&output), data_signature(input));
        assert_eq!(format_yaml(&output, &opts), output);
        let sorted = |yaml: &str| {
            let mut comments = comment_texts(yaml);
            comments.sort();
            comments
        };
        assert_eq!(sorted(&output), sorted(input));
    }

    // ---- Group: comments stay at their elements in a flow collection ----

    // Each position a comment can have inside a flow collection.  The comment
    // stays at its element, the data is the same, and the output is stable.
    #[rstest]
    #[case::sequence_own_line_before_the_first_element("k: [\n  # c\n  a, b]\n")]
    #[case::sequence_own_line_between_elements("k: [a,\n  # c\n  b]\n")]
    #[case::sequence_after_a_comma("k: [a, # c\n  b]\n")]
    #[case::sequence_before_a_comma("k: [a # c\n  , b]\n")]
    #[case::sequence_after_the_last_element("k: [a, b # c\n  ]\n")]
    #[case::mapping_own_line_before_the_first_element("k: {\n  # c\n  a: 1, b: 2}\n")]
    #[case::mapping_own_line_between_elements("k: {a: 1,\n  # c\n  b: 2}\n")]
    #[case::mapping_after_a_comma("k: {a: 1, # c\n  b: 2}\n")]
    #[case::mapping_before_a_comma("k: {a: 1 # c\n  , b: 2}\n")]
    #[case::mapping_after_the_last_element("k: {a: 1 # c\n  }\n")]
    #[case::mapping_on_the_line_of_a_key_before_its_value("k: {a: # c\n    1, b: 2}\n")]
    #[case::mapping_on_the_line_of_a_key_without_a_value("k: {a: # c\n  , b: 1}\n")]
    #[case::mapping_on_the_line_of_the_last_key_without_a_value("{a: # c\n}\n")]
    #[case::single_pair_of_a_sequence_after_its_value("k: [a: 1 # c\n  , b]\n")]
    #[case::single_pair_of_a_sequence_on_the_line_of_its_key("k: [a: # c\n    1, b]\n")]
    #[case::single_pair_of_a_sequence_with_a_flow_key("[[a, # c\n  b]: 1]\n")]
    #[case::flow_key_of_a_block_mapping("? [a, # c\n  b]\n: 1\n")]
    #[case::flow_key_of_a_flow_mapping("k: {[a, # c\n  b]: 1}\n")]
    #[case::after_the_closing_bracket_of_a_nested_sequence("k: [[a, b] # c\n  , d]\n")]
    #[case::after_the_closing_bracket_of_a_nested_mapping("k: {a: {b: 1} # c\n  , d: 2}\n")]
    #[case::after_the_closing_bracket_of_the_collection("k: [a, # c\n  b] # d\n")]
    #[case::after_the_closing_bracket_of_a_sequence_item("- [a, # c\n  b] # d\n")]
    #[case::block_mapping_key_whose_value_holds_a_comment("k: # d\n  [a, # c\n  b]\n")]
    #[case::block_mapping_key_and_bracket_of_a_value_that_holds_a_comment(
        "k: # d\n  {a: 1, # c\n  b: 2} # e\n"
    )]
    #[case::nested_on_every_level("k: {a: [1, # c\n  2], b: {c: 3 # d\n  }}\n")]
    #[case::nested_sequence_beside_a_sequence_without_comment("k: [[a, # c\n  b], [x, y]]\n")]
    #[case::anchor_and_tag_on_the_collection("k: &a !t [x, # c\n  y]\n")]
    #[case::alias_element("- &a 1\n- [*a, # c\n  b]\n")]
    #[case::quoted_scalars_with_indicators("[\"a # b\", # c\n  'x]', {\"k,\": 1}]\n")]
    #[case::empty_value_before_a_comma("{a: , # c\n  b: 1}\n")]
    fn comment_in_a_flow_collection_stays_at_its_element(#[case] input: &str) {
        let base = default_opts;
        let option_sets = [
            ("default", base()),
            (
                "narrow",
                YamlFormatOptions {
                    print_width: 20,
                    ..base()
                },
            ),
            (
                "no bracket spacing",
                YamlFormatOptions {
                    bracket_spacing: false,
                    ..base()
                },
            ),
            (
                "indentless sequences",
                YamlFormatOptions {
                    format_indent_sequences: false,
                    ..base()
                },
            ),
            (
                "no final newline",
                YamlFormatOptions {
                    insert_final_newline: false,
                    ..base()
                },
            ),
            (
                "crlf",
                YamlFormatOptions {
                    line_ending: LineEnding::Crlf,
                    ..base()
                },
            ),
            (
                "cr",
                YamlFormatOptions {
                    line_ending: LineEnding::Cr,
                    ..base()
                },
            ),
        ];
        for (name, opts) in option_sets {
            let input = match opts.line_ending {
                LineEnding::Crlf => input.replace('\n', "\r\n"),
                LineEnding::Cr => input.replace('\n', "\r"),
                LineEnding::Lf => input.to_string(),
            };
            assert_comments_stay_at_their_elements(&input, &opts, name);
        }
    }

    // With the enforce-block-style option, a flow collection used as a key
    // stays flow and keeps the comments inside it at their elements; the block
    // collections around it place their comments as the block renderers do.
    #[rstest]
    #[case::flow_key_of_a_block_mapping("? [a, # c\n  b]\n: 1\n")]
    #[case::flow_key_of_a_flow_mapping("k: {[a, # c\n  b]: 1}\n")]
    #[case::flow_key_of_a_single_pair("[[a, # c\n  b]: 1]\n")]
    #[case::flow_mapping_key_with_nested_comments("{ x: 1, { # c\n a: 1, b: [ # d\n 2]}: v }\n")]
    fn comment_in_a_flow_key_stays_at_its_element_in_enforced_block_style(#[case] input: &str) {
        let opts = YamlFormatOptions {
            format_enforce_block_style: true,
            ..default_opts()
        };
        assert_comments_stay_at_their_elements(input, &opts, "enforce block style");
    }

    // A flow collection that holds a comment prints one element per line, each
    // comment at its element, and a nested flow collection without a comment
    // stays on one line.
    #[rstest]
    #[case::nested_sequence_beside_a_sequence_without_comment(
        "k: [[a, # c\n  b], [x, y]]\n",
        "k: [\n    [\n      a, # c\n      b,\n    ],\n    [x, y],\n  ]\n"
    )]
    #[case::last_key_without_a_value_has_no_empty_line_before_the_bracket(
        "{a: # c\n}\n",
        "{\n  a: # c\n}\n"
    )]
    #[case::key_without_a_value_has_its_comma_on_the_next_line(
        "k: {a: # c\n  , b: 1}\n",
        "k: {\n    a: # c\n    ,\n    b: 1,\n  }\n"
    )]
    #[case::comment_before_a_comma_prints_after_it(
        "k: [a # c\n  , b]\n",
        "k: [\n    a, # c\n    b,\n  ]\n"
    )]
    #[case::flow_key_of_a_flow_mapping_is_explicit(
        "k: {[a, # c\n  b]: 1}\n",
        "k: {\n    ? [\n      a, # c\n      b,\n    ]: 1,\n  }\n"
    )]
    #[case::flow_key_of_a_single_pair_is_explicit(
        "[[a, # c\n  b]: 1]\n",
        "[\n  {\n    ? [\n      a, # c\n      b,\n    ]: 1,\n  },\n]\n"
    )]
    #[case::flow_key_of_a_block_mapping_is_explicit(
        "? [a, # c\n  b]\n: 1\n",
        "? [\n    a, # c\n    b,\n  ]\n: 1\n"
    )]
    #[case::block_mapping_key_comment_stays_on_the_key_line(
        "k: # d\n  [a, # c\n  b]\n",
        "k: # d\n  [\n    a, # c\n    b,\n  ]\n"
    )]
    #[case::blank_line_between_two_elements_stays(
        "k: [\n  a,\n\n  # c\n  b\n  ]\n",
        "k: [\n    a,\n\n    # c\n    b,\n  ]\n"
    )]
    fn flow_collection_with_comment_prints_exactly(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_comments_stay_at_their_elements(input, &default_opts(), "default");
    }

    // Decisions entry "Three comment positions stay an exception": the loader
    // attaches these comments outside the collection, and the formatter prints
    // them where the AST holds them.
    #[rstest]
    #[case::own_line_before_the_closing_bracket(
        "k: [a, b\n  # c\n  ]\nl: 1\n",
        "k: [a, b]\n# c\nl: 1\n"
    )]
    #[case::inside_an_empty_flow_collection("k: [\n  # c\n  ]\nl: 1\n", "k: []\n# c\nl: 1\n")]
    #[case::own_line_between_a_key_and_its_colon(
        "k: {a\n  # c\n  : 1}\nl: 1\n",
        "k: { a: 1 }\n# c\nl: 1\n"
    )]
    fn excepted_comment_position_prints_where_the_ast_holds_it(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_comments_stay_at_their_elements(input, &default_opts(), "default");
    }

    // With the option that removes duplicate keys, the comment of a removed
    // entry moves above the next entry that stays; the flow mapping stays flow
    // and prints it.
    #[test]
    fn flow_mapping_stays_flow_with_the_comment_of_a_removed_duplicate_key() {
        let opts = YamlFormatOptions {
            format_remove_duplicate_keys: true,
            ..default_opts()
        };
        let output = format_yaml("k: {a: 1, # c\n  b: 2, a: 3}\n", &opts);
        assert_eq!(output, "k: {\n    # c\n    b: 2,\n    a: 3,\n  }\n");
        assert_eq!(format_yaml(&output, &opts), output);
    }

    // The deepest nesting the parser accepts, with no comment, one comment at the
    // bottom or one on every level: every level stays flow and breaks.  The loader and the
    // renderers recurse once per level, so the test runs on a thread with a
    // fixed 2 MiB stack, which a debug build must not overflow at this depth.
    #[rstest]
    #[case::sequences_with_a_comment_at_the_bottom("[", " # c\n 1", "]")]
    #[case::mappings_with_a_comment_at_the_bottom("{a: ", " # c\n 1", "}")]
    #[case::sequences_with_a_comment_on_every_level("[ # c\n", "1", "]")]
    #[case::mappings_with_a_comment_on_every_level("{ # c\n a: ", "1", "}")]
    #[case::mappings_with_a_key_comment_on_every_level("{a: # c\n ", "1", "}")]
    #[case::sequences_without_a_comment("[", "1", "]")]
    #[case::mappings_without_a_comment("{a: ", "1", "}")]
    fn flow_collections_nested_as_deep_as_the_parser_accepts_break_and_keep_their_comments(
        #[case] open: &'static str,
        #[case] innermost: &'static str,
        #[case] close: &'static str,
    ) {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || {
                let levels = rlsp_yaml_parser::MAX_COLLECTION_DEPTH - 1;
                let input = format!(
                    "{}{innermost}{}\n",
                    open.repeat(levels),
                    close.repeat(levels)
                );
                let opts = YamlFormatOptions {
                    max_nesting_depth: rlsp_yaml_parser::MAX_COLLECTION_DEPTH,
                    ..default_opts()
                };
                let output = format_yaml(&input, &opts);
                assert_eq!(output.matches(close).count(), levels, "style changed");
                assert_comments_stay_at_their_elements(&input, &opts, "limit 512");
            })
            .expect("the thread starts")
            .join()
            .expect("the formatter handles the deepest nesting the parser accepts");
    }

    // Block entries whose values are flow collections as deep as the parser
    // accepts: whether a collection holds a comment is found once per document,
    // not once per level, so many deep values cost no time with the square of
    // their depth.
    #[rstest]
    #[case::without_a_comment("x, y")]
    #[case::with_a_comment_at_the_bottom("x, # c\n y")]
    fn many_deep_flow_values_format_without_blowup(#[case] items: &'static str) {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || {
                let levels = rlsp_yaml_parser::MAX_COLLECTION_DEPTH - 2;
                let value = format!("{}[{items}]{}", "{a: ".repeat(levels), "}".repeat(levels));
                let input = (0..2).fold(String::new(), |mut input, i| {
                    let _ = writeln!(input, "k{i}: {value}");
                    input
                });
                let opts = YamlFormatOptions {
                    max_nesting_depth: rlsp_yaml_parser::MAX_COLLECTION_DEPTH,
                    ..default_opts()
                };

                let output = format_yaml(&input, &opts);

                assert_eq!(output.matches('}').count(), 2 * levels, "style changed");
                assert_comments_kept(&input, &opts, "many deep flow values");
                assert_eq!(format_yaml(&output, &opts), output);
            })
            .expect("the thread starts")
            .join()
            .expect("the formatter handles many values as deep as the parser accepts");
    }

    // Flow mappings as keys, each with a comment after its key and after the
    // `:` of its empty value, as deep as the parser accepts: every level prints
    // the `?` form of an entry whose key and value each have a comment, so its
    // frames come once per level.  A flow key nests deeper in the formatter
    // than a flow value: unoptimized, it needs more than 2 MiB at this depth,
    // also without comments, so the thread gets 4 MiB.
    #[rstest]
    #[case::flow_style(false)]
    #[case::enforced_block_style(true)]
    fn deep_flow_keys_with_comments_on_key_and_value_format_without_blowup(
        #[case] format_enforce_block_style: bool,
    ) {
        std::thread::Builder::new()
            .stack_size(4 << 20)
            .spawn(move || {
                let levels = rlsp_yaml_parser::MAX_COLLECTION_DEPTH - 2;
                let key = (0..levels).fold("x".to_owned(), |inner, _| {
                    format!("{{ ? {inner} # c\n : # d\n }}")
                });
                let input = format!("k: {key}\n");
                let opts = YamlFormatOptions {
                    max_nesting_depth: rlsp_yaml_parser::MAX_COLLECTION_DEPTH,
                    format_enforce_block_style,
                    ..default_opts()
                };

                let output = format_yaml(&input, &opts);

                assert_comments_kept(&input, &opts, "deep flow keys with comments");
                assert_eq!(format_yaml(&output, &opts), output);
            })
            .expect("the thread starts")
            .join()
            .expect("the formatter handles flow keys as deep as the parser accepts");
    }

    // A flow mapping as deep as the default nesting limit allows around a wide
    // sequence: the comment check visits each node once, so the time grows
    // with the size of the output, not with depth times width.
    #[rstest]
    #[case::default_width_without_a_comment(80, "")]
    #[case::default_width_with_a_comment_at_the_bottom(80, " # c\n")]
    #[case::widest_without_a_comment(usize::MAX, "")]
    #[case::widest_with_a_comment_at_the_bottom(usize::MAX, " # c\n")]
    fn deep_and_wide_flow_value_formats_without_blowup(
        #[case] print_width: usize,
        #[case] comment: &'static str,
    ) {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || {
                let levels = rlsp_yaml_parser::DEFAULT_MAX_NESTING_DEPTH - 6;
                let items: Vec<String> = (0..2_000).map(|i| format!("x{i}")).collect();
                let input = format!(
                    "k: {}[{},{comment} y]{}\n",
                    "{a: ".repeat(levels),
                    items.join(", "),
                    "}".repeat(levels)
                );
                let opts = YamlFormatOptions {
                    print_width,
                    ..default_opts()
                };

                let output = format_yaml(&input, &opts);

                assert_eq!(output.matches('}').count(), levels, "style changed");
                assert_comments_kept(&input, &opts, "deep and wide flow value");
            })
            .expect("the thread starts")
            .join()
            .expect("the formatter handles a deep and wide flow value");
    }

    // A broken flow collection in each place it can stand, and with each kind
    // of last element: its lines stand deeper than the block node that holds
    // it, a comma follows the last element, and the output loads to the same
    // data, keeps each comment at its element and formats to itself.
    #[rstest]
    #[case::explicit_value(
        "? - x\n: [alpha, bravo, charlie]\n",
        "? - x\n: [\n    alpha,\n    bravo,\n    charlie,\n  ]\n"
    )]
    #[case::root_after_a_marker(
        "--- [alpha, bravo, charlie]\n",
        "---\n[\n  alpha,\n  bravo,\n  charlie,\n]\n"
    )]
    #[case::mapping_value_in_a_broken_mapping(
        "{a: {bravo: 1, charlie: 2}, d: 1}\n",
        "{\n  a:\n    {\n      bravo: 1,\n      charlie: 2,\n    },\n  d: 1,\n}\n"
    )]
    #[case::last_is_an_alias(
        "- &x a\n- [alpha, bravo, charlie, *x]\n",
        "- &x a\n- [\n    alpha,\n    bravo,\n    charlie,\n    *x,\n  ]\n"
    )]
    #[case::last_is_a_tag_alone(
        "[alpha, bravo, !!str]\n",
        "[\n  alpha,\n  bravo,\n  !!str \"\",\n]\n"
    )]
    #[case::last_is_an_anchor_alone(
        "[alpha, bravo, &y]\n",
        "[\n  alpha,\n  bravo,\n  &y !!null \"\",\n]\n"
    )]
    #[case::last_is_a_key_alone(
        "{alpha: 1, bravo: 2, c: }\n",
        "{\n  alpha: 1,\n  bravo: 2,\n  c,\n}\n"
    )]
    #[case::last_is_an_alias_key_without_a_value(
        "- &x a\n- {alpha: 1, bravo: 2, *x : }\n",
        "- &x a\n- {\n    alpha: 1,\n    bravo: 2,\n    *x :,\n  }\n"
    )]
    #[case::last_is_an_empty_key(
        "{alpha: 1, bravo: 2, : b}\n",
        "{\n  alpha: 1,\n  bravo: 2,\n  : b,\n}\n"
    )]
    #[case::last_is_quoted("[alpha, bravo, \"c d\"]\n", "[\n  alpha,\n  bravo,\n  \"c d\",\n]\n")]
    #[case::last_breaks_too(
        "[alpha, [bravo, charlie, delta]]\n",
        "[\n  alpha,\n  [\n    bravo,\n    charlie,\n    delta,\n  ],\n]\n"
    )]
    #[case::last_has_a_comment("[alpha, bravo # c\n]\n", "[\n  alpha,\n  bravo, # c\n]\n")]
    #[case::last_has_no_value_and_a_comment(
        "{alpha: 1, b: # c\n}\n",
        "{\n  alpha: 1,\n  b: # c\n}\n"
    )]
    fn broken_flow_collection_loads_and_keeps_its_data_and_comments(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_broken_flow_collection(true, input, expected);
    }

    #[rstest]
    #[case::item_of_an_indentless_sequence(
        "k:\n- [alpha, bravo, charlie]\n",
        "k:\n- [\n    alpha,\n    bravo,\n    charlie,\n  ]\n"
    )]
    fn broken_flow_collection_in_an_indentless_sequence_loads_and_keeps_its_data(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_broken_flow_collection(false, input, expected);
    }

    fn assert_broken_flow_collection(indent_sequences: bool, input: &str, expected: &str) {
        let opts = YamlFormatOptions {
            print_width: 20,
            format_indent_sequences: indent_sequences,
            ..default_opts()
        };
        let output = format_yaml(input, &opts);
        assert_eq!(output, expected);
        assert!(
            rlsp_yaml_parser::load(&output).is_ok(),
            "output does not load: {output:?}"
        );
        assert_eq!(format_yaml(&output, &opts), output, "second format differs");
        let limit = opts.max_nesting_depth;
        assert_eq!(
            data_signature_within(&output, limit),
            data_signature_within(input, limit),
            "data differs"
        );
        assert_comments_stay_at_their_elements(input, &opts, "broken flow collection");
    }

    // A flow collection that fits on the key's line stays there; one that fits
    // only on the line below moves there; one that fits on neither breaks below
    // the key.  `  [aaaa, bbbb]` is 14 characters, `kkkk: [aaaa, bbbb]` 18.
    #[rstest]
    #[case::fits_on_the_key_line(18, "kkkk: [aaaa, bbbb]\n")]
    #[case::one_column_short_of_the_key_line(17, "kkkk:\n  [aaaa, bbbb]\n")]
    #[case::fits_on_the_line_below(14, "kkkk:\n  [aaaa, bbbb]\n")]
    #[case::one_column_short_of_the_line_below(13, "kkkk:\n  [\n    aaaa,\n    bbbb,\n  ]\n")]
    fn flow_value_moves_below_its_key_only_where_it_does_not_fit(
        #[case] print_width: usize,
        #[case] expected: &str,
    ) {
        for bracket_spacing in [true, false] {
            let opts = YamlFormatOptions {
                print_width,
                bracket_spacing,
                ..default_opts()
            };
            let output = format_yaml("kkkk: [aaaa, bbbb]\n", &opts);
            assert_eq!(output, expected);
            assert_eq!(format_yaml(&output, &opts), output, "second format differs");
        }
    }

    // A comment after the collection breaks it anyway, so a collection that
    // does not fit stays on the key's line, as Prettier prints it; the comment
    // does not count toward the width.
    #[rstest]
    #[case::block_mapping_fits_on_the_key_line(
        18,
        "kkkk: [aaaa, bbbb] # c\n",
        "kkkk: [aaaa, bbbb] # c\n"
    )]
    #[case::block_mapping_one_column_short(
        17,
        "kkkk: [aaaa, bbbb] # c\n",
        "kkkk: [\n    aaaa,\n    bbbb,\n  ] # c\n"
    )]
    #[case::sequence_item_one_column_short(
        19,
        "- kkkk: [aaaa, bbbb] # c\n",
        "- kkkk: [\n      aaaa,\n      bbbb,\n    ] # c\n"
    )]
    #[case::flow_mapping_one_column_short(
        14,
        "{k: [aaaa, bbbb] # c\n}\n",
        "{\n  k: [\n      aaaa,\n      bbbb,\n    ], # c\n}\n"
    )]
    fn flow_value_with_a_comment_after_it_stays_on_its_key_line(
        #[case] print_width: usize,
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        for bracket_spacing in [true, false] {
            let opts = YamlFormatOptions {
                print_width,
                bracket_spacing,
                ..default_opts()
            };
            let output = format_yaml(input, &opts);
            assert_eq!(output, expected);
            assert_eq!(format_yaml(&output, &opts), output, "second format differs");
            assert_comments_stay_at_their_elements(input, &opts, "comment after a flow value");
        }
    }

    // ---- Group: the nesting limit ----

    fn with_limit(max_nesting_depth: usize) -> YamlFormatOptions {
        YamlFormatOptions {
            max_nesting_depth,
            ..default_opts()
        }
    }

    // A text at the limit is formatted, the same text one level deeper is not.
    // The deeper text does format when the limit allows it, so it is the limit
    // that leaves it alone.
    #[rstest]
    #[case::flow_sequences("[ [ [ x ] ] ]\n", "[[[x]]]\n", "[ [ [ [ x ] ] ] ]\n")]
    #[case::flow_mappings(
        "{a: {b: {c: 1}}}\n",
        "{ a: { b: { c: 1 } } }\n",
        "{a: {b: {c: {d: 1}}}}\n"
    )]
    #[case::block_mappings(
        "a:\n  b:\n    c:   1\n",
        "a:\n  b:\n    c: 1\n",
        "a:\n  b:\n    c:\n      d:   1\n"
    )]
    fn text_at_the_limit_is_formatted_and_one_level_deeper_comes_back_unchanged(
        #[case] at_the_limit: &str,
        #[case] formatted: &str,
        #[case] one_level_deeper: &str,
    ) {
        assert_eq!(format_yaml(at_the_limit, &with_limit(3)), formatted);
        assert_eq!(
            format_yaml(one_level_deeper, &with_limit(3)),
            one_level_deeper
        );
        assert_ne!(
            format_yaml(one_level_deeper, &with_limit(4)),
            one_level_deeper
        );
    }

    #[test]
    fn text_over_the_limit_comes_back_byte_for_byte_whatever_the_other_options() {
        let input = "a:\r\n  b:\r\n    c:\r\n      d:   1\r\n";
        let opts = YamlFormatOptions {
            line_ending: LineEnding::Cr,
            insert_final_newline: false,
            ..with_limit(3)
        };
        assert_eq!(format_yaml(input, &opts), input);
    }

    #[rstest]
    #[case::mapping("a:   1\n", "a:   1\n")]
    #[case::sequence("- a\n", "- a\n")]
    #[case::scalar("a", "a\n")]
    fn limit_zero_formats_only_documents_without_collections(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &with_limit(0)), expected);
    }

    #[test]
    fn every_comment_position_is_kept_under_every_option_set() {
        for (name, opts) in option_sets() {
            for input in COMMENT_POSITIONS {
                let input = if opts.line_ending == LineEnding::Crlf {
                    input.replace('\n', "\r\n")
                } else {
                    (*input).to_string()
                };
                assert_comments_kept(&input, &opts, name);
            }
        }
    }

    #[rstest]
    #[case::leading_comment_stays_above_an_entry_with_key_and_value_comments(
        "x:\n  # lead\n  k: # c\n    v # d\n",
        "x:\n  # lead\n  k: # c\n    v # d\n"
    )]
    #[case::key_and_value_comments_in_second_entry_of_item(
        "- a: 1\n  k: # c\n    v # d\n",
        "- a: 1\n  k: # c\n    v # d\n"
    )]
    #[case::key_and_value_comments_in_first_entry_of_item(
        "a:\n  - k: # c\n      v # d\n",
        "a:\n  - k: # c\n      v # d\n"
    )]
    #[case::key_and_value_comments_below_leading_comment_of_item(
        "# lead\n- k: # c\n    v # d\n",
        "# lead\n- k: # c\n    v # d\n"
    )]
    #[case::key_and_value_comments_of_item_in_item(
        "- - k: # c\n      v # d\n",
        "- - k: # c\n      v # d\n"
    )]
    #[case::key_and_value_comments_in_explicit_mapping_key(
        "? a: # c\n    v # d\n  b: 1\n: x\n",
        "? a: # c\n    v # d\n  b: 1\n: x\n"
    )]
    #[case::key_comment_of_item_entry_stays_on_the_key_line(
        "- k: # c\n    v\n",
        "- k: # c\n    v\n"
    )]
    #[case::alias_key_without_value_keeps_the_space_before_the_colon(
        "&a x: 1\n*a : # c\n",
        "&a x: 1\n*a : # c\n"
    )]
    #[case::explicit_value_block_sequence_follows_the_entry(
        "? k\n: # c\n  - 1\n",
        "k:\n  # c\n  - 1\n"
    )]
    #[case::explicit_block_sequence_key_keeps_the_comment_of_its_item(
        "? - a # c\n  - b\n: v\n",
        "? - a # c\n  - b\n: v\n"
    )]
    #[case::anchor_before_block_scalar("a: &x | # c\n  t\n", "a: &x | # c\n  t\n")]
    #[case::empty_block_scalar_keeps_its_header_comment("a: |- # c\nb: 1\n", "a: |- # c\nb: 1\n")]
    #[case::block_scalar_content_comment_line_is_content(
        "a: | # c\n  # d\n  t\n",
        "a: | # c\n  # d\n  t\n"
    )]
    #[case::keep_chomp_header_comment_with_blank_lines(
        "a: |+ # c\n  t\n\nb: 1\n",
        "a: |+ # c\n  t\n\nb: 1\n"
    )]
    #[case::comment_after_keep_scalar_stays_below_it(
        "a: |+ # c\n  x\n# d\nb: 1\n",
        "a: |+ # c\n  x\n# d\nb: 1\n"
    )]
    #[case::header_comment_with_block_scalar_indicators(
        "a: | # |- x: y\n  t\n",
        "a: | # |- x: y\n  t\n"
    )]
    #[case::double_quoted_comment_with_hash_and_quote(
        "a: \"q # x\" # it's\n",
        "a: \"q # x\" # it's\n"
    )]
    #[case::block_scalar_with_space_only_line_keeps_the_comment_on_its_header(
        "a: |+ # c\n  x\n   \nb: 1\n",
        "a: |+ # c\n  x\n   \nb: 1\n"
    )]
    #[case::block_scalar_item_with_space_only_line_keeps_the_comment_on_its_header(
        "- |+ # c\n  x\n   \n",
        "- |+ # c\n  x\n   \n"
    )]
    #[case::null_item_with_comment_has_the_comment_above("- # c\n- x\n", "# c\n-\n- x\n")]
    #[case::scalar_item_with_comment_on_dash_line_has_the_comment_above(
        "- # c\n  v\n",
        "# c\n- v\n"
    )]
    #[case::empty_key_block_mapping_value_keeps_the_key_comment(
        ": # c\n  a: 1\n",
        ": # c\n  a: 1\n"
    )]
    #[case::empty_key_block_sequence_value_keeps_the_key_comment(
        ": # c\n  - 1\n",
        ": # c\n  - 1\n"
    )]
    #[case::empty_key_with_both_comments_and_block_value(
        "? # c\n: # d\n  a: 1\n",
        "# c\n: # d\n  a: 1\n"
    )]
    #[case::empty_key_anchored_block_value(": &x # c\n  a: 1\n", ": &x # c\n  a: 1\n")]
    #[case::empty_key_block_value_without_comment(":\n  a: 1\n", ":\n  a: 1\n")]
    #[case::dash_of_second_item_after_mapping_item(
        "- a: 1\n- # d\n  b: 2\n",
        "- a: 1\n# d\n- b: 2\n"
    )]
    #[case::dash_of_both_items("- # c\n  a: 1\n- # d\n  b: 2\n", "# c\n- a: 1\n# d\n- b: 2\n")]
    #[case::dash_of_items_with_key_and_value_comments(
        "- # c\n  k: # e\n    v # f\n- # g\n  l: 1\n",
        "# c\n- k: # e\n    v # f\n# g\n- l: 1\n"
    )]
    #[case::question_mark_after_nested_mapping(
        "a:\n  y: 1\n? # d\n  z\n: 1\n",
        "a:\n  y: 1\n# d\nz: 1\n"
    )]
    #[case::dash_of_second_item_in_nested_sequence(
        "a:\n  - b: 1\n  - # d\n    c: 2\nd: 3\n",
        "a:\n  - b: 1\n  # d\n  - c: 2\nd: 3\n"
    )]
    #[case::dash_of_second_inner_item(
        "- - a: 1\n  - # d\n    b: 1\n",
        "- - a: 1\n  # d\n  - b: 1\n"
    )]
    #[case::two_empty_items_with_dash_comments("- # c\n- # d\n", "# c\n-\n# d\n-\n")]
    #[case::multi_line_double_quoted_value_keeps_its_comment(
        "a: \"x\n  y\" # c\nb: 1\n",
        "a: \"x y\" # c\nb: 1\n"
    )]
    #[case::properties_line_comment_and_dash_comment_of_next_item(
        "- !!str # c\n- # d\n- x\n",
        "# c\n- !!str\n# d\n-\n- x\n"
    )]
    #[case::anchor_only_item_and_dash_comment_of_next_item(
        "- &x # c\n- # d\n",
        "# c\n- &x\n# d\n-\n"
    )]
    #[case::comment_below_tag_only_item_stays_below("- !!str\n# d\n- x\n", "- !!str\n# d\n- x\n")]
    #[case::comment_below_tag_only_item_after_blank_line(
        "- !!str\n\n# d\n\n- x\n",
        "- !!str\n\n# d\n\n- x\n"
    )]
    #[case::comment_below_anchor_only_value("a: &x\n# d\nb: 1\n", "a: &x\n# d\nb: 1\n")]
    #[case::tab_before_comment_becomes_two_spaces("a: v\t# c\n", "a: v # c\n")]
    #[case::hash_without_space_is_no_comment("a: v#c\n", "a: v#c\n")]
    #[case::comment_with_nel_stays_one_comment("a: v # x\u{85}y\n", "a: v # x\u{85}y\n")]
    #[case::key_comment_with_nel_and_value_comment(
        "k: # x\u{85}y\n  v # d\n",
        "k: # x\u{85}y\n  v # d\n"
    )]
    #[case::comment_with_trailing_spaces_keeps_them("a: v # c  \n", "a: v # c  \n")]
    #[case::empty_comment("a: v #\n", "a: v #\n")]
    #[case::empty_key_comment_and_value_comment("k: #\n  v # d\n", "k: #\n  v # d\n")]
    #[case::flow_sequence_with_comment_stays_flow(
        "a: [\n  # c\n  1\n  ]\n",
        "a: [\n    # c\n    1,\n  ]\n"
    )]
    #[case::flow_mapping_with_comment_stays_flow(
        "a: {\n  # c\n  b: 1\n  }\n",
        "a: {\n    # c\n    b: 1,\n  }\n"
    )]
    #[case::root_flow_sequence_comment_after_bracket("[ # c\n 1]\n", "[\n  # c\n  1,\n]\n")]
    #[case::flow_sequence_comment_before_second_item(
        "[1,\n # c\n 2]\n",
        "[\n  1,\n  # c\n  2,\n]\n"
    )]
    #[case::flow_sequence_trailing_comment_of_item(
        "a: [1, # c\n 2]\n",
        "a: [\n    1, # c\n    2,\n  ]\n"
    )]
    #[case::flow_mapping_comment_on_key_stays_on_the_key_line(
        "a: {b: # c\n 1}\n",
        "a: {\n    b: # c\n      1,\n  }\n"
    )]
    #[case::root_flow_mapping_comment_before_key("{ # c\n b: 1}\n", "{\n  # c\n  b: 1,\n}\n")]
    #[case::flow_mapping_trailing_comment_of_value(
        "{b: 1, # c\n d: 2}\n",
        "{\n  b: 1, # c\n  d: 2,\n}\n"
    )]
    #[case::flow_sequence_item_with_comment_stays_flow(
        "- [ # c\n  1]\n- x\n",
        "- [\n    # c\n    1,\n  ]\n- x\n"
    )]
    #[case::flow_comment_on_the_collection_keeps_it_flow("a: [1] # c\n", "a: [1] # c\n")]
    #[case::flow_mapping_comment_on_the_collection_keeps_it_flow(
        "a: {b: 1} # c\n",
        "a: { b: 1 } # c\n"
    )]
    #[case::flow_comment_above_the_entry_keeps_it_flow("# c\na: [1]\n", "# c\na: [1]\n")]
    #[case::comment_before_the_closing_bracket_goes_above_the_next_entry(
        "a: [1,\n # c\n ]\nb: 2\n",
        "a: [1]\n# c\nb: 2\n"
    )]
    #[case::inner_flow_comment_breaks_every_level(
        "a: [x, [ # c\n y], z]\n",
        "a: [\n    x,\n    [\n      # c\n      y,\n    ],\n    z,\n  ]\n"
    )]
    #[case::sibling_flow_collections_without_comment_stay_on_one_line(
        "[ # c\n [1, 2], {a: 1}]\n",
        "[\n  # c\n  [1, 2],\n  { a: 1 },\n]\n"
    )]
    #[case::only_the_collections_around_a_comment_break(
        "[[ # c\n 1], [2]]\n",
        "[\n  [\n    # c\n    1,\n  ],\n  [2],\n]\n"
    )]
    #[case::comment_on_inner_collection_breaks_the_outer(
        "[[1] # c\n, 2]\n",
        "[\n  [1], # c\n  2,\n]\n"
    )]
    #[case::sibling_without_comment_stays_on_one_line(
        "a: [1, 2]\nb: [ # c\n 3]\n",
        "a: [1, 2]\nb: [\n    # c\n    3,\n  ]\n"
    )]
    #[case::anchor_of_flow_collection_with_comment_stays_before_the_bracket(
        "a: &x [ # c\n 1]\n",
        "a: &x [\n    # c\n    1,\n  ]\n"
    )]
    #[case::quoted_empty_key_is_not_the_empty_key("\"\": 1\n", "\"\": 1\n")]
    #[case::single_quoted_empty_key_is_not_the_empty_key("'': 1\n", "\"\": 1\n")]
    #[case::anchored_quoted_empty_key_keeps_its_anchor(
        "&a \"\": x\nb: *a\n",
        "&a \"\": x\nb: *a\n"
    )]
    #[case::anchored_plain_empty_key_keeps_its_anchor("&a : x\nb: *a\n", "&a : x\nb: *a\n")]
    #[case::empty_string_key_of_flow_mapping_with_comment(
        "{ # c\n \"\": 1}\n",
        "{\n  # c\n  \"\": 1,\n}\n"
    )]
    #[case::empty_collection_as_first_key_below_properties_is_explicit(
        "&z\n? []\n: 1\n",
        "&z\n? []\n: 1\n"
    )]
    #[case::tagged_empty_collection_as_first_key_below_properties_is_implicit(
        "&z\n? !u []\n: 1\n",
        "&z\n!u []: 1\n"
    )]
    #[case::empty_collection_as_later_key_below_properties_stays_implicit(
        "&z\na: 1\n[]: 2\n",
        "&z\na: 1\n[]: 2\n"
    )]
    #[case::root_flow_mapping_with_properties_comment_and_empty_collection_key(
        "&z { # c\n {}: 1}\n",
        "&z {\n  # c\n  {}: 1,\n}\n"
    )]
    #[case::flow_mapping_value_with_properties_comment_and_empty_collection_key(
        "k: &z { # c\n {}: 1}\n",
        "k: &z {\n    # c\n    {}: 1,\n  }\n"
    )]
    #[case::comment_of_root_flow_sequence_with_properties_stays_inside(
        "&z [ # c\n a]\n",
        "&z [\n  # c\n  a,\n]\n"
    )]
    #[case::comment_of_root_flow_mapping_with_a_tag_stays_inside(
        "!t { # c\n a: 1}\n",
        "!t {\n  # c\n  a: 1,\n}\n"
    )]
    #[case::mapping_key_after_the_first_entry_keeps_its_comment_inside(
        "{ x: 1, { # c\n a: 1}: v }\n",
        "{\n  x: 1,\n  ? {\n    # c\n    a: 1,\n  }: v,\n}\n"
    )]
    #[case::mapping_key_after_the_first_entry_keeps_every_inner_comment_at_its_node(
        "{ x: 1, { # c\n a: 1, # d\n b: [ # e\n 2]}: v, y: 2 }\n",
        "{\n  x: 1,\n  ? {\n    # c\n    a: 1, # d\n    b: [\n        # e\n        2,\n      ],\n  }: v,\n  y: 2,\n}\n"
    )]
    #[case::mapping_key_as_the_first_entry_keeps_its_comment_inside(
        "{ { # c\n a: 1}: v, x: 1 }\n",
        "{\n  ? {\n    # c\n    a: 1,\n  }: v,\n  x: 1,\n}\n"
    )]
    #[case::block_mapping_key_keeps_its_comments_where_they_are(
        "? a: 1 # c\n  b: 2\n: v\n",
        "? a: 1 # c\n  b: 2\n: v\n"
    )]
    #[case::alias_key_with_an_anchored_block_value_keeps_the_space_before_the_colon(
        "x: &a k\n*a : &y\n  k: 1\n",
        "x: &a k\n*a : &y\n  k: 1\n"
    )]
    #[case::tagged_empty_key_with_an_anchored_block_value_keeps_the_space_before_the_colon(
        "!t : &y\n  - 1\n",
        "!t : &y\n  - 1\n"
    )]
    #[case::tagged_empty_key_after_an_empty_value_in_a_flow_mapping_with_comment(
        "{ a, !t : 1, # c\n}\n",
        "{\n  a,\n  !t : 1, # c\n}\n"
    )]
    #[case::empty_key_after_an_empty_value_in_a_flow_mapping_with_comment(
        "{ # c\n a, : x, c: 1}\n",
        "{\n  # c\n  a,\n  : x,\n  c: 1,\n}\n"
    )]
    #[case::explicit_tagged_empty_key_after_an_empty_value_prints_implicit(
        "a:\n? !t\n: 1\nb: 2\n",
        "a:\n!t : 1\nb: 2\n"
    )]
    #[case::explicit_empty_key_after_an_empty_value_prints_implicit("a:\n?\n: x\n", "a:\n: x\n")]
    #[case::tagged_empty_key_after_a_value_stays_implicit("a: 1\n!t : 2\n", "a: 1\n!t : 2\n")]
    #[case::sequence_key_keeps_its_comment_inside(
        "{ [ # c\n a ]: v }\n",
        "{\n  ? [\n    # c\n    a,\n  ]: v,\n}\n"
    )]
    fn comment_position_prints_exactly(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_comments_kept(input, &default_opts(), "default");
    }

    #[rstest]
    #[case::block_sequence_value_stays_indentless(
        YamlFormatOptions { format_indent_sequences: false, ..default_opts() },
        "k: # c\n- 1\n",
        "k: # c\n- 1\n"
    )]
    #[case::enforce_block_keeps_empty_flow_collection_inline(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "a: {} # c\n",
        "a: {} # c\n"
    )]
    #[case::enforce_block_value_with_key_comment(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "a: # c\n  [1, 2] # d\n",
        "# c\na: # d\n  - 1\n  - 2\n"
    )]
    #[case::wrapped_flow_value_keeps_comment_after_the_last_line(
        YamlFormatOptions { print_width: 20, ..default_opts() },
        "k: [alpha, bravo, charlie] # c\n",
        "k: [\n    alpha,\n    bravo,\n    charlie,\n  ] # c\n"
    )]
    #[case::enforce_block_flow_collection_with_comment_prints_like_the_default(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "a: [ # c\n 1]\nb: [2]\n",
        "a:\n  # c\n  - 1\nb:\n  - 2\n"
    )]
    #[case::inner_flow_collection_without_comment_wraps_inside_the_flow_parent(
        YamlFormatOptions { print_width: 10, ..default_opts() },
        "[ # c\n [aaaa, bbbb, cccc, dddd], 1]\n",
        "[\n  # c\n  [\n    aaaa,\n    bbbb,\n    cccc,\n    dddd,\n  ],\n  1,\n]\n"
    )]
    #[case::enforce_block_flow_sequence_with_comment(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "a: [\n  # c\n  1\n  ]\n",
        "a:\n  # c\n  - 1\n"
    )]
    #[case::enforce_block_flow_mapping_with_comment(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "a: {\n  # c\n  b: 1\n  }\n",
        "a:\n  # c\n  b: 1\n"
    )]
    #[case::enforce_block_root_flow_sequence_comment_after_bracket(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "[ # c\n 1]\n",
        "# c\n- 1\n"
    )]
    #[case::enforce_block_flow_sequence_comment_before_second_item(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "[1,\n # c\n 2]\n",
        "- 1\n# c\n- 2\n"
    )]
    #[case::enforce_block_flow_sequence_trailing_comment_of_item(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "a: [1, # c\n 2]\n",
        "a:\n  - 1 # c\n  - 2\n"
    )]
    #[case::enforce_block_flow_mapping_comment_on_key_stays_on_the_key_line(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "a: {b: # c\n 1}\n",
        "a:\n  b: # c\n    1\n"
    )]
    #[case::enforce_block_root_flow_mapping_comment_before_key(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "{ # c\n b: 1}\n",
        "# c\nb: 1\n"
    )]
    #[case::enforce_block_flow_mapping_trailing_comment_of_value(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "{b: 1, # c\n d: 2}\n",
        "b: 1 # c\nd: 2\n"
    )]
    #[case::enforce_block_flow_sequence_item_with_comment(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "- [ # c\n  1]\n- x\n",
        "# c\n- - 1\n- x\n"
    )]
    #[case::enforce_block_inner_flow_comment_makes_every_level_block(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "a: [x, [ # c\n y], z]\n",
        "a:\n  - x\n  # c\n  - - y\n  - z\n"
    )]
    #[case::enforce_block_anchor_of_flow_collection_with_comment_stays_before_the_items(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "a: &x [ # c\n 1]\n",
        "a: &x\n  # c\n  - 1\n"
    )]
    #[case::enforce_block_empty_string_key_of_flow_mapping_with_comment(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "{ # c\n \"\": 1}\n",
        "# c\n\"\": 1\n"
    )]
    #[case::enforce_block_root_mapping_with_properties_and_empty_collection_key(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "&z { # c\n {}: 1}\n",
        "# c\n&z\n? {}\n: 1\n"
    )]
    #[case::enforce_block_mapping_value_with_properties_and_empty_collection_key(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "k: &z { # c\n {}: 1}\n",
        "k: &z\n  # c\n  ? {}\n  : 1\n"
    )]
    #[case::enforce_block_comment_of_root_with_properties_goes_above_them(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "&z [ # c\n a]\n",
        "# c\n&z\n- a\n"
    )]
    #[case::enforce_block_comment_of_root_mapping_with_a_tag_goes_above_it(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "!t { # c\n a: 1}\n",
        "# c\n!t\na: 1\n"
    )]
    #[case::enforce_block_flow_mapping_key_after_the_first_entry_keeps_its_comment_inside(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "{ x: 1, { # c\n a: 1}: v }\n",
        "x: 1\n? {\n    # c\n    a: 1,\n  }\n: v\n"
    )]
    #[case::enforce_block_flow_mapping_key_keeps_every_inner_comment_at_its_node(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "{ x: 1, { # c\n a: 1, # d\n b: [ # e\n 2]}: v, y: 2 }\n",
        "x: 1\n? {\n    # c\n    a: 1, # d\n    b: [\n        # e\n        2,\n      ],\n  }\n: v\ny: 2\n"
    )]
    #[case::enforce_block_flow_mapping_key_as_the_first_entry_keeps_its_comment_inside(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "{ { # c\n a: 1}: v, x: 1 }\n",
        "? {\n    # c\n    a: 1,\n  }\n: v\nx: 1\n"
    )]
    #[case::enforce_block_tagged_empty_key_after_an_empty_value_is_implicit(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "{ a, !t : 1, # c\n}\n",
        "a:\n!t : 1 # c\n"
    )]
    #[case::enforce_block_empty_key_after_an_empty_value_is_implicit(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "{ # c\n a, : x, c: 1}\n",
        "# c\na:\n: x\nc: 1\n"
    )]
    #[case::enforce_block_flow_sequence_key_keeps_its_comment_inside(
        YamlFormatOptions { format_enforce_block_style: true, ..default_opts() },
        "{ [ # c\n a ]: v }\n",
        "? [\n    # c\n    a,\n  ]\n: v\n"
    )]
    #[case::crlf_header_comment(
        YamlFormatOptions { line_ending: LineEnding::Crlf, ..default_opts() },
        "a: | # c\r\n  t\r\n",
        "a: | # c\r\n  t\r\n"
    )]
    #[case::no_final_newline_after_header_comment(
        YamlFormatOptions { insert_final_newline: false, ..default_opts() },
        "a: | # c\n  t\n",
        "a: | # c\n  t"
    )]
    fn comment_position_prints_exactly_with_options(
        #[case] opts: YamlFormatOptions,
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &opts), expected);
        assert_comments_kept(input, &opts, "options");
    }

    #[test]
    fn duplicate_key_removal_keeps_comments_of_surviving_entries() {
        let opts = YamlFormatOptions {
            format_remove_duplicate_keys: true,
            ..default_opts()
        };
        let input = "a: 1\nb: # c\n  v # d\na: 2\n";
        let output = format_yaml(input, &opts);
        assert_eq!(output, "b: # c\n  v # d\na: 2\n");
        assert_eq!(format_yaml(&output, &opts), output);
    }

    // A comment that moves above its entry takes the blank line of that entry
    // with it; the lines of the block scalar and the comment itself never get a
    // blank line inside.  An entry that keeps `?` for its two comments keeps
    // the blank lines around it.
    #[rstest]
    #[case::header_comment_between_blank_lines(
        "a: 1\n\nb: | # c\n  t\n\nc: 1\n",
        "a: 1\n\nb: | # c\n  t\n\nc: 1\n"
    )]
    #[case::slot_comment_keeps_blank_lines(
        "a: 1\n\nk: # c\n  sub: 1\n\nb: 1\n",
        "a: 1\n\nk: # c\n  sub: 1\n\nb: 1\n"
    )]
    #[case::key_and_value_comments_keep_blank_lines(
        "a: 1\n\nk: # c\n  v # d\n\nb: 1\n",
        "a: 1\n\nk: # c\n  v # d\n\nb: 1\n"
    )]
    #[case::explicit_entry_for_two_comments_keeps_the_blank_line_above(
        "a: 1\n\nk: # c\n  | # d\n  t\n\nb: 1\n",
        "a: 1\n\n? k # c\n: | # d\n  t\n\nb: 1\n"
    )]
    #[case::leading_comment_line_keeps_its_blank_line_after_an_explicit_entry(
        "k: # c\n  | # d\n  t\n\n# e\nb: 1\n",
        "? k # c\n: | # d\n  t\n\n# e\nb: 1\n"
    )]
    fn moved_comment_does_not_disturb_blank_lines(#[case] input: &str, #[case] expected: &str) {
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, expected);
        assert_eq!(scalar_values(&output), scalar_values(input));
        assert_comments_kept(input, &default_opts(), "default");
    }

    // A comment on its own line is one the server reads: a suppression
    // comment at the end of a key's line would become active above the entry.
    // Before a block scalar whose header has a comment of its own, the key's
    // comment keeps its line: the entry keeps `?`.
    #[test]
    fn key_comment_before_a_block_scalar_with_a_comment_stays_inactive() {
        let input = "k: # rlsp-yaml-disable-next-line\n  | # d\n  v\n";
        assert!(
            !crate::validation::suppression::build_suppression_map(input).is_suppressed(1, "any")
        );
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, "? k # rlsp-yaml-disable-next-line\n: | # d\n  v\n");
        let suppression = crate::validation::suppression::build_suppression_map(&output);
        assert!(!suppression.is_suppressed(1, "any"));
        assert!(!suppression.is_suppressed(2, "any"));
    }

    // The comment on the `:` line of an empty value stays there: a suppression
    // comment does not move to a line of its own above the next key.
    #[test]
    fn comment_on_the_colon_line_of_an_empty_value_stays_inactive() {
        let input = "? - a\n: # rlsp-yaml-disable-next-line\nb: 1\n";
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, input);
        let suppression = crate::validation::suppression::build_suppression_map(&output);
        assert!((0..4).all(|line| !suppression.is_suppressed(line, "any")));
    }

    // A comment that stays on its line stays inactive.
    #[test]
    fn key_comment_that_stays_on_its_line_stays_inactive() {
        let input = "k: # rlsp-yaml-disable-next-line\n  v\n";
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, "k: # rlsp-yaml-disable-next-line\n  v\n");
        let suppression = crate::validation::suppression::build_suppression_map(&output);
        assert!(!suppression.is_suppressed(1, "any"));
        assert!(!suppression.is_suppressed(0, "any"));
    }

    // The text of a comment is printed as written, at a value, at a key that
    // moves above its entry, and on a block scalar's header.
    #[rstest]
    #[case::bare_hash("#")]
    #[case::without_space("#nospace")]
    #[case::two_spaces("#  two  spaces")]
    #[case::trailing_spaces("# t  ")]
    #[case::inner_hash_and_unicode("# a # b ü 日本")]
    #[case::unbalanced_quotes("# it's \"odd")]
    #[case::sequence_text("# - x")]
    #[case::document_marker_text("# ---")]
    #[case::mapping_text("# a: b")]
    #[case::block_scalar_indicators("# |- >+")]
    #[case::nel("# a\u{85}b")]
    #[case::line_separator("# a\u{2028}b")]
    #[case::emoji("# \u{1F600}")]
    fn comment_text_is_kept_at_every_slot(#[case] comment: &str) {
        for input in [
            format!("a: v {comment}\n"),
            format!("k: {comment}\n  v # d\n"),
            format!("k: {comment}\n  sub: 1\n"),
            format!("a: | {comment}\n  t\n"),
            format!("- {comment}\n  a: 1\n"),
            format!("? k {comment}\n: v\n"),
        ] {
            assert_comments_kept(&input, &default_opts(), "default");
            let output = format_yaml(&input, &default_opts());
            assert!(
                output.contains(comment.trim_end()),
                "comment text changed: input {input:?}, output {output:?}"
            );
        }
    }

    // A group breaks where Prettier breaks it: the text behind it on its line
    // counts toward the width (here the comma behind the inner sequence).
    #[rstest]
    #[case::comma_ends_at_the_width(36, true)]
    #[case::comma_passes_the_width(37, false)]
    fn flow_collection_breaks_when_the_text_behind_it_passes_the_width(
        #[case] second_item_len: usize,
        #[case] inner_on_one_line: bool,
    ) {
        let first = "a".repeat(37);
        let second = "b".repeat(second_item_len);
        let input = format!("[[{first}, {second}], d]\n");
        let inner = format!("  [{first}, {second}],");
        assert_eq!(inner.len() <= 80, inner_on_one_line);

        let output = format_yaml(&input, &default_opts());

        assert_eq!(
            output.lines().any(|line| line == inner),
            inner_on_one_line,
            "{output}"
        );
        assert_comments_kept(&input, &default_opts(), "default");
        assert_eq!(format_yaml(&output, &default_opts()), output);
    }

    // A comment at the end of the line does not count toward the width.
    #[test]
    fn flow_collection_that_fits_without_its_comment_stays_on_one_line() {
        let collection = format!("k: [{}, {}]", "a".repeat(36), "b".repeat(36));
        assert_eq!(collection.len(), 79);
        let input = format!("{collection} # a comment that passes the width\n");

        assert_formats_to(&input, &input);
        assert_comments_stay_at_their_elements(&input, &default_opts(), "default");
    }

    #[rstest]
    #[case::default_width(80)]
    #[case::narrow(20)]
    #[case::widest(usize::MAX)]
    fn many_flow_collections_with_comments_format_without_blowup(#[case] print_width: usize) {
        let opts = YamlFormatOptions {
            print_width,
            ..default_opts()
        };
        let input = "- [aaaaaaaa, bbbbbbbb, cccccccc] # c\n".repeat(20_000);

        let output = format_yaml(&input, &opts);

        assert_eq!(output.matches("# c").count(), 20_000);
        assert_comments_kept(&input, &opts, "many flow collections");
        assert_eq!(format_yaml(&output, &opts), output);
    }

    #[rstest]
    #[case::default_width(80)]
    #[case::narrow(20)]
    #[case::widest(usize::MAX)]
    fn long_flow_sequence_formats_without_blowup(#[case] print_width: usize) {
        let opts = YamlFormatOptions {
            print_width,
            ..default_opts()
        };
        let items: Vec<String> = (0..20_000).map(|i| format!("[a{i}, b{i}]")).collect();
        let input = format!("k: [{}]\n", items.join(", "));

        let output = format_yaml(&input, &opts);

        assert_comments_kept(&input, &opts, "long flow sequence");
        assert_eq!(format_yaml(&output, &opts), output);
    }

    #[rstest]
    #[case::default_width(80)]
    #[case::narrow(20)]
    #[case::widest(usize::MAX)]
    fn many_broken_flow_values_format_without_blowup(#[case] print_width: usize) {
        let opts = YamlFormatOptions {
            print_width,
            ..default_opts()
        };
        let entries = (0..20_000).fold(String::new(), |mut entries, i| {
            let _ = writeln!(
                entries,
                "k{i}: [aaaaaaaa, bbbbbbbb, cccccccc, dddddddd, eeeeeeee, ffffffff]"
            );
            entries
        });
        let values: Vec<String> = (0..20_000).map(|i| format!("a{i}: [x{i}, y{i}]")).collect();
        let input = format!("{entries}m: {{{}}}\n", values.join(", "));

        let output = format_yaml(&input, &opts);

        assert_comments_kept(&input, &opts, "many broken flow values");
        assert_eq!(format_yaml(&output, &opts), output);
    }

    // Nothing follows the `:`, `-` or `?` of an entry without a value, so no
    // space does; properties after it keep theirs.  A block sequence that is an
    // item starts on the dash line.
    #[rstest]
    #[case::keys_without_a_value_and_a_nested_sequence(
        "a:\nb:\n- \n- - x\n  - y\n",
        "a:\nb:\n  -\n  - - x\n    - y\n"
    )]
    #[case::anchor_as_a_value("a: &x\n", "a: &x\n")]
    #[case::tag_as_a_value("a: !t\n", "a: !t\n")]
    #[case::null_tag_as_a_value("a: !!null\n", "a: !!null\n")]
    #[case::quoted_empty_value("a: \"\"\n", "a: \"\"\n")]
    #[case::alias_key_without_a_value("b: &a 1\n*a :\n", "b: &a 1\n*a :\n")]
    #[case::anchor_key_without_a_value("&x :\n", "&x :\n")]
    #[case::tag_key_without_a_value("!t :\n", "!t :\n")]
    #[case::explicit_key_without_a_value("? a\n", "a:\n")]
    #[case::anchor_as_an_item("- &x\n", "- &x\n")]
    #[case::tag_as_an_item("- !t\n", "- !t\n")]
    #[case::empty_item("-\n", "-\n")]
    #[case::empty_item_in_an_item("- -\n", "- -\n")]
    #[case::three_levels("- - - x\n    - y\n  - z\n", "- - - x\n    - y\n  - z\n")]
    #[case::mapping_in_a_nested_sequence("- - a: 1\n    b: 2\n", "- - a: 1\n    b: 2\n")]
    #[case::anchored_sequence_item("- &a\n  - y\n", "- &a\n  - y\n")]
    #[case::tagged_sequence_item("- !t\n  - - q\n", "- !t\n  - - q\n")]
    #[case::block_scalar_in_a_nested_sequence("- - |\n    t  \n", "- - |\n    t  \n")]
    #[case::key_without_a_value_with_a_comment("a: # c\n", "a: # c\n")]
    #[case::key_without_a_value_above_a_comment("a:\n  # c\n", "a:\n# c\n")]
    fn entry_without_a_value_ends_its_line(#[case] input: &str, #[case] expected: &str) {
        assert_formats_to(input, expected);
        assert_comments_kept(input, &default_opts(), "default");
        assert_eq!(format_yaml(expected, &default_opts()), expected);
    }

    // In a flow mapping an entry with an empty value prints as its key alone
    // (YAML 1.2.2 §7.4.2).  A key with no text of its own keeps its colon.
    #[rstest]
    #[case::keys_alone("k: { a: , b: }\n", "k: { a, b }\n")]
    #[case::trailing_comma("{ a: , }\n", "{ a }\n")]
    #[case::explicit_key("{ ? a, b }\n", "{ a, b }\n")]
    #[case::empty_key_keeps_its_colon("{ : }\n", "{ : }\n")]
    #[case::empty_key_before_another("{ : , b: }\n", "{ :, b }\n")]
    #[case::anchor_as_a_value("{ a: &x }\n", "{ a: &x }\n")]
    #[case::tag_as_a_value("{ a: !t }\n", "{ a: !t }\n")]
    #[case::quoted_empty_value("{ a: \"\" }\n", "{ a: \"\" }\n")]
    #[case::alias_key_keeps_its_colon("{ *a : , b: &a 1 }\n", "{ *a :, b: &a 1 }\n")]
    #[case::anchor_key_keeps_its_colon("{ &x : , b }\n", "{ &x :, b }\n")]
    #[case::tag_key_keeps_its_colon("{ !t : , b }\n", "{ !t :, b }\n")]
    #[case::sequence_key("{ [a]: , b: }\n", "{ [a], b }\n")]
    #[case::mapping_key("{ {b: c}: }\n", "{ { b: c } }\n")]
    #[case::quoted_keys_that_read_as_indicators(
        "{ \"?\": , \"-\": , \":\": , \"a:\": , \"a #b\": , \"&a\": }\n",
        "{ \"?\", \"-\", \":\", \"a:\", \"a #b\", \"&a\" }\n"
    )]
    #[case::quoted_empty_key("{ \"\": , b }\n", "{ \"\", b }\n")]
    #[case::comment_on_the_key_line("{ a: # c\n  , b }\n", "{\n  a: # c\n  ,\n  b,\n}\n")]
    #[case::comment_after_the_comma("{ a: , # c\n b: }\n", "{\n  a,\n  # c\n  b,\n}\n")]
    fn flow_entry_without_a_value_prints_its_key_alone(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_formats_to(input, expected);
        assert_comments_kept(input, &default_opts(), "default");
        assert_eq!(format_yaml(expected, &default_opts()), expected);
    }

    #[rstest]
    #[case::keys_alone("{ a: , b: }\n", "{a, b}\n")]
    #[case::alias_key("{ *a : , b: &a 1 }\n", "{*a :, b: &a 1}\n")]
    #[case::tag_key("{ !t : }\n", "{!t :}\n")]
    #[case::anchor_key("{ &x : }\n", "{&x :}\n")]
    #[case::empty_key("{ : }\n", "{:}\n")]
    #[case::sequence_key("{ [a]: }\n", "{[a]}\n")]
    fn flow_entry_without_a_value_keeps_its_data_without_bracket_spacing(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let opts = YamlFormatOptions {
            bracket_spacing: false,
            ..default_opts()
        };
        assert_eq!(format_yaml(input, &opts), expected);
        assert_comments_kept(input, &opts, "no bracket spacing");
        assert_eq!(format_yaml(expected, &opts), expected);
    }

    #[rstest]
    #[case::two_levels("- - x\n  - y\n", "-   - x\n    - y\n")]
    #[case::three_levels("- - - x\n    - y\n", "-   -   - x\n        - y\n")]
    #[case::block_scalar("- - |\n    t  \n", "-   - |\n        t  \n")]
    fn nested_sequence_starts_on_the_dash_line_at_tab_width_four(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let opts = YamlFormatOptions {
            tab_width: 4,
            ..default_opts()
        };
        assert_eq!(format_yaml(input, &opts), expected);
        assert_comments_kept(input, &opts, "tab width four");
        assert_eq!(format_yaml(expected, &opts), expected);
    }

    // A flow collection key that breaks over lines keeps its `?`, with and
    // without a value.
    #[rstest]
    #[case::broken_at_a_narrow_width(
        "{ [aaaaaaaaaaaa, bbbbbbbbbbbb]: , c: }\n".to_string(),
        20
    )]
    #[case::longer_than_an_implicit_key(format!("{{ [{}]: , c: }}\n", "a".repeat(1100)), 80)]
    #[case::longer_than_an_implicit_key_on_one_line(
        format!("{{ [{}]: , c: }}\n", "a".repeat(1100)),
        usize::MAX
    )]
    fn collection_key_without_a_value_keeps_its_question_mark(
        #[case] input: String,
        #[case] print_width: usize,
    ) {
        let opts = YamlFormatOptions {
            print_width,
            ..default_opts()
        };

        let output = format_yaml(&input, &opts);

        assert!(output.contains("? ["), "{output}");
        assert_comments_kept(&input, &opts, "collection key");
        assert_eq!(format_yaml(&output, &opts), output);
    }

    // A comment after a key stays on the key's line, and the value stays on
    // the line below it, as Prettier prints them.  A value that prints nothing
    // or only its properties stays on the key's line, and a block scalar keeps
    // its header there.
    #[rstest]
    #[case::scalar_below("k: # c\n  v\n", "k: # c\n  v\n")]
    #[case::scalar_below_with_its_own_comment("k: # c\n  v # e\n", "k: # c\n  v # e\n")]
    #[case::no_value("k: # c\n", "k: # c\n")]
    #[case::no_value_before_another_entry("k: # c\nj: 1\n", "k: # c\nj: 1\n")]
    #[case::alias_key("b: &a 1\n*a : # c\n  v\n", "b: &a 1\n*a : # c\n  v\n")]
    #[case::anchor_alone_as_the_value("a: &x # c\n", "a: &x # c\n")]
    #[case::tag_alone_as_the_value("a: !!str # c\nb: 1\n", "a: !!str # c\nb: 1\n")]
    #[case::alias_below("b: &a 1\nk: # c\n  *a\n", "b: &a 1\nk: # c\n  *a\n")]
    #[case::block_sequence_below("k: # c\n  - x\n", "k: # c\n  - x\n")]
    #[case::block_mapping_below("k: # c\n  x: 1\n", "k: # c\n  x: 1\n")]
    #[case::flow_sequence_below("k: # c\n  [a, b]\n", "k: # c\n  [a, b]\n")]
    #[case::flow_sequence_below_with_its_own_comment(
        "k: # c\n  [a, b] # e\n",
        "k: # c\n  [a, b] # e\n"
    )]
    #[case::in_a_sequence_item("- k: # c\n    v\n", "- k: # c\n    v\n")]
    #[case::in_a_nested_mapping("x:\n  y: # c\n    z\n", "x:\n  y: # c\n    z\n")]
    #[case::in_a_block_mapping_key("? k: # c\n    v\n: x\n", "? k: # c\n    v\n: x\n")]
    #[case::in_the_value_of_an_explicit_entry(
        "? - a\n: k: # c\n    v\n",
        "? - a\n: k: # c\n    v\n"
    )]
    #[case::anchor_on_the_key_line("a: &x # c\n  v\n", "a: &x # c\n  v\n")]
    #[case::tag_on_the_key_line("a: !t # c\n  v\n", "a: !t # c\n  v\n")]
    #[case::anchor_and_tag_on_the_key_line("a: &x !t # c\n  v # e\n", "a: &x !t # c\n  v # e\n")]
    #[case::tag_on_the_key_line_of_a_quoted_value("k: !t # c\n  \"q\"\n", "k: !t # c\n  \"q\"\n")]
    #[case::anchor_on_the_value_line("k: # c\n  &x v\n", "k: # c\n  &x v\n")]
    #[case::tag_on_the_value_line("k: # c\n  !t v\n", "k: # c\n  !t v\n")]
    #[case::anchor_on_the_key_line_of_a_flow_sequence(
        "k: &x # c\n  [a, b]\n",
        "k: &x # c\n  [a, b]\n"
    )]
    #[case::anchor_and_tag_on_the_key_line_of_a_flow_mapping(
        "k: &x !t # c\n  { a: 1 } # e\n",
        "k: &x !t # c\n  { a: 1 } # e\n"
    )]
    #[case::anchor_on_the_value_line_of_a_flow_sequence("k: # c\n  &x [a]\n", "k: # c\n  &x [a]\n")]
    #[case::anchor_on_the_key_line_in_an_item("- k: &x # c\n    v\n", "- k: &x # c\n    v\n")]
    #[case::explicit_entry_with_an_anchored_value("? a # c\n: &x 1\n", "a: # c\n  &x 1\n")]
    #[case::explicit_entry("? a # c\n: 1\n", "a: # c\n  1\n")]
    #[case::explicit_entry_with_a_value_comment("? a # c\n: 1 # d\n", "a: # c\n  1 # d\n")]
    fn comment_after_a_key_stays_there_and_the_value_stays_below(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_formats_to(input, expected);
        assert_comments_stay_at_their_elements(input, &default_opts(), "default");
        assert_eq!(format_yaml(expected, &default_opts()), expected);
    }

    // The same entries where the comment keeps its entry but the text around it
    // changes: a second property joins the first on the key's line, a block scalar keeps
    // its header on the key's line, and a header with a comment of its own
    // keeps the entry's `?`.
    #[rstest]
    #[case::second_property_on_the_value_line("k: &x # c\n  !t v\n", "k: &x !t # c\n  v\n")]
    #[case::literal_below("k: # c\n  |\n  x\n", "k: | # c\n  x\n")]
    #[case::keep_literal_below("k: # c\n  |+\n  x\n\n", "k: |+ # c\n  x\n\n")]
    #[case::literal_with_a_header_comment("k: # c\n  | # e\n  x\n", "? k # c\n: | # e\n  x\n")]
    #[case::empty_key(": # c\n  v\n", ": v # c\n")]
    fn comment_after_a_key_is_kept_with_its_data(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_comments_kept(input, &default_opts(), "default");
        assert_eq!(format_yaml(expected, &default_opts()), expected);
    }

    #[rstest]
    #[case::tab_width_four_in_an_item(4, true, "- k: # c\n    v\n", "-   k: # c\n        v\n")]
    #[case::tab_width_one_in_an_item(1, true, "- k: # c\n    v\n", "- k: # c\n    v\n")]
    #[case::tab_width_four_in_a_key(
        4,
        true,
        "? k: # c\n    v\n: x\n",
        "?   k: # c\n        v\n: x\n"
    )]
    #[case::indentless_sequence(2, false, "j:\n  - k: # c\n      v\n", "j:\n- k: # c\n    v\n")]
    #[case::indentless_sequence_at_tab_width_four(
        4,
        false,
        "j:\n  - k: # c\n      v\n",
        "j:\n-   k: # c\n        v\n"
    )]
    fn value_below_a_key_comment_is_indented_below_its_key(
        #[case] tab_width: usize,
        #[case] format_indent_sequences: bool,
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let opts = YamlFormatOptions {
            tab_width,
            format_indent_sequences,
            ..default_opts()
        };
        assert_eq!(format_yaml(input, &opts), expected);
        assert_comments_stay_at_their_elements(input, &opts, "indentation");
        assert_eq!(format_yaml(expected, &opts), expected);
    }

    // A code action prints a subtree at the indentation of its place in the
    // document: the value below a key's comment stays right of its key there.
    #[test]
    fn format_subtree_keeps_the_value_below_a_key_comment_right_of_its_key() {
        let source = "k: # c\n  v\nj: 1\n";
        let node = parse_root(source);

        let result = format_subtree(&node, source, Directives::NONE, &default_opts(), 4);

        assert_eq!(result, "k: # c\n      v\n    j: 1");
    }

    #[test]
    fn flow_value_below_a_key_comment_becomes_a_block_collection_below_it() {
        let opts = YamlFormatOptions {
            format_enforce_block_style: true,
            ..default_opts()
        };
        let input = "k: # c\n  [a, b]\n";
        assert_eq!(format_yaml(input, &opts), "k: # c\n  - a\n  - b\n");
        assert_comments_kept(input, &opts, "enforce block style");
    }

    // An entry written with `?` prints as `key: value` where that loads to the
    // same data; a key that is a block scalar or a block collection keeps its
    // `?`, and so does a key longer than an implicit key may be.
    #[rstest]
    #[case::scalar_keys("? a\n: 1\n? b\n", "a: 1\nb:\n")]
    #[case::block_sequence_value("? a\n:\n  - x\n", "a:\n  - x\n")]
    #[case::literal_key("? |\n  x\n: v\n", "? |\n  x\n: v\n")]
    #[case::folded_key("? >-\n  x\n   y\n: v\n", "? >-\n  x\n   y\n: v\n")]
    #[case::literal_key_in_an_item("- ? |\n    x\n  : v\n", "- ? |\n    x\n  : v\n")]
    #[case::block_sequence_key("? - a\n: 1\n", "? - a\n: 1\n")]
    #[case::block_mapping_key("? a: 1\n: 2\n", "? a: 1\n: 2\n")]
    #[case::single_quoted_key_over_lines("? 'a\n\n  b'\n: 1\n", "\"a\\nb\": 1\n")]
    #[case::double_quoted_key_over_lines("? \"a\n\n  b\"\n: 1\n", "\"a\\nb\": 1\n")]
    #[case::plain_key_over_lines("? a\n  b\n: 1\n", "a b: 1\n")]
    fn explicit_entry_prints_implicit_where_the_key_allows_it(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_formats_to(input, expected);
        assert_comments_kept(input, &default_opts(), "default");
        assert_eq!(format_yaml(expected, &default_opts()), expected);
    }

    #[rstest]
    #[case::at_the_limit(1024, false)]
    #[case::over_the_limit(1025, true)]
    fn explicit_entry_keeps_its_question_mark_for_a_key_longer_than_an_implicit_key(
        #[case] key_len: usize,
        #[case] explicit: bool,
    ) {
        let input = format!("? {}\n: 1\n", "a".repeat(key_len));

        let output = format_yaml(&input, &default_opts());

        assert_eq!(output.starts_with("? "), explicit, "{output}");
        assert_comments_kept(&input, &default_opts(), "long key");
    }

    // A key longer than an implicit key prints with `?` anyway, so without a
    // value it prints `? key` alone.
    #[rstest]
    #[case::at_the_limit(1024, false)]
    #[case::over_the_limit(1025, true)]
    fn entry_without_a_value_prints_a_key_longer_than_an_implicit_key_alone(
        #[case] key_len: usize,
        #[case] explicit: bool,
    ) {
        let key = "a".repeat(key_len);
        let input = format!("? {key}\n:\n");
        let expected = if explicit {
            format!("? {key}\n")
        } else {
            format!("{key}:\n")
        };

        assert_eq!(format_yaml(&input, &default_opts()), expected);
        assert_comments_kept(&input, &default_opts(), "long key");
    }

    #[test]
    fn literal_key_is_indented_one_level_at_tab_width_four() {
        let opts = YamlFormatOptions {
            tab_width: 4,
            ..default_opts()
        };
        let input = "? |\n  x\n: v\n";
        assert_eq!(format_yaml(input, &opts), "? |\n    x\n: v\n");
        assert_comments_kept(input, &opts, "tab width four");
    }

    // The members of a set print as `? key`, as Prettier prints them.  An entry
    // keeps the form `key:` when it has a value, and before the empty key, whose
    // `:` the line above would take.
    #[rstest]
    #[case::set("!!set\n? a\n? b\n", "!!set\n? a\n? b\n")]
    #[case::set_written_with_colons("!!set\na:\nb:\n", "!!set\n? a\n? b\n")]
    #[case::set_with_colon_lines("!!set\n? a\n:\n? b\n", "!!set\n? a\n? b\n")]
    #[case::set_as_a_value("k: !!set\n  ? a\n  ? b\n", "k: !!set\n  ? a\n  ? b\n")]
    #[case::set_as_an_item("- !!set\n  ? a\n  ? b\n", "- !!set\n  ? a\n  ? b\n")]
    #[case::member_with_a_comment("!!set\n? a # c\n? b\n", "!!set\n? a # c\n? b\n")]
    #[case::flow_sequence_member("!!set\n? [x]\n? b\n", "!!set\n? [x]\n? b\n")]
    #[case::member_with_an_anchor_alone("!!set\n? &a\n? b\n", "!!set\n? &a\n? b\n")]
    #[case::member_with_a_tag_alone("!!set\n? a\n? !t\n", "!!set\n? a\n? !t\n")]
    #[case::member_before_the_empty_key("!!set\n? a\n?\n", "!!set\na:\n:\n")]
    #[case::empty_key_before_a_member("!!set\n?\n? b\n", "!!set\n:\n? b\n")]
    #[case::member_with_a_value("!!set\n? a\n: 1\n? b\n", "!!set\na: 1\n? b\n")]
    #[case::mapping_with_another_tag("!t\n? a\n? b\n", "!t\na:\nb:\n")]
    #[case::mapping_without_a_tag("? a\n? b\n", "a:\nb:\n")]
    fn set_member_keeps_its_question_mark(#[case] input: &str, #[case] expected: &str) {
        assert_formats_to(input, expected);
        assert_comments_kept(input, &default_opts(), "default");
        assert_eq!(format_yaml(expected, &default_opts()), expected);
    }

    /// Formatting `yaml` under every option set, and at tab width 4, keeps its
    /// data and each comment at its element, and the output is stable.
    fn assert_kept_under_every_option_set(yaml: &str) {
        let tab_width_four = YamlFormatOptions {
            tab_width: 4,
            ..default_opts()
        };
        for (name, opts) in option_sets()
            .into_iter()
            .chain([("tab width four", tab_width_four)])
        {
            let input = if opts.line_ending == LineEnding::Crlf {
                yaml.replace('\n', "\r\n")
            } else {
                yaml.to_string()
            };
            assert_comments_stay_at_their_elements(&input, &opts, name);
        }
    }

    // An entry without a value prints `? key` alone, with no `:` line, where its
    // key prints with `?` anyway, as Prettier prints it: YAML 1.2.2 section
    // 8.2.2 lets an explicit entry leave out its value, which is then null.
    #[rstest]
    #[case::block_sequence_keys("? - a\n:\n? - b\n", "? - a\n? - b\n")]
    #[case::literal_key("? |\n  t\n:\n", "? |\n  t\n")]
    #[case::folded_key("? >\n  t\n:\n", "? >\n  t\n")]
    #[case::block_mapping_key("? a: 1\n:\n", "? a: 1\n")]
    #[case::flow_sequence_key("? [a]\n", "? [a]\n")]
    #[case::flow_sequence_key_written_with_a_colon("[a]:\nb: 1\n", "? [a]\nb: 1\n")]
    #[case::flow_mapping_key_written_with_a_colon("{a: 1}:\n", "? { a: 1 }\n")]
    #[case::flow_key_with_a_comment("? [a] # c\n", "? [a] # c\n")]
    #[case::flow_key_with_a_comment_written_with_a_colon("[a]: # c\nb: 1\n", "? [a] # c\nb: 1\n")]
    #[case::scalar_key_with_a_comment("? a # c\nb: 1\n", "? a # c\nb: 1\n")]
    #[case::scalar_key_on_the_line_below_its_question_mark("?\n  a # c\n", "? a # c\n")]
    #[case::scalar_key_in_a_sequence_item("- ? a # c\n", "- ? a # c\n")]
    #[case::scalar_key_with_an_anchor("? &x a # c\n", "? &x a # c\n")]
    #[case::scalar_key_with_a_tag("? !t a # c\n", "? !t a # c\n")]
    #[case::scalar_key_below_the_anchor_of_its_mapping("&m\n? a # c\n", "&m\n? a # c\n")]
    #[case::scalar_key_in_a_mapping_key("? ? a # c\n: v\n", "? ? a # c\n: v\n")]
    #[case::scalar_key_after_an_entry_with_a_value("x: 1\n? a # c\n", "x: 1\n? a # c\n")]
    #[case::mapping_key_written_with_a_colon_without_a_value("? a: # c\n", "? a: # c\n")]
    #[case::empty_collection_key_below_the_anchor_of_its_mapping("&m\n? []\n:\n", "&m\n? []\n")]
    #[case::multibyte_key("? é # c\n", "? é # c\n")]
    #[case::key_after_a_line_of_multibyte_text("ééé: 1\n? é # c\n", "ééé: 1\n? é # c\n")]
    #[case::nested("k:\n  ? - a\n  :\n  z: 1\n", "k:\n  ? - a\n  z: 1\n")]
    #[case::in_a_sequence_item("- ? - a\n  :\n", "- ? - a\n")]
    #[case::before_a_key_of_an_anchor_alone("? - a\n:\n&x : y\n", "? - a\n&x : y\n")]
    #[case::before_a_key_of_a_tag_alone("? - a\n:\n!t : y\n", "? - a\n!t : y\n")]
    #[case::before_an_alias_key("x: &a 1\n? - a\n:\n*a : y\n", "x: &a 1\n? - a\n*a : y\n")]
    #[case::block_scalar_key_before_a_key_of_an_anchor_alone(
        "? |\n  t\n:\n&x : y\n",
        "? |\n  t\n&x : y\n"
    )]
    #[case::flow_key_before_a_key_of_an_anchor_alone("? [a]\n&x : y\n", "? [a]\n&x : y\n")]
    #[case::comment_line_below_the_colon("? - a\n:\n# c\n? - b\n", "? - a\n# c\n? - b\n")]
    #[case::indented_comment_line_below_the_colon(
        "? - a\n:\n  # c\n? - b\n",
        "? - a\n# c\n? - b\n"
    )]
    #[case::comment_between_blank_lines("? - a\n:\n\n# c\n\n? - b\n", "? - a\n\n# c\n\n? - b\n")]
    #[case::comment_after_the_last_entry("? - a\n:\n# c\n", "? - a\n# c\n")]
    #[case::comment_after_the_last_entry_of_a_nested_mapping(
        "k:\n  ? - a\n  :\n  # c\nz: 1\n",
        "k:\n  ? - a\n# c\nz: 1\n"
    )]
    fn entry_without_a_value_prints_its_key_alone(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_kept_under_every_option_set(input);
    }

    // A plain scalar key without a comment prints as `key:`, as Prettier prints
    // it, and so does a key written with `:`, also where a `?` in a comment or
    // in the value before ends the text before it.
    #[rstest]
    #[case::scalar_key("? a\n? b\n", "a:\nb:\n")]
    #[case::scalar_key_with_a_comment_written_with_a_colon("a: # c\n", "a: # c\n")]
    #[case::question_mark_at_the_end_of_a_comment("# why?\na: # c\n", "# why?\na: # c\n")]
    #[case::question_mark_at_the_end_of_a_value("k: foo?\na: # c\n", "k: foo?\na: # c\n")]
    #[case::multibyte_key("é: # c\n", "é: # c\n")]
    // The `?` before the key is the one of the outer entry, whose key is the
    // mapping that holds this key.
    #[case::first_key_of_a_mapping_key("? a: # c\n: v\n", "? a: # c\n: v\n")]
    #[case::first_key_of_a_set_member("!!set\n? a: # c\n", "!!set\n? a: # c\n")]
    #[case::first_key_of_a_mapping_key_in_a_sequence_item(
        "- ? a: # c\n  : v\n",
        "- ? a: # c\n  : v\n"
    )]
    #[case::question_mark_as_the_last_line_of_a_literal(
        "k: |\n  ?\na: # c\n",
        "k: |\n  ?\na: # c\n"
    )]
    #[case::question_mark_after_a_dash_in_a_literal(
        "k: |\n  - ?\na: # c\n",
        "k: |\n  - ?\na: # c\n"
    )]
    #[case::question_mark_as_a_line_of_a_plain_scalar(
        "k: foo\n  ?\na: # c\n",
        "k: foo ?\na: # c\n"
    )]
    #[case::question_mark_after_a_dash_in_a_plain_scalar(
        "k: foo\n  - ?\na: # c\n",
        "k: foo - ?\na: # c\n"
    )]
    #[case::question_mark_in_a_literal_of_a_nested_mapping(
        "k:\n  j: |\n    ?\na: # c\n",
        "k:\n  j: |\n    ?\na: # c\n"
    )]
    fn key_that_needs_no_question_mark_prints_with_a_colon(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_kept_under_every_option_set(input);
    }

    // An entry without a value keeps its `:` line where the key alone would
    // not load the same, or where the value prints something.
    #[rstest]
    // An empty next key starts with `:`, which below `? - a` would be read as
    // its value.  Prettier prints `: : x`, which loads to other data.
    #[case::before_an_empty_key("? - a\n:\n: x\n")]
    #[case::value_with_an_anchor("? - a\n: &v\n")]
    #[case::value_with_a_tag("? - a\n: !!null\n")]
    // Every blank line after the text of a `|+` scalar belongs to it.
    #[case::keep_literal_key_before_a_blank_line("? |+\n  t\n:\n\nb:\n")]
    #[case::keep_folded_key_before_a_blank_line("? >+\n  t\n:\n\nb:\n")]
    #[case::keep_literal_key_before_a_blank_and_a_comment_line("? |+\n  t\n:\n\n# c\nb:\n")]
    #[case::keep_literal_key_at_the_end("? |+\n  t\n:\n")]
    #[case::keep_literal_key_with_a_blank_line_at_the_end("? |+\n  t\n\n:\n")]
    #[case::keep_literal_as_the_last_item_of_a_sequence_key("? - |+\n    t\n:\n\nb: 1\n")]
    #[case::keep_literal_as_the_last_value_of_a_mapping_key("? k: |+\n    t\n:\n\nb: 1\n")]
    #[case::keep_literal_in_a_set("!!set\n? |+\n  t\n:\n\n? b\n")]
    fn entry_without_a_value_keeps_its_colon_line(#[case] input: &str) {
        assert_eq!(format_yaml(input, &default_opts()), input);
        assert_kept_under_every_option_set(input);
    }

    // The block collection value of an explicit entry starts on the `:` line,
    // as Prettier prints it and as the key starts on the `?` line (YAML 1.2.2
    // section 8.2.1, compact collections).
    #[rstest]
    #[case::sequence_written_below_the_colon("? - a\n:\n  - b\n", "? - a\n: - b\n")]
    #[case::sequence_written_on_the_colon_line("? - a\n: - b\n", "? - a\n: - b\n")]
    #[case::sequence_of_two_items("? - a\n: - b\n  - c\n", "? - a\n: - b\n  - c\n")]
    #[case::mapping("? - a\n:\n  x: 1\n  y: 2\n", "? - a\n: x: 1\n  y: 2\n")]
    #[case::first_key_a_flow_collection("? - a\n: [x]: 1\n  y: 2\n", "? - a\n: [x]: 1\n  y: 2\n")]
    #[case::first_key_with_an_anchor("? - a\n: &k x: 1\n  y: 2\n", "? - a\n: &k x: 1\n  y: 2\n")]
    #[case::first_key_empty("? - a\n:\n  : 1\n  y: 2\n", "? - a\n: : 1\n  y: 2\n")]
    #[case::first_key_explicit(
        "? - a\n: ? - x\n    - y\n  : 1\n",
        "? - a\n: ? - x\n    - y\n  : 1\n"
    )]
    #[case::first_item_a_sequence("? - a\n: - - b\n    - c\n", "? - a\n: - - b\n    - c\n")]
    #[case::first_key_an_alias(
        "z: &a k\n? - a\n: *a : 1\n  y: 2\n",
        "z: &a k\n? - a\n: *a : 1\n  y: 2\n"
    )]
    #[case::first_key_with_a_tag("? - a\n: !t x: 1\n", "? - a\n: !t x: 1\n")]
    #[case::first_key_quoted("? - a\n: \"x\": 1\n  y: 2\n", "? - a\n: \"x\": 1\n  y: 2\n")]
    #[case::first_value_a_block_scalar(
        "? - a\n: x: |\n    t\n  y: 2\n",
        "? - a\n: x: |\n    t\n  y: 2\n"
    )]
    #[case::first_value_a_literal_with_an_indentation_indicator(
        "? - a\n: k: |2\n     lead\n",
        "? - a\n: k: |2\n     lead\n"
    )]
    #[case::first_item_a_literal_with_an_indentation_indicator(
        "? - a\n: - |2\n     lead\n",
        "? - a\n: - |2\n     lead\n"
    )]
    #[case::first_value_a_folded_with_a_more_indented_line(
        "? - a\n: k: >\n    x\n      more\n    y\n",
        "? - a\n: k: >\n    x\n      more\n    y\n"
    )]
    #[case::first_value_a_keep_literal("? - a\n: k: |+\n    t\n\n", "? - a\n: k: |+\n    t\n\n")]
    #[case::first_item_a_keep_literal("? - a\n: - |+\n    t\n\n", "? - a\n: - |+\n    t\n\n")]
    #[case::after_a_block_scalar_key("? |\n  k\n:\n  x: 1\n", "? |\n  k\n: x: 1\n")]
    #[case::nested_in_a_mapping("k:\n  ? - a\n  :\n    - b\n", "k:\n  ? - a\n  : - b\n")]
    #[case::in_a_sequence_item("- ? - a\n  :\n    x: 1\n", "- ? - a\n  : x: 1\n")]
    #[case::comment_after_an_item("? - a\n:\n  - b # c\n", "? - a\n: - b # c\n")]
    fn block_collection_value_of_an_explicit_entry_starts_on_the_colon_line(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_kept_under_every_option_set(input);
    }

    // The value keeps the line below the `:` where its properties or a comment
    // need the `:` line: Prettier keeps the properties there too, and the
    // first comment after the `:` or above the first entry.
    #[rstest]
    #[case::anchor_written_below_the_colon("? - a\n:\n  &x\n  b: 1\n", "? - a\n: &x\n  b: 1\n")]
    #[case::tag("? - a\n: !t\n  - b\n", "? - a\n: !t\n  - b\n")]
    #[case::tag_and_anchor("? - a\n: !t &x\n  b: 1\n", "? - a\n: !t &x\n  b: 1\n")]
    #[case::set("? - a\n: !!set\n  ? x\n", "? - a\n: !!set\n  ? x\n")]
    #[case::comment_after_the_colon("? - a\n: # c\n  b: 1\n", "? - a\n: # c\n  b: 1\n")]
    #[case::comment_above_the_first_entry("? - a\n:\n  # c\n  b: 1\n", "? - a\n: # c\n  b: 1\n")]
    fn block_collection_value_of_an_explicit_entry_keeps_its_line_below_the_colon(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_kept_under_every_option_set(input);
    }

    /// Formatting `yaml` at `print_width` under every option set, and at tab
    /// width 4, keeps its data and each comment at its element, and the
    /// output is stable.
    fn assert_kept_under_every_option_set_at_width(yaml: &str, print_width: usize) {
        let tab_width_four = YamlFormatOptions {
            tab_width: 4,
            ..default_opts()
        };
        for (name, opts) in option_sets()
            .into_iter()
            .chain([("tab width four", tab_width_four)])
        {
            let opts = YamlFormatOptions {
                print_width,
                ..opts
            };
            let input = if opts.line_ending == LineEnding::Crlf {
                yaml.replace('\n', "\r\n")
            } else {
                yaml.to_string()
            };
            assert_comments_stay_at_their_elements(&input, &opts, name);
        }
    }

    fn width(print_width: usize) -> YamlFormatOptions {
        YamlFormatOptions {
            print_width,
            ..default_opts()
        }
    }

    // The properties of a block collection value and the header line of a
    // block scalar print on the key's line while they fit on it, and on the
    // line below, one level in, once they do not, as Prettier prints them
    // (YAML 1.2.2 sections 6.9 and 8.1.1: the properties and the header may
    // stand on a line of their own).  The content of a block scalar keeps its
    // column, so an indentation digit keeps its meaning.  `fits` is the
    // narrowest width at which the line of the key holds them.
    #[rstest]
    #[case::tag("k: !t\n  a: b\n", "k:\n  !t\n  a: b\n", 5)]
    #[case::anchor("k: &x\n  a: b\n", "k:\n  &x\n  a: b\n", 5)]
    #[case::tag_and_anchor("k: !t &x\n  a: b\n", "k:\n  !t &x\n  a: b\n", 8)]
    #[case::anchor_and_tag("k: &x !t\n  a: b\n", "k:\n  &x !t\n  a: b\n", 8)]
    #[case::block_sequence("k: !t\n  - a\n", "k:\n  !t\n  - a\n", 5)]
    #[case::first_key_a_flow_collection(
        "key_k: !t\n  ? [a]\n  : b\n",
        "key_k:\n  !t\n  ? [a]\n  : b\n",
        9
    )]
    #[case::literal("k: |\n  text\n", "k:\n  |\n  text\n", 4)]
    #[case::literal_with_an_indentation_digit("k: |2\n   text\n", "k:\n  |2\n   text\n", 5)]
    #[case::folded_strip("k: >-\n  text\n", "k:\n  >-\n  text\n", 5)]
    #[case::literal_keep("k: |+\n  text\n\n", "k:\n  |+\n  text\n\n", 5)]
    #[case::tagged_literal("k: !t |\n  text\n", "k:\n  !t |\n  text\n", 7)]
    #[case::nested_under_a_key("o:\n  k: !t\n    a: b\n", "o:\n  k:\n    !t\n    a: b\n", 7)]
    #[case::literal_nested_under_a_key("o:\n  k: |\n    t\n", "o:\n  k:\n    |\n    t\n", 6)]
    #[case::in_a_sequence_item("- k: !t\n    a: b\n", "- k:\n    !t\n    a: b\n", 7)]
    #[case::literal_in_a_sequence_item("- k: |2\n     t\n", "- k:\n    |2\n     t\n", 7)]
    #[case::after_a_flow_collection_key("[a]: !t\n  b: c\n", "[a]:\n  !t\n  b: c\n", 7)]
    #[case::literal_after_a_flow_collection_key("[a]: |\n  t\n", "[a]:\n  |\n  t\n", 6)]
    #[case::comment_after_the_properties("k: !t # c\n  a: b\n", "k: # c\n  !t\n  a: b\n", 5)]
    #[case::comment_on_the_header_line("k: | # c\n  t\n", "k:\n  | # c\n  t\n", 4)]
    fn properties_and_block_scalar_header_move_below_a_key_that_leaves_them_no_room(
        #[case] flat: &str,
        #[case] broken: &str,
        #[case] fits: usize,
    ) {
        assert_eq!(format_yaml(flat, &width(fits)), flat);
        assert_eq!(format_yaml(flat, &width(fits - 1)), broken);
        assert_eq!(format_yaml(broken, &width(fits)), flat);
        for print_width in [fits - 1, fits, fits + 1] {
            assert_kept_under_every_option_set_at_width(flat, print_width);
        }
    }

    // The forms of the plan's criteria, with keys as long as a line.
    #[test]
    fn properties_and_header_move_below_a_key_as_long_as_the_line() {
        let key = "description_of_the_service_for_the_operations_team_and_for_the_end_users_xyz";
        let long = "description_of_the_service_for_the_operations_team_and_for_the_end_users_of_it";
        let flow_key =
            "[alpha_service_name, beta_service_name, gamma_service_name, delta_servic_xy]";
        for (input, expected) in [
            (
                format!("{key}: !long_tag\n  a: b\n"),
                format!("{key}:\n  !long_tag\n  a: b\n"),
            ),
            (
                format!("{long}: |\n  text\n"),
                format!("{long}:\n  |\n  text\n"),
            ),
            (
                format!("{flow_key}: !long_tag\n  a: b\n"),
                format!("{flow_key}:\n  !long_tag\n  a: b\n"),
            ),
            // Ours: docs section "Comment after properties that move below
            // the key".
            (
                format!("{key}: !long_tag # c\n  a: b\n"),
                format!("{key}: # c\n  !long_tag\n  a: b\n"),
            ),
        ] {
            assert_eq!(format_yaml(&input, &default_opts()), expected);
            assert_kept_under_every_option_set(&input);
        }
    }

    // A scalar that is no block scalar keeps its tag on the key's line, also
    // where the line is too long, and so does a tag with no value.
    #[rstest]
    #[case::tag_of_a_plain_scalar("k: !long_tag value\n")]
    #[case::tag_with_no_value("k: !long_tag\n")]
    #[case::tag_of_a_quoted_scalar("k: !long_tag \"value\"\n")]
    fn tag_of_a_scalar_that_is_no_block_scalar_stays_on_the_key_line(#[case] input: &str) {
        assert_eq!(format_yaml(input, &width(8)), input);
        assert_kept_under_every_option_set_at_width(input, 8);
    }

    // Below the key, the properties stay with the value: the first entry of the
    // value, its properties and its special forms read back as they were.  A
    // blank line in the value or in a block scalar stays.
    #[rstest]
    #[case::first_key_with_a_tag("k: {props}\n  !u a: b\n")]
    #[case::first_key_with_an_anchor("k: {props}\n  &y a: b\n")]
    #[case::first_item_with_a_tag("k: {props}\n  - !u x\n")]
    #[case::first_key_explicit("k: {props}\n  ? a\n  : b\n")]
    #[case::first_key_a_flow_collection("k: {props}\n  [a]: b\n")]
    #[case::comment_line_above_the_first_entry("k: {props}\n  # c\n  a: b\n")]
    #[case::blank_line_above_the_first_entry("k: {props}\n\n  a: b\n")]
    #[case::alias_after_the_value("k: {props}\n  a: b\nr: *x\n")]
    #[case::block_scalar_with_a_leading_empty_line("k: {props} |\n\n  text\n")]
    #[case::keep_literal_at_the_end("k: {props} |+\n  t\n\n")]
    #[case::keep_folded_at_the_end("k: {props} >+\n  t\n\n\n")]
    #[case::folded_with_a_more_indented_line("k: {props} >\n  t\n    more\n  u\n")]
    fn properties_below_the_key_stay_with_their_value(#[case] input: &str) {
        for props in ["!t", "&x", "!t &x"] {
            let input = input.replace("{props}", props);
            let broken = format_yaml(&input, &width(3));
            assert!(
                broken.starts_with("k:\n"),
                "the properties move below the key: {broken:?}"
            );
            assert_kept_under_every_option_set_at_width(&input, 3);
        }
    }

    // A block scalar without properties, with a blank line or kept line
    // breaks, keeps its value once its header moves below the key.
    #[rstest]
    #[case::leading_empty_line("k: |\n\n  text\n")]
    #[case::keep_literal_at_the_end("k: |+\n  t\n\n")]
    #[case::keep_folded_at_the_end("k: >+\n  t\n\n\n")]
    fn block_scalar_below_the_key_keeps_its_value(#[case] input: &str) {
        assert!(format_yaml(input, &width(3)).starts_with("k:\n  "));
        assert_kept_under_every_option_set_at_width(input, 3);
    }

    // An indentless sequence keeps its items in the key's column when its
    // properties move below the key.
    #[test]
    fn properties_of_an_indentless_sequence_move_below_the_key() {
        let opts = YamlFormatOptions {
            format_indent_sequences: false,
            print_width: 4,
            ..default_opts()
        };
        assert_eq!(format_yaml("k: !t\n- a\n", &opts), "k:\n  !t\n- a\n");
        assert_comments_stay_at_their_elements("k: !t\n- a\n", &opts, "indentless");
    }

    /// Formatting `yaml` under every option set, and at tab width 4, keeps its
    /// data and each comment at its entry: at the key or at the value of the
    /// same entry (see `assert_comments_kept`).  A comment of a key that moves
    /// to the header line of a block scalar value reads back as the value's.
    fn assert_kept_at_their_entries_under_every_option_set(yaml: &str) {
        fn at_entries(attachment: &str) -> String {
            attachment
                .replace("k above", "e above")
                .replace("v above", "e above")
        }
        let tab_width_four = YamlFormatOptions {
            tab_width: 4,
            ..default_opts()
        };
        for (name, opts) in option_sets()
            .into_iter()
            .chain([("tab width four", tab_width_four)])
        {
            let input = if opts.line_ending == LineEnding::Crlf {
                yaml.replace('\n', "\r\n")
            } else {
                yaml.to_string()
            };
            assert_comments_kept(&input, &opts, name);
            let output = format_yaml(&input, &opts);
            let limit = opts.max_nesting_depth;
            assert_eq!(
                at_entries(&comment_attachment(&output, limit)),
                at_entries(&comment_attachment(&input, limit)),
                "{name}: a comment left its entry: input {input:?}, output {output:?}"
            );
        }
    }

    // A comment after a key stays on the key's line, and properties written
    // below it stay there, as Prettier keeps them; properties written on the
    // key's line stay there too.  A flow-collection key keeps its form without
    // `?` in both.
    #[rstest]
    #[case::tag_below_the_comment("k: # c\n  !t\n")]
    #[case::anchor_below_the_comment("k: # c\n  &a\nb: 1\n")]
    #[case::anchor_and_tag_below_the_comment("k: # c\n  &a !t\n")]
    #[case::tag_and_anchor_below_the_comment("k: # c\n  !t &a\n")]
    #[case::tag_of_an_empty_quoted_scalar_below_the_comment("k: # c\n  !t \"\"\n")]
    #[case::tag_below_the_comment_before_a_key("k: # c\n  !t\nb: 1\n")]
    #[case::tag_on_the_key_line("k: !t # c\n")]
    #[case::anchor_on_the_key_line("k: &a # c\nb: 1\n")]
    #[case::tag_below_the_comment_of_a_flow_key("[a]: # c\n  !t\n")]
    #[case::tag_on_the_line_of_a_flow_key("[a]: !t # c\n")]
    #[case::anchor_on_the_line_of_a_flow_key("[a]: &x # c\nb: 1\n")]
    #[case::anchor_on_the_line_of_a_flow_mapping_key("{ a: b }: &x # c\n")]
    #[case::tag_on_the_line_of_a_flow_key_in_a_sequence_item("- [a]: !t # c\n")]
    #[case::nested("o:\n  k: # c\n    !t\n")]
    #[case::in_a_sequence_item("- k: # c\n    &a\n")]
    fn properties_below_a_comment_after_a_key_stay_below_it(#[case] input: &str) {
        assert_eq!(format_yaml(input, &default_opts()), input);
        assert_kept_under_every_option_set(input);
    }

    // A flow-collection key that does not fit on the line breaks with `?`;
    // its comment follows its closing bracket, once, and the properties alone
    // print on the `:` line, wherever they were written.
    #[rstest]
    #[case::tag_on_the_key_line("{key}: !t # c\n", "{broken} # c\n: !t\n")]
    #[case::anchor_on_the_key_line("{key}: &x # c\nb: 1\n", "{broken} # c\n: &x\nb: 1\n")]
    #[case::tag_below_the_comment("? {key} # c\n: !t\n", "{broken} # c\n: !t\n")]
    fn comment_of_a_broken_flow_key_before_properties_alone_follows_its_bracket(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let (key, broken) = long_flow_key("");
        let input = input.replace("{key}", &key);
        let output = format_yaml(&input, &default_opts());
        assert_eq!(output, expected.replace("{broken}", &broken));
        assert_eq!(output.matches("# c").count(), 1);
        assert_kept_under_every_option_set(&input);
    }

    // An entry written with `?` whose value is only properties prints them
    // below the key's comment, as Prettier prints them, and a flow-collection
    // key prints without `?` there.  Written as a flow mapping key without
    // spaces, the key prints with them.
    #[rstest]
    #[case::scalar_key("? k # c\n: !t\n", "k: # c\n  !t\n")]
    #[case::flow_key("? [a] # c\n: !t\n", "[a]: # c\n  !t\n")]
    #[case::flow_mapping_key_with_properties_on_its_line("{a: b}: &x # c\n", "{ a: b }: &x # c\n")]
    fn properties_alone_after_a_key_with_a_comment_print_as_prettier_prints_them(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_kept_under_every_option_set(input);
    }

    // Properties written on both lines, or a removed tag, load the same.
    #[rstest]
    #[case::tag_on_the_key_line_and_anchor_below("k: !t # c\n  &a\n")]
    #[case::anchor_on_the_key_line_and_tag_below("k: &a # c\n  !t\n")]
    #[case::redundant_tag_below_the_comment("k: # c\n  !!str\n")]
    #[case::anchor_and_redundant_tag_below_the_comment("k: # c\n  &a !!str\n")]
    #[case::redundant_tag_of_an_empty_quoted_scalar("k: # c\n  !!str ''\n")]
    #[case::redundant_null_tag_below_the_comment("k: # c\n  !!null\n")]
    #[case::anchor_and_redundant_null_tag_below_the_comment("k: # c\n  &a !!null\n")]
    fn properties_below_a_comment_after_a_key_keep_their_data(#[case] input: &str) {
        assert_kept_under_every_option_set(input);
        for format_remove_redundant_tags in [false, true] {
            let opts = YamlFormatOptions {
                format_remove_redundant_tags,
                ..default_opts()
            };
            assert_comments_stay_at_their_elements(input, &opts, "remove redundant tags");
        }
    }

    // The comment of a flow-collection key goes to the header line of a block
    // scalar value, which has no comment of its own, and the key prints
    // without `?`, as Prettier prints it and as after any other key.
    #[rstest]
    #[case::written_with_a_question_mark("? [a] # c\n: |\n  t\n", "[a]: | # c\n  t\n")]
    #[case::written_without_a_question_mark("[a]: # c\n  |\n  t\n", "[a]: | # c\n  t\n")]
    #[case::flow_mapping_key("{a: b}: # c\n  |\n  t\n", "{ a: b }: | # c\n  t\n")]
    #[case::literal_with_an_indentation_digit_and_strip(
        "[a]: # c\n  |2-\n   t\n",
        "[a]: |2- # c\n   t\n"
    )]
    #[case::folded_keep("[a]: # c\n  >+\n  t\n\n", "[a]: >+ # c\n  t\n\n")]
    #[case::block_scalar_with_a_tag("[a]: # c\n  !t |\n  t\n", "[a]: !t | # c\n  t\n")]
    #[case::key_with_an_anchor("&x [a]: # c\n  |\n  t\n", "&x [a]: | # c\n  t\n")]
    #[case::nested("o:\n  [a]: # c\n    |\n    t\n", "o:\n  [a]: | # c\n    t\n")]
    fn comment_of_a_flow_key_goes_to_the_header_line_of_a_block_scalar(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_kept_at_their_entries_under_every_option_set(input);
    }

    // A flow-collection key with a comment inside it keeps `?`: a key on
    // several lines cannot be implicit.
    #[test]
    fn flow_key_with_a_comment_inside_keeps_its_question_mark_before_a_block_scalar() {
        let input = "? [a, # x\n  b] # c\n: |\n  t\n";
        let output = format_yaml(input, &default_opts());
        assert!(output.starts_with("? ["), "{output:?}");
        assert_kept_at_their_entries_under_every_option_set(input);
    }

    // A block scalar whose header has a comment of its own keeps it, and the
    // key keeps `?` and its comment (ours: docs section "Comment of a
    // flow-collection key before a block scalar with a comment").
    #[test]
    fn flow_key_keeps_its_question_mark_before_a_block_scalar_with_a_comment() {
        let input = "? [a] # c\n: | # d\n  t\n";
        assert_eq!(format_yaml(input, &default_opts()), input);
        assert_kept_under_every_option_set(input);
    }

    // A flow-collection key that does not fit on the line breaks with `?`, and
    // the comment that the header line takes in the form without `?` follows
    // its closing bracket, once.
    #[rstest]
    #[case::written_with_a_question_mark("? {key} # c\n: |\n  t\n")]
    #[case::written_without_a_question_mark("{key}: # c\n  |\n  t\n")]
    fn comment_of_a_broken_flow_key_before_a_block_scalar_follows_its_bracket(#[case] input: &str) {
        let (key, broken) = long_flow_key("");
        let input = input.replace("{key}", &key);
        let output = format_yaml(&input, &default_opts());
        assert_eq!(output, format!("{broken} # c\n: |\n  t\n"));
        assert_eq!(output.matches("# c").count(), 1);
        assert_kept_under_every_option_set(&input);
    }

    /// A flow sequence key longer than the line, and its broken form at
    /// `indent` spaces.
    fn long_flow_key(indent: &str) -> (String, String) {
        let names = [
            "alpha_service_name",
            "beta_service_name",
            "gamma_service_name",
            "delta_service_name",
            "epsilon",
        ];
        let broken: String = names
            .iter()
            .flat_map(|name| [indent, "    ", name, ",\n"])
            .collect();
        (
            format!("[{}]", names.join(", ")),
            format!("{indent}? [\n{broken}{indent}  ]"),
        )
    }

    // A flow-collection key that breaks prints with `?`, and its block
    // collection value starts on the `:` line as after any explicit key, where
    // nothing needs that line.
    #[rstest]
    #[case::mapping_value("? {key}\n: x: 1\n  y: 2\n", "{broken}\n: x: 1\n  y: 2\n")]
    #[case::sequence_value("? {key}\n:\n  - b\n  - c\n", "{broken}\n: - b\n  - c\n")]
    #[case::written_without_a_question_mark("{key}:\n  - b\n", "{broken}\n: - b\n")]
    #[case::literal_with_an_indentation_indicator(
        "? {key}\n: x: |2\n     lead\n",
        "{broken}\n: x: |2\n     lead\n"
    )]
    #[case::value_with_an_anchor("? {key}\n: &x\n  y: 1\n", "{broken}\n: &x\n  y: 1\n")]
    // The comment of the key's line prints after `]`, not on the `:` line.
    #[case::comment_after_the_key("? {key} # c\n: x: 1\n", "{broken} # c\n: x: 1\n")]
    #[case::comment_after_the_colon_of_the_key_without_a_question_mark(
        "{key}: # c\n  x: 1\n",
        "{broken} # c\n: x: 1\n"
    )]
    #[case::comment_after_the_colon("? {key}\n: # c\n  x: 1\n", "{broken}\n:\n  # c\n  x: 1\n")]
    #[case::comment_above_the_first_entry(
        "? {key}\n:\n  # c\n  - b\n",
        "{broken}\n:\n  # c\n  - b\n"
    )]
    fn block_collection_value_of_a_broken_flow_key_starts_on_the_colon_line(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let (key, broken) = long_flow_key("");
        let input = input.replace("{key}", &key);
        let expected = expected.replace("{broken}", &broken);
        assert_eq!(format_yaml(&input, &default_opts()), expected);
        assert_kept_under_every_option_set(&input);
    }

    #[test]
    fn block_collection_value_of_a_nested_broken_flow_key_starts_on_the_colon_line() {
        let (key, broken) = long_flow_key("  ");
        let input = format!("k:\n  ? {key}\n  : x: 1\n");
        assert_eq!(
            format_yaml(&input, &default_opts()),
            format!("k:\n{broken}\n  : x: 1\n")
        );
        assert_kept_under_every_option_set(&input);
    }

    // An indentless sequence after a flow-collection key prints its items in the
    // key's column, so it keeps its `:` line once the key breaks.  After any
    // other explicit key it starts on the `:` line.
    #[test]
    fn indentless_sequence_value_of_a_flow_key_keeps_its_colon_line() {
        let opts = YamlFormatOptions {
            format_indent_sequences: false,
            ..default_opts()
        };
        let (key, broken) = long_flow_key("");
        for (input, expected) in [
            ("[a]:\n- b\n".to_string(), "[a]:\n- b\n".to_string()),
            (
                format!("{key}:\n- b\n- c\n"),
                format!("{broken}\n:\n- b\n- c\n"),
            ),
            (
                "? - a\n:\n- b\n- c\n".to_string(),
                "? - a\n: - b\n  - c\n".to_string(),
            ),
        ] {
            assert_eq!(format_yaml(&input, &opts), expected);
            assert_comments_stay_at_their_elements(&input, &opts, "indentless");
        }
    }

    // A code action prints a subtree with `format_subtree`; its explicit
    // entries start their values on the `:` line as well.
    #[test]
    fn subtree_with_an_explicit_entry_starts_its_value_on_the_colon_line() {
        let source = "k:\n  ? - a\n  :\n    - b\n";
        let root = parse_root(source);
        let Node::Mapping { entries, .. } = &root else {
            panic!("the root is a mapping");
        };
        let [(_, value)] = entries.as_slice() else {
            panic!("one entry");
        };
        let subtree = format_subtree(value, source, Directives::NONE, &default_opts(), 2);
        assert_eq!(subtree, "? - a\n  : - b");
        let output = format!("k:\n  {subtree}\n");
        let limit = default_opts().max_nesting_depth;
        assert_eq!(
            data_signature_within(&output, limit),
            data_signature_within(source, limit)
        );
    }

    // A member whose key is an anchor or tag alone keeps the form `&a :` when
    // it has a comment: on a `?` line the comment would leave the entry.
    #[rstest]
    #[case::anchor_alone("!!set\n&a : # c\n? b\n", "!!set\n&a : # c\n? b\n")]
    #[case::tag_alone_as_the_last_member("!!set\n? a\n!t : # c\n", "!!set\n? a\n!t : # c\n")]
    #[case::in_a_set_that_is_a_value(
        "k: !!set\n  &a : # c\n  b:\n",
        "k: !!set\n  &a : # c\n  ? b\n"
    )]
    fn set_member_without_key_text_keeps_its_comment_on_its_line(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_comments_stay_at_their_elements(input, &default_opts(), "default");
        assert_eq!(format_yaml(expected, &default_opts()), expected);
    }

    #[test]
    fn comment_of_a_set_member_without_key_text_stays_inactive() {
        let input = "!!set\n&a : # rlsp-yaml-disable-next-line\nb:\n";
        let output = format_yaml(input, &default_opts());
        assert_eq!(output, "!!set\n&a : # rlsp-yaml-disable-next-line\n? b\n");
        let suppression = crate::validation::suppression::build_suppression_map(&output);
        assert!((0..3).all(|line| !suppression.is_suppressed(line, "any")));
    }

    #[test]
    fn flow_set_printed_in_block_style_has_question_mark_members() {
        let opts = YamlFormatOptions {
            format_enforce_block_style: true,
            ..default_opts()
        };
        let input = "!!set {a, b}\n";
        assert_eq!(format_yaml(input, &opts), "!!set\n? a\n? b\n");
        assert_comments_kept(input, &opts, "enforce block style");
    }

    // Three rules of the formatter protected against parser defects that are
    // fixed.  The form Prettier prints for each such value loads to the data of
    // the input, so the formatter can print it too.
    #[rstest]
    #[case::colon_first_in_a_flow_sequence("[:x]\n", "[:x]\n")]
    #[case::colon_first_as_a_flow_mapping_value("{a: :x}\n", "{ a: :x }\n")]
    #[case::colon_first_after_the_empty_key("{ : :c }\n", "{ : :c }\n")]
    #[case::colon_first_as_a_flow_mapping_key("{:x: 1}\n", "{ :x: 1 }\n")]
    #[case::line_of_spaces_in_a_literal("a: |\n  x\n    \n  y\n", "a: |\n  x\n    \n  y\n")]
    #[case::line_of_spaces_in_a_folded("a: >\n  x\n    \n  y\n", "a: >\n  x\n    \n  y\n")]
    #[case::line_of_spaces_in_a_nested_literal(
        "- a: |\n    x\n       \n    y\n",
        "- a: |\n    x\n       \n    y\n"
    )]
    #[case::line_of_spaces_first("a: |2\n    \n  x\n", "a: |2\n    \n  x\n")]
    #[case::tab_line_first("a: |\n  \t\n  x\n", "a: |\n  \t\n  x\n")]
    #[case::tab_line_alone("a: |\n  \t\n", "a: |\n  \t\n")]
    fn form_prettier_prints_for_a_guarded_value_loads_to_the_same_data(
        #[case] input: &str,
        #[case] prettier_form: &str,
    ) {
        let limit = default_opts().max_nesting_depth;
        assert_eq!(
            data_signature_within(prettier_form, limit),
            data_signature_within(input, limit)
        );
    }

    // A plain scalar that starts with `:` stays plain in a flow collection, as
    // Prettier prints it.
    #[rstest]
    #[case::item("[:x]\n", "[:x]\n")]
    #[case::value("{ a: :x }\n", "{ a: :x }\n")]
    #[case::key("{ :x: 1 }\n", "{ :x: 1 }\n")]
    #[case::pair_in_a_sequence("[ :x: :y ]\n", "[:x: :y]\n")]
    #[case::value_of_the_empty_key("{ : :c }\n", "{ : :c }\n")]
    #[case::pair_with_the_empty_key("[ : :c ]\n", "[: :c]\n")]
    #[case::explicit_key("{ ? :x }\n", "{ :x }\n")]
    #[case::with_properties("[ !!str :x, &a :y, *a ]\n", "[!!str :x, &a :y, *a]\n")]
    #[case::with_a_comment("[ :x # c\n]\n", "[\n  :x, # c\n]\n")]
    #[case::value_below_a_quoted_key("[\"a\":\n  :b]\n", "[{ \"a\": :b }]\n")]
    #[case::value_below_a_collection_key("[[x]:\n  :b]\n", "[{ [x]: :b }]\n")]
    #[case::block_value("a: :x\n", "a: :x\n")]
    fn plain_scalar_that_starts_with_a_colon_stays_plain(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_comments_kept(input, &default_opts(), "default");
    }

    // A value that ends in `:` keeps its quotes in a flow collection: plain, it
    // would be the key of a pair.
    #[rstest]
    #[case::colon_alone("[\":\"]\n")]
    #[case::two_colons("[\"::\"]\n")]
    #[case::colon_at_both_ends("[\":x:\"]\n")]
    #[case::as_a_mapping_value("{ a: \":x:\" }\n")]
    fn value_that_ends_in_a_colon_keeps_its_quotes_in_a_flow_collection(#[case] input: &str) {
        assert_eq!(format_yaml(input, &default_opts()), input);
        assert_comments_kept(input, &default_opts(), "default");
    }

    #[test]
    fn colon_first_item_starts_a_line_of_a_broken_flow_sequence() {
        let opts = YamlFormatOptions {
            print_width: 12,
            ..default_opts()
        };
        let input = "[aaaaaa, :bbbbbb, :cccccc]\n";

        let output = format_yaml(input, &opts);

        assert!(output.lines().any(|line| line == "  :bbbbbb,"), "{output}");
        assert_comments_kept(input, &opts, "narrow");
    }

    // A line of a block scalar that holds only white space is content where it
    // is longer than the indentation: the scalar stays a block scalar, and the
    // line keeps its spaces and tabs.
    #[rstest]
    #[case::spaces_inside("a: |\n  x\n    \n  y\n", "a: |\n  x\n    \n  y\n")]
    #[case::spaces_at_the_end("a: |\n  x\n    \n", "a: |\n  x\n    \n")]
    #[case::spaces_first("a: |2\n    \n  x\n", "a: |2\n    \n  x\n")]
    #[case::spaces_alone("- |2\n    \n", "- |2\n    \n")]
    #[case::spaces_alone_stripped("- |2-\n    \n", "- |2-\n    \n")]
    #[case::two_lines_of_spaces("a: |\n  x\n    \n    \n  y\n", "a: |\n  x\n    \n    \n  y\n")]
    #[case::spaces_then_a_tab("a: |\n  x\n   \t\n  y\n", "a: |\n  x\n   \t\n  y\n")]
    #[case::space_tab_space("a: |\n  x\n   \t \n  y\n", "a: |\n  x\n   \t \n  y\n")]
    #[case::keep("a: |+\n  x\n    \n\n", "a: |+\n  x\n    \n\n")]
    #[case::strip("a: |-\n  x\n    \n", "a: |-\n  x\n    \n")]
    #[case::folded("a: >\n  x\n    \n  y\n", "a: >\n  x\n    \n  y\n")]
    #[case::folded_strip("a: >-\n  x\n    \n", "a: >-\n  x\n    \n")]
    #[case::folded_keep("a: >+\n  x\n    \n\n", "a: >+\n  x\n    \n\n")]
    #[case::folded_spaces_first("a: >2\n    \n  x\n", "a: >2\n    \n  x\n")]
    #[case::root("--- |\n x\n   \n y\n", "---\n|\n  x\n    \n  y\n")]
    #[case::in_a_mapping_of_an_item(
        "- a: |\n    x\n       \n    y\n",
        "- a: |\n    x\n       \n    y\n"
    )]
    #[case::key("? |\n  x\n    \n  y\n: v\n", "? |\n  x\n    \n  y\n: v\n")]
    #[case::with_a_header_comment("a: | # c\n  x\n    \nb: 1\n", "a: | # c\n  x\n    \nb: 1\n")]
    #[case::item_with_a_header_comment("- | # c\n  x\n    \n", "- | # c\n  x\n    \n")]
    fn line_of_white_space_in_a_block_scalar_stays_content(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_comments_stay_at_their_elements(input, &default_opts(), "default");
        assert_eq!(format_yaml(expected, &default_opts()), expected);
    }

    // A block scalar whose first line starts with a tab needs no indentation
    // indicator: the tab is content, and its line gives the indentation.
    #[rstest]
    #[case::tab_line_first("a: |\n  \t\n  x\n", "a: |\n  \t\n  x\n")]
    #[case::tab_line_alone("a: |\n  \t\n", "a: |\n  \t\n")]
    #[case::tab_then_text("a: |\n  \tx\n  y\n", "a: |\n  \tx\n  y\n")]
    #[case::folded("a: >\n  \t\n  x\n", "a: >\n  \t\n  x\n")]
    #[case::item("- |\n  \t\n", "- |\n  \t\n")]
    #[case::key("? |\n  \t\n: v\n", "? |\n  \t\n: v\n")]
    #[case::indicator_written("a: |2\n  \t\n  x\n", "a: |\n  \t\n  x\n")]
    #[case::deeper_text_and_a_line_of_spaces_below(
        "a: |\n  \t\n    x\n   \nb: 1\n",
        "a: |\n  \t\n    x\n   \nb: 1\n"
    )]
    #[case::line_of_spaces_and_deeper_text_below(
        "a: |\n  \t\n   \n    x\n",
        "a: |\n  \t\n   \n    x\n"
    )]
    fn block_scalar_that_starts_with_a_tab_line_gets_no_indentation_indicator(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_comments_kept(input, &default_opts(), "default");
        assert_eq!(format_yaml(expected, &default_opts()), expected);
    }

    #[rstest]
    #[case::one(1)]
    #[case::two(2)]
    #[case::four(4)]
    #[case::eight(8)]
    fn white_space_lines_of_a_block_scalar_keep_their_data_at_every_tab_width(
        #[case] tab_width: usize,
    ) {
        let opts = YamlFormatOptions {
            tab_width,
            ..default_opts()
        };
        for input in [
            "a: |\n  x\n    \n  y\n",
            "- a: |2\n      \n    x\n",
            "a: |\n  \t\n  x\n",
            "a: >\n  x\n   \t \n  y\n",
            "? |\n  x\n    \n: v\n",
        ] {
            assert_comments_kept(input, &opts, "tab width");
        }
    }

    // The indentation indicator is one digit.  At an indent width above 9 a
    // scalar that needs one is printed double-quoted; one that starts with a
    // tab line needs none and stays a block scalar.
    #[test]
    fn indent_width_above_nine_quotes_only_the_scalar_that_needs_an_indicator() {
        let opts = YamlFormatOptions {
            tab_width: 10,
            ..default_opts()
        };

        assert_eq!(
            format_yaml("a: |2\n    \n  x\n", &opts),
            "a: \"  \\nx\\n\"\n"
        );
        assert_eq!(
            format_yaml("a: |\n  \t\n  x\n", &opts),
            "a: |\n          \t\n          x\n"
        );
        assert_comments_kept("a: |2\n    \n  x\n", &opts, "wide indent");
        assert_comments_kept("a: |\n  \t\n  x\n", &opts, "wide indent");
    }

    /// Every combination of the three quote settings.
    fn quote_settings() -> Vec<YamlFormatOptions> {
        let on_and_off = [false, true];
        on_and_off
            .into_iter()
            .flat_map(|single_quote| {
                on_and_off.into_iter().flat_map(move |preserve_quotes| {
                    on_and_off
                        .into_iter()
                        .map(move |format_remove_unneeded_quotes| YamlFormatOptions {
                            single_quote,
                            preserve_quotes,
                            format_remove_unneeded_quotes,
                            ..default_opts()
                        })
                })
            })
            .collect()
    }

    fn assert_data_kept_with_every_quote_setting(yaml: &str) {
        for base in quote_settings() {
            for yaml_version in [YamlVersion::V1_2, YamlVersion::V1_1] {
                let opts = YamlFormatOptions {
                    yaml_version,
                    ..base.clone()
                };
                let label = format!(
                    "single_quote {}, preserve_quotes {}, remove {}, {yaml_version:?}",
                    opts.single_quote, opts.preserve_quotes, opts.format_remove_unneeded_quotes
                );
                assert_comments_kept(yaml, &opts, &label);
            }
        }
    }

    // The kind of quotes follows the text between the written quotes, as in
    // Prettier's YAML printer; escapes stay as written.
    #[rstest]
    #[case::double_stays("a: \"double\"\n", "a: \"double\"\n", "a: 'double'\n")]
    #[case::single_becomes_the_preferred_kind("a: 'single'\n", "a: \"single\"\n", "a: 'single'\n")]
    #[case::backslash_in_single_quotes_keeps_them("a: 'C:\\p'\n", "a: 'C:\\p'\n", "a: 'C:\\p'\n")]
    #[case::escaped_double_quotes_print_in_single_quotes(
        "a: \"say \\\"hi\\\"\"\n",
        "a: 'say \"hi\"'\n",
        "a: 'say \"hi\"'\n"
    )]
    #[case::apostrophe_is_doubled_in_single_quotes(
        "a: \"it's \\\"x\\\"\"\n",
        "a: 'it''s \"x\"'\n",
        "a: 'it''s \"x\"'\n"
    )]
    #[case::apostrophe_stays_in_double_quotes("a: \"it's\"\n", "a: \"it's\"\n", "a: \"it's\"\n")]
    #[case::doubled_apostrophe_prints_in_double_quotes(
        "a: 'it''s'\n",
        "a: \"it's\"\n",
        "a: \"it's\"\n"
    )]
    #[case::double_quote_in_single_quotes_keeps_them(
        "a: 'a\"b''c'\n",
        "a: 'a\"b''c'\n",
        "a: 'a\"b''c'\n"
    )]
    #[case::escaped_backslash_keeps_its_text("a: \"a\\\\\"\n", "a: \"a\\\\\"\n", "a: \"a\\\\\"\n")]
    #[case::escaped_backslash_before_an_escaped_quote(
        "a: \"\\\\\\\"\"\n",
        "a: \"\\\\\\\"\"\n",
        "a: \"\\\\\\\"\"\n"
    )]
    #[case::unicode_escape_keeps_its_text(
        "a: \"\\u00e9 \\\"x\\\"\"\n",
        "a: \"\\u00e9 \\\"x\\\"\"\n",
        "a: \"\\u00e9 \\\"x\\\"\"\n"
    )]
    #[case::hex_escape_keeps_its_text("a: \"\\x41\"\n", "a: \"\\x41\"\n", "a: \"\\x41\"\n")]
    #[case::tab_escape_keeps_its_text("a: \"\\t\"\n", "a: \"\\t\"\n", "a: \"\\t\"\n")]
    #[case::written_tab_stays_a_tab("a: \"x\ty\"\n", "a: \"x\ty\"\n", "a: 'x\ty'\n")]
    #[case::empty_double("a: \"\"\n", "a: \"\"\n", "a: ''\n")]
    #[case::empty_single("a: ''\n", "a: \"\"\n", "a: ''\n")]
    #[case::one_apostrophe("a: ''''\n", "a: \"'\"\n", "a: \"'\"\n")]
    #[case::key_and_value("\"k\": 'v'\n", "\"k\": \"v\"\n", "'k': 'v'\n")]
    #[case::in_a_flow_mapping("{\"a\": 'b'}\n", "{ \"a\": \"b\" }\n", "{ 'a': 'b' }\n")]
    #[case::in_a_flow_sequence("[\"a\", 'b']\n", "[\"a\", \"b\"]\n", "['a', 'b']\n")]
    #[case::plain_stays_plain("name: web\n", "name: web\n", "name: web\n")]
    #[case::plain_with_a_backslash_stays_plain("a: C:\\p\n", "a: C:\\p\n", "a: C:\\p\n")]
    #[case::plain_with_a_tab_stays_plain("a: x\ty\n", "a: x\ty\n", "a: x\ty\n")]
    #[case::multi_byte_text("ä: \"é\"\nö: 'ü'\n", "ä: \"é\"\nö: \"ü\"\n", "ä: 'é'\nö: 'ü'\n")]
    #[case::second_document(
        "a: 'x'\n---\nb: 'y'\n",
        "a: \"x\"\n---\nb: \"y\"\n",
        "a: 'x'\n---\nb: 'y'\n"
    )]
    fn quotes_follow_the_written_text(
        #[case] input: &str,
        #[case] expected: &str,
        #[case] expected_with_single_quote: &str,
    ) {
        let single_quote = YamlFormatOptions {
            single_quote: true,
            ..default_opts()
        };

        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_eq!(
            format_yaml(input, &single_quote),
            expected_with_single_quote
        );
        assert_data_kept_with_every_quote_setting(input);
    }

    #[rstest]
    #[case::double("a: \"x\"\n")]
    #[case::single("a: 'x'\n")]
    #[case::plain("a: x\n")]
    #[case::single_with_text_prettier_would_print_double("a: 'it''s'\n")]
    #[case::double_with_text_prettier_would_print_single("a: \"say \\\"hi\\\"\"\n")]
    #[case::keys("'k': \"v\"\n\"l\": 'w'\n")]
    fn preserve_quotes_keeps_the_written_kind(#[case] input: &str) {
        for single_quote in [false, true] {
            let opts = YamlFormatOptions {
                preserve_quotes: true,
                single_quote,
                ..default_opts()
            };
            assert_eq!(format_yaml(input, &opts), input);
        }
    }

    // `format_remove_unneeded_quotes` prints a quoted scalar plain where the
    // formatter did so by default before the setting existed.
    #[rstest]
    #[case::word("a: \"x\"\nb: 'y'\n", "a: x\nb: y\n")]
    #[case::words("a: \"hello world\"\n", "a: hello world\n")]
    #[case::key("\"k\": v\n", "k: v\n")]
    #[case::apostrophe_inside("a: \"it's\"\n", "a: it's\n")]
    #[case::number_keeps_its_quotes("a: \"5000\"\nb: '1.5'\n", "a: \"5000\"\nb: \"1.5\"\n")]
    #[case::bool_and_null_keep_their_quotes(
        "a: \"true\"\nb: \"null\"\nc: \"~\"\n",
        "a: \"true\"\nb: \"null\"\nc: \"~\"\n"
    )]
    #[case::empty_keeps_its_quotes("a: \"\"\n", "a: \"\"\n")]
    #[case::outer_spaces_keep_their_quotes("a: \" x\"\nb: \"x \"\n", "a: \" x\"\nb: \"x \"\n")]
    #[case::syntax_keeps_its_quotes(
        "a: \"- x\"\nb: \"k: v\"\nc: \"x #y\"\nd: \"*x\"\ne: \"x:\"\n",
        "a: \"- x\"\nb: \"k: v\"\nc: \"x #y\"\nd: \"*x\"\ne: \"x:\"\n"
    )]
    #[case::backslash_keeps_its_quotes(
        "a: \"C:\\\\p\"\nb: 'C:\\p'\n",
        "a: \"C:\\\\p\"\nb: 'C:\\p'\n"
    )]
    #[case::tab_keeps_its_quotes("a: \"x\\ty\"\n", "a: \"x\\ty\"\n")]
    #[case::flow_indicator_keeps_its_quotes_in_a_flow_collection(
        "a: [\"x,y\", \"z\"]\nb: \"x,y\"\n",
        "a: [\"x,y\", z]\nb: x,y\n"
    )]
    #[case::document_marker_keeps_its_quotes("\"--- x\": 1\n", "\"--- x\": 1\n")]
    fn remove_unneeded_quotes_removes_only_quotes_the_string_does_not_need(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let opts = YamlFormatOptions {
            format_remove_unneeded_quotes: true,
            ..default_opts()
        };

        assert_eq!(format_yaml(input, &opts), expected);
        assert_data_kept_with_every_quote_setting(input);
    }

    #[test]
    fn remove_unneeded_quotes_keeps_the_quotes_of_a_word_yaml_1_1_reads_as_another_type() {
        let opts = YamlFormatOptions {
            format_remove_unneeded_quotes: true,
            yaml_version: YamlVersion::V1_1,
            ..default_opts()
        };
        let input =
            "a: \"y\"\nb: \"1_000\"\nc: \"0b101\"\nd: \"1:30\"\ne: \"2001-12-14\"\nf: \"x\"\n";

        assert_eq!(
            format_yaml(input, &opts),
            "a: \"y\"\nb: \"1_000\"\nc: \"0b101\"\nd: \"1:30\"\ne: \"2001-12-14\"\nf: x\n"
        );
    }

    #[test]
    fn remove_unneeded_quotes_keeps_the_quotes_of_a_yaml_1_1_bool_word() {
        let with_version = |yaml_version| YamlFormatOptions {
            format_remove_unneeded_quotes: true,
            yaml_version,
            ..default_opts()
        };
        let input = "a: \"yes\"\nb: \"x\"\n";

        assert_eq!(
            format_yaml(input, &with_version(YamlVersion::V1_1)),
            "a: \"yes\"\nb: x\n"
        );
        assert_eq!(
            format_yaml(input, &with_version(YamlVersion::V1_2)),
            "a: yes\nb: x\n"
        );
    }

    // A character a plain scalar cannot hold keeps the scalar in quotes; the
    // plain form would not load.
    #[rstest]
    #[case::delete("a: \"\u{7F}\"\n")]
    #[case::c1_control("a: '\u{80}'\n")]
    #[case::byte_order_mark("a: \"\u{FEFF}x\"\n")]
    fn character_no_plain_scalar_can_hold_keeps_its_quotes(#[case] input: &str) {
        let opts = YamlFormatOptions {
            format_remove_unneeded_quotes: true,
            ..default_opts()
        };

        let output = format_yaml(input, &opts);

        assert!(output.contains(['"', '\'']), "{output:?}");
        assert_data_kept_with_every_quote_setting(input);
    }

    // A quoted scalar that spans lines has no written text on one line: it
    // prints from its value, and a line break in it is folded.
    #[rstest]
    #[case::double_over_two_lines("a: \"l1\n  l2\"\n", "a: \"l1 l2\"\n")]
    #[case::single_over_two_lines("a: 'l1\n  l2'\n", "a: \"l1 l2\"\n")]
    #[case::escaped_line_break("a: \"x\\\n  y\"\n", "a: \"xy\"\n")]
    #[case::lone_carriage_return_in_single_quotes("a: 'x\ry'\n", "a: \"x y\"\n")]
    #[case::lone_carriage_return_in_double_quotes("a: \"x\r  y\"\nb: 1\n", "a: \"x y\"\nb: 1\n")]
    #[case::nested("k:\n  a: \"l1\n    l2\"\n", "k:\n  a: \"l1 l2\"\n")]
    #[case::value_with_a_backslash_keeps_its_kind("a: 'C:\\p\n  q'\n", "a: 'C:\\p q'\n")]
    #[case::value_with_a_double_quote_prints_single(
        "a: \"say \\\"hi\\\"\n  x\"\n",
        "a: 'say \"hi\" x'\n"
    )]
    #[case::value_with_an_apostrophe_prints_double("a: 'it''s\n  x'\n", "a: \"it's x\"\n")]
    fn quoted_scalar_over_lines_prints_from_its_value(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(format_yaml(input, &default_opts()), expected);
        assert_data_kept_with_every_quote_setting(input);
    }

    // A value only an escape can write prints in double quotes, whatever the
    // settings say.
    #[rstest]
    #[case::next_line_character_in_single_quotes("a: 'x\u{85}y'\n", "a: \"x\\Ny\"\n")]
    #[case::line_separator_in_single_quotes("a: 'x\u{2028}y'\n", "a: \"x\\Ly\"\n")]
    #[case::escape_written_in_double_quotes("a: \"x\\ny\"\n", "a: \"x\\ny\"\n")]
    #[case::bell_written_as_an_escape("a: \"\\a\"\n", "a: \"\\a\"\n")]
    fn value_only_an_escape_can_write_prints_in_double_quotes(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        for opts in quote_settings() {
            assert_eq!(format_yaml(input, &opts), expected);
        }
        assert_data_kept_with_every_quote_setting(input);
    }

    // The formatter itself turns two block scalars into double-quoted ones and
    // keeps their spans; their old text is not their written form.
    #[rstest]
    #[case::block_scalar_key_with_an_indentation_indicator("? |2\n   x\n: v\n")]
    #[case::block_scalar_without_content_before_a_comment("--- |1-\n# c\n")]
    fn scalar_the_formatter_turned_into_a_quoted_one_prints_from_its_value(#[case] input: &str) {
        assert_data_kept_with_every_quote_setting(input);
    }

    #[rstest]
    #[case::tagged_double("a: !t \"x\"\n")]
    #[case::anchored_single("a: &q 'x'\nb: *q\n")]
    #[case::int_tag_on_a_quoted_number("a: !!int \"5\"\n")]
    #[case::str_tag_on_a_quoted_number("a: !!str \"5\"\n")]
    #[case::float_tag_on_a_quoted_number("a: !!float \"1\"\n")]
    #[case::str_tag_on_a_quoted_word("a: !!str \"x\"\n")]
    fn quoted_scalar_with_properties_keeps_its_data_with_every_quote_setting(#[case] input: &str) {
        assert_data_kept_with_every_quote_setting(input);
    }

    #[rstest]
    // Only the written text holds the escape: printed from its value, the
    // scalar would be `"A"`.
    #[case::byte_order_mark_before_the_document("\u{FEFF}a: \"\\x41\"\n")]
    #[case::crlf_line_ends("a: 'x'\r\nb: \"\\x41\"\r\n")]
    #[case::multi_byte_text_before_the_scalar("ключ: 'значение'\n日本: \"\\x41\"\n")]
    #[case::second_document("a: 'x'\n---\nb: \"\\x41\"\n")]
    fn written_text_is_read_at_the_right_place(#[case] input: &str) {
        let output = format_yaml(input, &default_opts());

        assert!(output.contains("\"\\x41\""), "{output:?}");
        assert_data_kept_with_every_quote_setting(input);
    }

    #[test]
    fn many_key_comments_format_without_blowup() {
        let input = "k: # c\n  v # d\n".repeat(5_000);
        let output = format_yaml(&input, &default_opts());
        assert_eq!(output.lines().filter(|l| *l == "k: # c").count(), 5_000);
        assert_eq!(format_yaml(&output, &default_opts()), output);
    }
}
