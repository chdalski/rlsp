// SPDX-License-Identifier: MIT
//
// Loader conformance test: loads every case in the yaml-test-suite in both
// load modes and verifies the resulting AST against the expected event tree
// embedded in each test-suite file. An invalid case (`fail: true`) must be an
// error in both modes. In `LoadMode::Resolved` the expected tree is compared
// after its aliases are expanded, each to a copy of the node its anchor
// stands on.
//
// Structural verification is full-fidelity: document count, document
// markers (`---` / `...`), node kinds, scalar values, scalar styles, anchors,
// tags, and alias names are all checked. An untagged plain scalar gets no tag
// check: its tag depends on the schema, which `tests/schema_resolution.rs`
// pins. For block scalars (`|` / `>`) only the style variant is checked; the
// `Chomp` sub-variant is not encoded in the event tree and is not asserted.
//
// All cases are expected to pass structural verification; a failure is a
// regression. A valid case whose expected tree is missing or cannot be read
// fails too: it would otherwise pass without a comparison.

// These lints are expected in test code and suppressed module-wide.
#![expect(
    clippy::panic,
    clippy::too_many_lines,
    clippy::wildcard_enum_match_arm,
    reason = "test code"
)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use rlsp_yaml_parser::loader::{LoadError, LoadMode, LoaderBuilder, load};
use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{CollectionStyle, ScalarStyle, Span};
use rstest::rstest;

use super::{ConformanceCase, load_cases_from_file};

// ---- Expected AST model (parsed from event tree) ----------------------------

/// A node expected by the event tree.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ExpectedNode {
    Scalar {
        value: String,
        style: StyleVariant,
        anchor: Option<String>,
        tag: Option<String>,
    },
    Mapping {
        entries: Vec<(Self, Self)>,
        style: CollectionStyle,
        anchor: Option<String>,
        tag: Option<String>,
    },
    Sequence {
        items: Vec<Self>,
        style: CollectionStyle,
        anchor: Option<String>,
        tag: Option<String>,
    },
    Alias {
        name: String,
    },
}

/// Scalar style variant without the Chomp sub-variant — the event tree does
/// not encode chomp, so we only match the outer variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StyleVariant {
    Plain,
    SingleQuoted,
    DoubleQuoted,
    Literal,
    Folded,
}

impl StyleVariant {
    const fn matches(self, style: ScalarStyle) -> bool {
        matches!(
            (self, style),
            (Self::Plain, ScalarStyle::Plain)
                | (Self::SingleQuoted, ScalarStyle::SingleQuoted)
                | (Self::DoubleQuoted, ScalarStyle::DoubleQuoted)
                | (Self::Literal, ScalarStyle::Literal(_))
                | (Self::Folded, ScalarStyle::Folded(_))
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ExpectedDocument {
    /// `+DOC ---`: the document starts with an explicit marker.
    explicit_start: bool,
    /// `-DOC ...`: the document ends with an explicit marker.
    explicit_end: bool,
    root: ExpectedNode,
}

// ---- Event-tree parser ------------------------------------------------------
//
// Tokens from the yaml-test-suite event tree are parsed line by line.
// The leading whitespace (indent) is stripped; only the content matters.

/// Decode yaml-test-suite escape sequences in a tree scalar value.
///
/// The tree format uses `\n`, `\t`, `\r`, and `\\` to represent the
/// corresponding control characters. This mirrors the encoding used in the
/// yaml-test-suite repository's event-tree files.
fn unescape_tree_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('0') => out.push('\0'),
                Some('a') => out.push('\x07'),
                Some('b') => out.push('\x08'),
                Some('e') => out.push('\x1B'),
                Some('f') => out.push('\x0C'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('v') => out.push('\x0B'),
                Some('r') => out.push('\r'),
                Some('\\') | None => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// A single token parsed from one tree line.
#[derive(Debug)]
enum TreeToken {
    StreamStart,
    StreamEnd,
    DocStart {
        explicit: bool,
    },
    DocEnd {
        explicit: bool,
    },
    SeqStart {
        anchor: Option<String>,
        tag: Option<String>,
        style: CollectionStyle,
    },
    SeqEnd,
    MapStart {
        anchor: Option<String>,
        tag: Option<String>,
        style: CollectionStyle,
    },
    MapEnd,
    Scalar {
        anchor: Option<String>,
        tag: Option<String>,
        style: StyleVariant,
        value: String,
    },
    Alias {
        name: String,
    },
}

/// Parse one non-blank tree line into a `TreeToken`.
///
/// A line that is no event of the notation is an error that quotes the line.
fn parse_tree_line(line: &str) -> Result<TreeToken, String> {
    // Strip only leading whitespace so that trailing spaces in scalar values
    // (e.g. `=VAL 'foo ` where ` ` is part of the value) are preserved.
    let line = line.trim_start();
    // For token-type comparisons that have no trailing content, also trim the
    // right so that accidental trailing whitespace in the tree file is ignored.
    let line_trimmed = line.trim_end();

    match line_trimmed {
        "+STR" => return Ok(TreeToken::StreamStart),
        "-STR" => return Ok(TreeToken::StreamEnd),
        "+DOC" => return Ok(TreeToken::DocStart { explicit: false }),
        "+DOC ---" => return Ok(TreeToken::DocStart { explicit: true }),
        "-DOC" => return Ok(TreeToken::DocEnd { explicit: false }),
        "-DOC ..." => return Ok(TreeToken::DocEnd { explicit: true }),
        "-SEQ" => return Ok(TreeToken::SeqEnd),
        "-MAP" => return Ok(TreeToken::MapEnd),
        _ => {}
    }

    if let Some(rest) = line_trimmed.strip_prefix("+SEQ") {
        let (style, anchor, tag) = parse_collection_start(rest, "[]")
            .ok_or_else(|| format!("no event of the notation: {line:?}"))?;
        return Ok(TreeToken::SeqStart { anchor, tag, style });
    }

    if let Some(rest) = line_trimmed.strip_prefix("+MAP") {
        let (style, anchor, tag) = parse_collection_start(rest, "{}")
            .ok_or_else(|| format!("no event of the notation: {line:?}"))?;
        return Ok(TreeToken::MapStart { anchor, tag, style });
    }

    if let Some(rest) = line_trimmed.strip_prefix("=ALI") {
        return match rest.strip_prefix(" *") {
            Some(name) if !name.is_empty() && !name.contains(' ') => Ok(TreeToken::Alias {
                name: name.to_owned(),
            }),
            _ => Err(format!("no alias name in {line:?}")),
        };
    }

    // For =VAL, use the leading-space-trimmed line (not right-trimmed) so that
    // trailing spaces in the scalar value are preserved (e.g. `=VAL 'foo ` where
    // the trailing space is part of the value).
    if let Some(rest) = line.strip_prefix("=VAL") {
        let rest = rest.trim_start();
        let (anchor, tag, rest) = parse_optional_anchor_tag(rest);
        // First character of `rest` is the style prefix.
        // The value portion uses yaml-test-suite escape notation:
        // `\n` → newline, `\t` → tab, `\r` → CR, `\\` → backslash.
        let (style, raw_value) = match rest.chars().next() {
            Some(':') => (StyleVariant::Plain, &rest[1..]),
            Some('\'') => (StyleVariant::SingleQuoted, &rest[1..]),
            Some('"') => (StyleVariant::DoubleQuoted, &rest[1..]),
            Some('|') => (StyleVariant::Literal, &rest[1..]),
            Some('>') => (StyleVariant::Folded, &rest[1..]),
            _ => return Err(format!("no scalar style in {line:?}")),
        };
        let value = unescape_tree_value(raw_value);
        return Ok(TreeToken::Scalar {
            anchor,
            tag,
            style,
            value,
        });
    }

    Err(format!("no event of the notation: {line:?}"))
}

/// Parse what follows `+SEQ` or `+MAP`: an optional flow marker, anchor and
/// tag, each after one space, and nothing else.
///
/// Returns `None` when anything else is left, so that a misspelled line is
/// not read as a collection without the property it meant to carry.
fn parse_collection_start(
    rest: &str,
    flow_marker: &str,
) -> Option<(CollectionStyle, Option<String>, Option<String>)> {
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    let rest = rest.trim_start();
    let (style, rest) = match rest.strip_prefix(flow_marker) {
        Some(after) if after.is_empty() || after.starts_with(' ') => {
            (CollectionStyle::Flow, after.trim_start())
        }
        _ => (CollectionStyle::Block, rest),
    };
    let (anchor, tag, rest) = parse_optional_anchor_tag(rest);
    rest.is_empty().then_some((style, anchor, tag))
}

/// Parse optional `&anchor` and `<tag>` prefix from a token suffix string.
///
/// Returns `(anchor, tag, remaining)`.  Each component may be absent.
/// Handles the formats:
///   `&anchor rest`
///   `<tag> rest`
///   `&anchor <tag> rest`
///   (none of the above) → all `None`
fn parse_optional_anchor_tag(s: &str) -> (Option<String>, Option<String>, &str) {
    let mut rest = s;
    let mut anchor: Option<String> = None;
    let mut tag: Option<String> = None;

    // Optional anchor: `&name` (everything up to the first space or end)
    if rest.starts_with('&') {
        let end = rest.find(' ').unwrap_or(rest.len());
        anchor = Some(rest[1..end].to_string());
        rest = rest[end..].trim_start();
    }

    // Optional tag: `<content>`
    if rest.starts_with('<')
        && let Some(close) = rest.find('>')
    {
        tag = Some(rest[1..close].to_string());
        rest = rest[close + 1..].trim_start();
    }

    (anchor, tag, rest)
}

/// One token of an expected tree with the line it was read from.
struct TreeLine<'t> {
    text: &'t str,
    token: TreeToken,
}

/// The line at `pos` for an error message, or the end of the tree.
fn describe_line(lines: &[TreeLine<'_>], pos: usize) -> String {
    lines.get(pos).map_or_else(
        || "the end of the tree".to_owned(),
        |line| format!("{:?}", line.text.trim()),
    )
}

/// Build `Vec<ExpectedDocument>` from the raw event-tree string.
///
/// Accepts exactly `+STR`, then documents of the form `+DOC` or `+DOC ---`,
/// one node, `-DOC` or `-DOC ...`, then `-STR`. Everything else is an error
/// that names the offending line: a tree that is read loosely switches the
/// comparison off without a sign.
fn parse_expected_documents(tree: &str) -> Result<Vec<ExpectedDocument>, String> {
    let lines: Vec<TreeLine<'_>> = tree
        .lines()
        .filter(|text| !text.trim().is_empty())
        .map(|text| parse_tree_line(text).map(|token| TreeLine { text, token }))
        .collect::<Result<_, _>>()?;

    if !matches!(
        lines.first().map(|l| &l.token),
        Some(TreeToken::StreamStart)
    ) {
        return Err(format!("expected +STR, found {}", describe_line(&lines, 0)));
    }

    let mut docs: Vec<ExpectedDocument> = Vec::new();
    let mut pos = 1;
    loop {
        match lines.get(pos).map(|l| &l.token) {
            Some(TreeToken::StreamEnd) => break,
            Some(TreeToken::DocStart {
                explicit: explicit_start,
            }) => {
                let (root, after_node) = parse_expected_node(&lines, pos + 1)?;
                let Some(TreeToken::DocEnd {
                    explicit: explicit_end,
                }) = lines.get(after_node).map(|l| &l.token)
                else {
                    return Err(format!(
                        "expected -DOC after the node of a document, found {}",
                        describe_line(&lines, after_node)
                    ));
                };
                docs.push(ExpectedDocument {
                    explicit_start: *explicit_start,
                    explicit_end: *explicit_end,
                    root,
                });
                pos = after_node + 1;
            }
            _ => {
                return Err(format!(
                    "expected +DOC or -STR, found {}",
                    describe_line(&lines, pos)
                ));
            }
        }
    }

    if pos + 1 < lines.len() {
        return Err(format!(
            "line after -STR: {}",
            describe_line(&lines, pos + 1)
        ));
    }
    Ok(docs)
}

/// Recursively parse one expected node starting at `lines[pos]`.
///
/// Returns `(node, next_pos)` where `next_pos` is the index after this node.
fn parse_expected_node(
    lines: &[TreeLine<'_>],
    pos: usize,
) -> Result<(ExpectedNode, usize), String> {
    match lines.get(pos).map(|l| &l.token) {
        Some(TreeToken::Scalar {
            anchor,
            tag,
            style,
            value,
        }) => Ok((
            ExpectedNode::Scalar {
                value: value.clone(),
                style: *style,
                anchor: anchor.clone(),
                tag: tag.clone(),
            },
            pos + 1,
        )),
        Some(TreeToken::Alias { name }) => {
            Ok((ExpectedNode::Alias { name: name.clone() }, pos + 1))
        }
        Some(TreeToken::SeqStart { anchor, tag, style }) => {
            let mut items: Vec<ExpectedNode> = Vec::new();
            let mut cur = pos + 1;
            while !matches!(lines.get(cur).map(|l| &l.token), Some(TreeToken::SeqEnd)) {
                let (item, next) = parse_expected_node(lines, cur)?;
                items.push(item);
                cur = next;
            }
            Ok((
                ExpectedNode::Sequence {
                    items,
                    style: *style,
                    anchor: anchor.clone(),
                    tag: tag.clone(),
                },
                cur + 1,
            ))
        }
        Some(TreeToken::MapStart { anchor, tag, style }) => {
            let mut entries: Vec<(ExpectedNode, ExpectedNode)> = Vec::new();
            let mut cur = pos + 1;
            while !matches!(lines.get(cur).map(|l| &l.token), Some(TreeToken::MapEnd)) {
                let (key, after_key) = parse_expected_node(lines, cur)?;
                let (value, after_value) = parse_expected_node(lines, after_key)?;
                entries.push((key, value));
                cur = after_value;
            }
            Ok((
                ExpectedNode::Mapping {
                    entries,
                    style: *style,
                    anchor: anchor.clone(),
                    tag: tag.clone(),
                },
                cur + 1,
            ))
        }
        _ => Err(format!(
            "expected a node, found {}",
            describe_line(lines, pos)
        )),
    }
}

// ---- Alias expansion of the expected model ----------------------------------

/// What an anchor name refers to at one point of a document.
enum AnchorTarget {
    /// A collection that has started and not ended: an alias to it stands
    /// inside it.
    Open,
    /// A complete node, with the aliases inside it expanded.
    Complete(ExpectedNode),
}

/// The expected model of a document as `LoadMode::Resolved` loads it: each
/// alias is a copy of the node it refers to.
///
/// YAML 1.2.2 §7.1 and §3.2.2.2: an alias refers to the node of its document
/// that has its anchor and started most recently before it. The copy keeps
/// the anchor and the tag of that node. An alias without such a node, and an
/// alias inside the node it refers to — which has no expansion as a tree —
/// are errors that name the alias.
fn expand_aliases(document: &ExpectedDocument) -> Result<ExpectedDocument, String> {
    let mut targets: HashMap<String, AnchorTarget> = HashMap::new();
    Ok(ExpectedDocument {
        explicit_start: document.explicit_start,
        explicit_end: document.explicit_end,
        root: expand_node_aliases(&document.root, &mut targets)?,
    })
}

fn expand_node_aliases(
    node: &ExpectedNode,
    targets: &mut HashMap<String, AnchorTarget>,
) -> Result<ExpectedNode, String> {
    let (expanded, anchor) = match node {
        ExpectedNode::Alias { name } => {
            return match targets.get(name) {
                Some(AnchorTarget::Complete(target)) => Ok(target.clone()),
                Some(AnchorTarget::Open) => Err(format!(
                    "the alias *{name} stands inside the node it refers to"
                )),
                None => Err(format!("the alias *{name} has no anchor before it")),
            };
        }
        ExpectedNode::Scalar { anchor, .. } => (node.clone(), anchor),
        ExpectedNode::Sequence {
            items,
            style,
            anchor,
            tag,
        } => {
            open_anchor(anchor.as_deref(), targets);
            let expanded = ExpectedNode::Sequence {
                items: items
                    .iter()
                    .map(|item| expand_node_aliases(item, targets))
                    .collect::<Result<_, _>>()?,
                style: *style,
                anchor: anchor.clone(),
                tag: tag.clone(),
            };
            (expanded, anchor)
        }
        ExpectedNode::Mapping {
            entries,
            style,
            anchor,
            tag,
        } => {
            open_anchor(anchor.as_deref(), targets);
            let expanded = ExpectedNode::Mapping {
                entries: entries
                    .iter()
                    .map(|(key, value)| {
                        Ok((
                            expand_node_aliases(key, targets)?,
                            expand_node_aliases(value, targets)?,
                        ))
                    })
                    .collect::<Result<_, String>>()?,
                style: *style,
                anchor: anchor.clone(),
                tag: tag.clone(),
            };
            (expanded, anchor)
        }
    };

    // The name stays with a node that started later, inside this one. A
    // scalar starts and ends at once, so it always takes the name.
    if let Some(name) = anchor {
        let taken_inside = matches!(
            node,
            ExpectedNode::Sequence { .. } | ExpectedNode::Mapping { .. }
        ) && matches!(targets.get(name), Some(AnchorTarget::Complete(_)));
        if !taken_inside {
            targets.insert(name.to_owned(), AnchorTarget::Complete(expanded.clone()));
        }
    }
    Ok(expanded)
}

fn open_anchor(anchor: Option<&str>, targets: &mut HashMap<String, AnchorTarget>) {
    if let Some(name) = anchor {
        targets.insert(name.to_owned(), AnchorTarget::Open);
    }
}

// ---- AST comparison ---------------------------------------------------------

const TAG_SEQ: &str = "tag:yaml.org,2002:seq";
const TAG_MAP: &str = "tag:yaml.org,2002:map";
const TAG_STR: &str = "tag:yaml.org,2002:str";
const TAG_INT: &str = "tag:yaml.org,2002:int";

/// The tag a loaded node must carry, or `None` where the comparison does not
/// check it.
///
/// YAML 1.2.2 §6.9.1: a node without a tag property has the non-specific tag
/// `!` when it is a scalar that is not plain, and `?` otherwise. The tag
/// resolution of the core schema (§10.3.2) resolves `!` to `seq`, `map` or
/// `str` by the kind of the node, and a collection with `?` to `seq` or `map`.
/// A plain scalar with `?` resolves by its text; `tests/schema_resolution.rs`
/// pins that, so it is not checked here.
fn expected_tag(node: &ExpectedNode) -> Option<&str> {
    let (kind_tag, recorded, resolves_by_kind) = match node {
        ExpectedNode::Sequence { tag, .. } => (TAG_SEQ, tag, true),
        ExpectedNode::Mapping { tag, .. } => (TAG_MAP, tag, true),
        ExpectedNode::Scalar { tag, style, .. } => (TAG_STR, tag, *style != StyleVariant::Plain),
        ExpectedNode::Alias { .. } => return None,
    };
    match recorded.as_deref() {
        Some("!") => Some(kind_tag),
        Some(recorded) => Some(recorded),
        None => resolves_by_kind.then_some(kind_tag),
    }
}

/// Walk the loaded AST and the expected node in parallel, asserting each field.
fn assert_node(actual: &Node<Span>, expected: &ExpectedNode, path: &str) {
    match (actual, expected) {
        (
            Node::Scalar {
                value, style, tag, ..
            },
            ExpectedNode::Scalar {
                value: exp_value,
                style: exp_style,
                anchor: exp_anchor,
                ..
            },
        ) => {
            assert_eq!(
                value, exp_value,
                "{path}: scalar value mismatch: got {value:?}, expected {exp_value:?}"
            );
            assert!(
                exp_style.matches(*style),
                "{path}: scalar style mismatch: got {style:?}, expected {exp_style:?}"
            );
            assert_eq!(
                actual.anchor(),
                exp_anchor.as_deref(),
                "{path}: scalar anchor mismatch: got {:?}, expected {exp_anchor:?}",
                actual.anchor()
            );
            if let Some(exp) = expected_tag(expected) {
                assert_eq!(tag.as_deref(), Some(exp), "{path}: scalar tag mismatch");
            }
        }
        (Node::Alias { name, .. }, ExpectedNode::Alias { name: exp_name }) => {
            assert_eq!(
                name, exp_name,
                "{path}: alias name mismatch: got {name:?}, expected {exp_name:?}"
            );
        }
        (
            Node::Sequence {
                items, style, tag, ..
            },
            ExpectedNode::Sequence {
                items: exp_items,
                style: exp_style,
                anchor: exp_anchor,
                ..
            },
        ) => {
            assert_eq!(
                *style, *exp_style,
                "{path}: sequence style mismatch: got {style:?}, expected {exp_style:?}"
            );
            assert_eq!(
                actual.anchor(),
                exp_anchor.as_deref(),
                "{path}: sequence anchor mismatch"
            );
            assert_eq!(
                tag.as_deref(),
                expected_tag(expected),
                "{path}: sequence tag mismatch"
            );
            assert_eq!(
                items.len(),
                exp_items.len(),
                "{path}: sequence length mismatch: got {}, expected {}",
                items.len(),
                exp_items.len()
            );
            for (i, (item, exp_item)) in items.iter().zip(exp_items.iter()).enumerate() {
                assert_node(item, exp_item, &format!("{path}[{i}]"));
            }
        }
        (
            Node::Mapping {
                entries,
                style,
                tag,
                ..
            },
            ExpectedNode::Mapping {
                entries: exp_entries,
                style: exp_style,
                anchor: exp_anchor,
                ..
            },
        ) => {
            assert_eq!(
                *style, *exp_style,
                "{path}: mapping style mismatch: got {style:?}, expected {exp_style:?}"
            );
            assert_eq!(
                actual.anchor(),
                exp_anchor.as_deref(),
                "{path}: mapping anchor mismatch"
            );
            assert_eq!(
                tag.as_deref(),
                expected_tag(expected),
                "{path}: mapping tag mismatch"
            );
            assert_eq!(
                entries.len(),
                exp_entries.len(),
                "{path}: mapping entry count mismatch: got {}, expected {}",
                entries.len(),
                exp_entries.len()
            );
            for (i, ((k, v), (exp_k, exp_v))) in entries.iter().zip(exp_entries.iter()).enumerate()
            {
                assert_node(k, exp_k, &format!("{path}.key[{i}]"));
                assert_node(v, exp_v, &format!("{path}.val[{i}]"));
            }
        }
        _ => {
            panic!(
                "{path}: node kind mismatch: got {:?} but expected {:?}",
                node_kind_name(actual),
                expected_kind_name(expected)
            );
        }
    }
}

#[expect(clippy::missing_const_for_fn, reason = "test helper")]
fn node_kind_name(node: &Node<Span>) -> &'static str {
    match node {
        Node::Scalar { .. } => "Scalar",
        Node::Mapping { .. } => "Mapping",
        Node::Sequence { .. } => "Sequence",
        Node::Alias { .. } => "Alias",
    }
}

#[expect(clippy::missing_const_for_fn, reason = "test helper")]
fn expected_kind_name(node: &ExpectedNode) -> &'static str {
    match node {
        ExpectedNode::Scalar { .. } => "Scalar",
        ExpectedNode::Mapping { .. } => "Mapping",
        ExpectedNode::Sequence { .. } => "Sequence",
        ExpectedNode::Alias { .. } => "Alias",
    }
}

fn assert_documents(docs: &[Document<Span>], expected: &[ExpectedDocument], tag: &str) {
    assert_eq!(
        docs.len(),
        expected.len(),
        "{tag}: document count mismatch: got {}, expected {}",
        docs.len(),
        expected.len()
    );
    for (i, (doc, exp_doc)) in docs.iter().zip(expected.iter()).enumerate() {
        assert_eq!(
            doc.explicit_start, exp_doc.explicit_start,
            "{tag}[doc {i}]: explicit_start mismatch"
        );
        assert_eq!(
            doc.explicit_end, exp_doc.explicit_end,
            "{tag}[doc {i}]: explicit_end mismatch"
        );
        assert_node(&doc.root, &exp_doc.root, &format!("{tag}[doc {i}]"));
    }
}

/// Load `input` and compare its tree with the expected tree `tree`, for the
/// tables of inputs with expected events in the sibling modules.
///
/// `LoadMode::Lossless` only: those tables hold aliases without an anchor on
/// purpose, which `LoadMode::Resolved` reports as an error.
pub fn assert_loaded_tree(input: &str, tree: &str) {
    let tag = format!("input {input:?}");
    let docs = load(input).unwrap_or_else(|e| panic!("{tag}: load() returned error: {e}"));
    let expected = parse_expected_documents(tree)
        .unwrap_or_else(|e| panic!("{tag}: the expected tree cannot be read: {e}"));
    assert_documents(&docs, &expected, &tag);
}

#[test]
#[should_panic(expected = "the expected tree cannot be read")]
fn a_table_row_with_an_unreadable_tree_fails() {
    assert_loaded_tree("a\n", "+STR\n+DOC\n=VAL :a\n-DOC\n");
}

#[test]
#[should_panic(expected = "scalar value mismatch")]
fn a_table_row_whose_tree_differs_from_the_loaded_tree_fails() {
    assert_loaded_tree("a\n", "+STR\n+DOC\n=VAL :b\n-DOC\n-STR\n");
}

// ---- Harness spike ----------------------------------------------------------

/// LC-0: validates harness before the parameterized suite runs.
#[test]
fn spike_sequence_of_mappings_loads_correctly() {
    // 229Q.yaml index 0 — Spec Example 2.4, sequence of mappings
    let yaml = "\
-
  name: Mark McGwire
  hr:   65
  avg:  0.278
-
  name: Sammy Sosa
  hr:   63
  avg:  0.288
";
    let docs = load(yaml).expect("load failed");
    assert_eq!(docs.len(), 1, "expected 1 document");
    assert!(
        matches!(&docs[0].root, Node::Sequence { .. }),
        "expected Sequence root, got: {:?}",
        node_kind_name(&docs[0].root)
    );
}

// ---- Parameterized conformance test (rstest #[files]) -----------------------

#[rstest]
#[timeout(Duration::from_secs(5))]
pub fn yaml_test_suite(
    #[files("../tests/yaml-test-suite/src/*.yaml")] path: PathBuf,
    #[values(LoadMode::Lossless, LoadMode::Resolved)] mode: LoadMode,
) {
    let cases = load_cases_from_file(&path);
    if cases.is_empty() {
        return;
    }

    for case in &cases {
        assert_case(case, mode);
    }
}

fn load_in(mode: LoadMode, yaml: &str) -> Result<Vec<Document<Span>>, LoadError> {
    let builder = match mode {
        LoadMode::Lossless => LoaderBuilder::new().lossless(),
        LoadMode::Resolved => LoaderBuilder::new().resolved(),
    };
    builder.build().load(yaml)
}

fn assert_case(case: &ConformanceCase, mode: LoadMode) {
    let tag = format!("{}[{}] in {mode:?}: {}", case.file, case.index, case.name);
    let loaded = load_in(mode, &case.yaml);

    // An invalid case must be an error in every load mode.
    if case.fail {
        assert!(
            loaded.is_err(),
            "{tag}: an invalid case loaded without an error"
        );
        return;
    }

    // LC-2: non-fail cases must load without error.
    let docs = loaded.unwrap_or_else(|e| panic!("{tag}: load returned error: {e}"));

    // LC-3 / LC-4 / LC-5..LC-14: verify against the event tree. A valid case
    // without a readable tree fails: it would pass without a comparison.
    let tree = case
        .tree
        .as_deref()
        .unwrap_or_else(|| panic!("{tag}: a valid case has no expected tree"));
    let expected = parse_expected_documents(tree)
        .unwrap_or_else(|e| panic!("{tag}: the expected tree cannot be read: {e}"));
    let expected = match mode {
        LoadMode::Lossless => expected,
        LoadMode::Resolved => expected
            .iter()
            .map(expand_aliases)
            .collect::<Result<_, _>>()
            .unwrap_or_else(|e| panic!("{tag}: the expected tree cannot be expanded: {e}")),
    };
    assert_documents(&docs, &expected, &tag);
}

fn valid_case(name: &str, yaml: &str, tree: Option<&str>) -> ConformanceCase {
    ConformanceCase {
        file: "hand-written".to_owned(),
        index: 0,
        name: name.to_owned(),
        yaml: yaml.to_owned(),
        fail: false,
        tree: tree.map(str::to_owned),
    }
}

#[test]
#[should_panic(expected = "case-without-tree: a valid case has no expected tree")]
fn a_valid_case_without_a_tree_fails_with_its_name() {
    assert_case(
        &valid_case("case-without-tree", "a\n", None),
        LoadMode::Lossless,
    );
}

#[test]
#[should_panic(expected = "case-with-bad-tree: the expected tree cannot be read")]
fn a_valid_case_with_an_unreadable_tree_fails_with_its_name() {
    let tree = "+STR\n+DOC\n=VAL :a\n+FOO\n-DOC\n-STR\n";
    assert_case(
        &valid_case("case-with-bad-tree", "a\n", Some(tree)),
        LoadMode::Lossless,
    );
}

#[rstest]
#[should_panic(expected = "mapping tag mismatch")]
#[case::mapping(
    "!t {a: b}\n",
    "+STR\n+DOC\n+MAP {}\n=VAL :a\n=VAL :b\n-MAP\n-DOC\n-STR\n"
)]
#[should_panic(expected = "sequence tag mismatch")]
#[case::sequence("!t [a]\n", "+STR\n+DOC\n+SEQ []\n=VAL :a\n-SEQ\n-DOC\n-STR\n")]
#[should_panic(expected = "scalar tag mismatch")]
#[case::single_quoted_scalar("!t 'a'\n", "+STR\n+DOC\n=VAL 'a\n-DOC\n-STR\n")]
fn a_tag_on_a_node_whose_tree_records_none_fails_the_comparison(
    #[case] yaml: &str,
    #[case] tree: &str,
) {
    assert_case(
        &valid_case("tag-the-tree-does-not-record", yaml, Some(tree)),
        LoadMode::Lossless,
    );
}

#[rstest]
#[case::block_mapping("a: b\n", "+MAP\n=VAL :a\n=VAL :b\n-MAP", TAG_MAP)]
#[case::flow_mapping("{a: b}\n", "+MAP {}\n=VAL :a\n=VAL :b\n-MAP", TAG_MAP)]
#[case::block_sequence("- a\n", "+SEQ\n=VAL :a\n-SEQ", TAG_SEQ)]
#[case::flow_sequence("[a]\n", "+SEQ []\n=VAL :a\n-SEQ", TAG_SEQ)]
#[case::single_quoted_scalar("'a'\n", "=VAL 'a", TAG_STR)]
#[case::double_quoted_scalar("\"a\"\n", "=VAL \"a", TAG_STR)]
#[case::literal_scalar("|\n  a\n", "=VAL |a\\n", TAG_STR)]
#[case::folded_scalar(">\n  a\n", "=VAL >a\\n", TAG_STR)]
#[case::mapping_with_the_non_specific_tag(
    "! {a: b}\n",
    "+MAP {} <!>\n=VAL :a\n=VAL :b\n-MAP",
    TAG_MAP
)]
#[case::sequence_with_the_non_specific_tag("! [a]\n", "+SEQ [] <!>\n=VAL :a\n-SEQ", TAG_SEQ)]
#[case::quoted_scalar_with_the_non_specific_tag("! 'a'\n", "=VAL <!> 'a", TAG_STR)]
#[case::plain_scalar_with_the_non_specific_tag("! 12\n", "=VAL <!> :12", TAG_STR)]
#[case::scalar_with_a_specific_tag("!!str 12\n", "=VAL <tag:yaml.org,2002:str> :12", TAG_STR)]
fn the_comparison_expects_the_tag_the_schema_resolves(
    #[case] yaml: &str,
    #[case] root: &str,
    #[case] tag: &str,
) {
    let tree = format!("+STR\n+DOC\n{root}\n-DOC\n-STR\n");
    let expected = parse_expected_documents(&tree).unwrap();
    let [document] = expected.as_slice() else {
        panic!("expected one document, got: {expected:?}");
    };
    assert_eq!(expected_tag(&document.root), Some(tag));

    assert_documents(&load(yaml).unwrap(), &expected, "hand-written");
}

#[test]
fn the_comparison_checks_no_tag_of_an_untagged_plain_scalar() {
    let expected = parse_expected_documents("+STR\n+DOC\n=VAL :12\n-DOC\n-STR\n").unwrap();
    let [document] = expected.as_slice() else {
        panic!("expected one document, got: {expected:?}");
    };
    assert_eq!(expected_tag(&document.root), None);

    // The loaded scalar is an integer, and the comparison passes.
    let loaded = load("12\n").unwrap();
    assert!(
        matches!(&loaded[0].root, Node::Scalar { tag: Some(tag), .. } if tag == TAG_INT),
        "got: {:?}",
        loaded[0].root
    );
    assert_documents(&loaded, &expected, "hand-written");
}

/// An expected tree of one document around the lines of its root node.
fn one_document(root: &str) -> String {
    format!("+STR\n+DOC\n{root}\n-DOC\n-STR\n")
}

fn expanded(tree: &str) -> Result<Vec<ExpectedDocument>, String> {
    parse_expected_documents(tree)
        .unwrap()
        .iter()
        .map(expand_aliases)
        .collect()
}

#[rstest]
#[case::an_alias_of_a_scalar(
    "+SEQ\n=VAL &a :x\n=ALI *a\n-SEQ",
    "+SEQ\n=VAL &a :x\n=VAL &a :x\n-SEQ"
)]
#[case::an_alias_of_a_mapping(
    "+SEQ\n+MAP &a\n=VAL :k\n=VAL :v\n-MAP\n=ALI *a\n-SEQ",
    "+SEQ\n+MAP &a\n=VAL :k\n=VAL :v\n-MAP\n+MAP &a\n=VAL :k\n=VAL :v\n-MAP\n-SEQ"
)]
#[case::an_alias_of_a_sequence(
    "+SEQ\n+SEQ [] &a <tag:x>\n=VAL :x\n-SEQ\n=ALI *a\n-SEQ",
    "+SEQ\n+SEQ [] &a <tag:x>\n=VAL :x\n-SEQ\n+SEQ [] &a <tag:x>\n=VAL :x\n-SEQ\n-SEQ"
)]
#[case::an_alias_as_a_mapping_key(
    "+SEQ\n=VAL &a :k\n+MAP\n=ALI *a\n=VAL :v\n-MAP\n-SEQ",
    "+SEQ\n=VAL &a :k\n+MAP\n=VAL &a :k\n=VAL :v\n-MAP\n-SEQ"
)]
#[case::an_alias_inside_a_node_that_a_later_alias_copies(
    "+SEQ\n=VAL &a :x\n+SEQ &b\n=ALI *a\n-SEQ\n=ALI *b\n-SEQ",
    "+SEQ\n=VAL &a :x\n+SEQ &b\n=VAL &a :x\n-SEQ\n+SEQ &b\n=VAL &a :x\n-SEQ\n-SEQ"
)]
#[case::an_anchor_defined_twice_with_an_alias_after_each(
    "+SEQ\n=VAL &a :1\n=ALI *a\n=VAL &a :2\n=ALI *a\n-SEQ",
    "+SEQ\n=VAL &a :1\n=VAL &a :1\n=VAL &a :2\n=VAL &a :2\n-SEQ"
)]
#[case::an_anchor_name_on_a_sequence_and_on_an_item_inside_it(
    "+SEQ []\n+SEQ [] &a\n=VAL &a :x\n-SEQ\n=ALI *a\n-SEQ",
    "+SEQ []\n+SEQ [] &a\n=VAL &a :x\n-SEQ\n=VAL &a :x\n-SEQ"
)]
#[case::an_anchor_name_on_a_sequence_and_on_a_sequence_inside_it(
    "+SEQ\n+SEQ &a\n+SEQ &a\n=VAL :x\n-SEQ\n=ALI *a\n-SEQ\n=ALI *a\n-SEQ",
    "+SEQ\n+SEQ &a\n+SEQ &a\n=VAL :x\n-SEQ\n+SEQ &a\n=VAL :x\n-SEQ\n-SEQ\n\
     +SEQ &a\n=VAL :x\n-SEQ\n-SEQ"
)]
fn an_alias_expands_to_a_copy_of_the_node_it_refers_to(
    #[case] root: &str,
    #[case] expanded_root: &str,
) {
    assert_eq!(
        expanded(&one_document(root)),
        parse_expected_documents(&one_document(expanded_root))
    );
}

#[test]
fn an_anchor_name_in_two_documents_expands_within_its_document() {
    let tree = "+STR\n+DOC\n+SEQ\n=VAL &a :1\n=ALI *a\n-SEQ\n-DOC\n\
                +DOC ---\n+SEQ\n=VAL &a :2\n=ALI *a\n-SEQ\n-DOC\n-STR\n";
    let expanded_tree = "+STR\n+DOC\n+SEQ\n=VAL &a :1\n=VAL &a :1\n-SEQ\n-DOC\n\
                         +DOC ---\n+SEQ\n=VAL &a :2\n=VAL &a :2\n-SEQ\n-DOC\n-STR\n";
    assert_eq!(expanded(tree), parse_expected_documents(expanded_tree));
}

#[rstest]
#[case::no_anchor_before_the_alias(
    "+STR\n+DOC\n+SEQ\n=ALI *a\n=VAL &a :x\n-SEQ\n-DOC\n-STR\n",
    "the alias *a has no anchor before it"
)]
#[case::the_anchor_only_in_the_document_before(
    "+STR\n+DOC\n=VAL &a :x\n-DOC\n+DOC ---\n=ALI *a\n-DOC\n-STR\n",
    "the alias *a has no anchor before it"
)]
#[case::an_alias_inside_its_own_sequence(
    "+STR\n+DOC\n+SEQ [] &a\n=ALI *a\n-SEQ\n-DOC\n-STR\n",
    "the alias *a stands inside the node it refers to"
)]
#[case::an_alias_inside_its_own_mapping(
    "+STR\n+DOC\n+MAP {} &a\n=VAL :k\n=ALI *a\n-MAP\n-DOC\n-STR\n",
    "the alias *a stands inside the node it refers to"
)]
#[case::an_alias_inside_its_own_sequence_after_an_earlier_anchor(
    "+STR\n+DOC\n+SEQ\n=VAL &a :x\n+SEQ [] &a\n=ALI *a\n-SEQ\n-SEQ\n-DOC\n-STR\n",
    "the alias *a stands inside the node it refers to"
)]
fn an_alias_without_a_node_to_copy_is_an_error_that_names_it(
    #[case] tree: &str,
    #[case] error: &str,
) {
    assert_eq!(expanded(tree), Err(error.to_owned()));
}

#[rstest]
#[should_panic(expected = "an invalid case loaded without an error")]
fn an_invalid_case_that_loads_fails_the_sweep(
    #[values(LoadMode::Lossless, LoadMode::Resolved)] mode: LoadMode,
) {
    let tree = "+STR\n+DOC\n=VAL :a\n-DOC\n-STR\n";
    let mut case = valid_case("valid-input-marked-invalid", "a\n", Some(tree));
    case.fail = true;
    assert_case(&case, mode);
}

#[test]
fn the_sweep_compares_a_resolved_tree_with_the_expanded_model() {
    let tree = "+STR\n+DOC\n+MAP\n=VAL :a\n=VAL &x :1\n=VAL :b\n=ALI *x\n-MAP\n-DOC\n-STR\n";
    let case = valid_case("alias-copy", "a: &x 1\nb: *x\n", Some(tree));
    assert_case(&case, LoadMode::Lossless);
    assert_case(&case, LoadMode::Resolved);
}

#[test]
#[should_panic(expected = "explicit_start mismatch")]
fn a_start_marker_the_tree_does_not_record_fails_the_comparison() {
    let tree = "+STR\n+DOC\n=VAL :a\n-DOC\n-STR\n";
    assert_case(
        &valid_case("start-marker", "--- a\n", Some(tree)),
        LoadMode::Lossless,
    );
}

#[test]
#[should_panic(expected = "explicit_end mismatch")]
fn an_end_marker_the_tree_does_not_record_fails_the_comparison() {
    let tree = "+STR\n+DOC\n=VAL :a\n-DOC\n-STR\n";
    assert_case(
        &valid_case("end-marker", "a\n...\n", Some(tree)),
        LoadMode::Lossless,
    );
}

// ---- Edge-case integration tests --------------------------------------------

/// LC-E1: empty YAML input produces zero documents.
#[test]
fn empty_yaml_loads_to_zero_documents() {
    let docs = load("").expect("load failed");
    assert_eq!(docs.len(), 0);
}

/// LC-E2: null scalar (bare `key:`) produces empty-string scalar value.
#[test]
fn null_scalar_produces_empty_string_value() {
    let docs = load("key:\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    match &docs[0].root {
        Node::Mapping { entries, .. } => {
            assert_eq!(entries.len(), 1);
            let (_, val) = &entries[0];
            assert!(
                matches!(val, Node::Scalar { value, style, .. }
                    if value.is_empty() && *style == ScalarStyle::Plain),
                "expected empty plain scalar, got: {val:?}"
            );
        }
        other => panic!("expected Mapping root, got: {other:?}"),
    }
}

/// LC-E3: alias node is not expanded in lossless mode.
#[test]
fn alias_not_expanded_in_lossless_mode() {
    let yaml = "a: &anchor foo\nb: *anchor\n";
    let docs = load(yaml).expect("load failed");
    assert_eq!(docs.len(), 1);
    match &docs[0].root {
        Node::Mapping { entries, .. } => {
            assert_eq!(entries.len(), 2);
            let (_, val_b) = &entries[1];
            assert!(
                matches!(val_b, Node::Alias { name, .. } if name == "anchor"),
                "expected Alias(anchor), got: {val_b:?}"
            );
        }
        other => panic!("expected Mapping root, got: {other:?}"),
    }
}

/// LC-E3b: lossless mode preserves undefined aliases as Alias nodes (no error).
/// LC-E4: undefined alias in resolved mode returns `LoadError::UndefinedAlias`.
#[test]
fn lossless_mode_preserves_undefined_alias() {
    // In lossless mode, alias resolution is deferred — undefined aliases are
    // kept as Node::Alias without error.
    let docs = load("key: *undefined\n").expect("load should succeed in lossless mode");
    assert_eq!(docs.len(), 1);
    match &docs[0].root {
        Node::Mapping { entries, .. } => {
            let (_, val) = &entries[0];
            assert!(
                matches!(val, Node::Alias { name, .. } if name == "undefined"),
                "expected Alias(undefined), got: {val:?}"
            );
        }
        other => panic!("expected Mapping, got: {other:?}"),
    }
}

#[test]
fn undefined_alias_in_resolved_mode_returns_error() {
    let result = LoaderBuilder::new()
        .resolved()
        .build()
        .load("key: *undefined\n");
    assert!(
        matches!(result, Err(LoadError::UndefinedAlias { ref name, .. }) if name == "undefined"),
        "expected UndefinedAlias, got: {result:?}"
    );
}

/// LC-E5: nesting depth limit returns `LoadError::NestingDepthLimitExceeded`.
#[test]
fn nesting_depth_limit_exceeded_returns_error() {
    // Three levels deep: a sequence containing a sequence containing a sequence.
    let yaml = "- - - value\n";
    let result = LoaderBuilder::new().max_nesting_depth(2).build().load(yaml);
    assert!(
        matches!(
            result,
            Err(LoadError::NestingDepthLimitExceeded { limit: 2, .. })
        ),
        "expected NestingDepthLimitExceeded(2), got: {result:?}"
    );
}

/// LC-E6: anchor count limit returns `LoadError::AnchorCountLimitExceeded`.
#[test]
fn anchor_count_limit_exceeded_returns_error() {
    let yaml = "&a foo: &b bar\n&c baz: qux\n";
    assert!(
        LoaderBuilder::new()
            .max_anchors(3)
            .build()
            .load(yaml)
            .is_ok(),
        "three anchors are within the limit of three"
    );
    let result = LoaderBuilder::new().max_anchors(2).build().load(yaml);
    assert!(
        matches!(
            result,
            Err(LoadError::AnchorCountLimitExceeded { limit: 2, .. })
        ),
        "expected AnchorCountLimitExceeded(2), got: {result:?}"
    );
}

/// The shape of a loaded tree in flow notation: `{a: [x]}`, an alias as `*a`,
/// an empty scalar as `~`.
pub fn shape(node: &Node<Span>) -> String {
    match node {
        Node::Scalar { value, .. } if value.is_empty() => "~".to_owned(),
        Node::Scalar { value, .. } => value.clone(),
        Node::Alias { name, .. } => format!("*{name}"),
        Node::Sequence { items, .. } => {
            let items: Vec<_> = items.iter().map(shape).collect();
            format!("[{}]", items.join(", "))
        }
        Node::Mapping { entries, .. } => {
            let pairs: Vec<_> = entries
                .iter()
                .map(|(key, value)| format!("{}: {}", shape(key), shape(value)))
                .collect();
            format!("{{{}}}", pairs.join(", "))
        }
    }
}

/// A node on the line of a `:` is a value unless it starts a block collection
/// ([194], [200]); the loader keeps the shape of the documents that load.
#[rstest]
#[case::flow_sequence_value("a: [x]\n", "{a: [x]}")]
#[case::flow_mapping_value("a: {b: c}\n", "{a: {b: c}}")]
#[case::alias_value("a: *z\n", "{a: *z}")]
#[case::flow_sequence_value_and_a_comment("a: [x] # c\n", "{a: [x]}")]
#[case::flow_key_in_an_item("- [x]: 2\n", "[{[x]: 2}]")]
#[case::flow_key_in_an_explicit_value("? a\n: [x]: 2\n", "{a: {[x]: 2}}")]
#[case::plain_key_in_an_explicit_value("? a\n: b: 2\n", "{a: {b: 2}}")]
#[case::explicit_key_in_an_explicit_value("? a\n: ? b\n  : c\n", "{a: {b: c}}")]
#[case::flow_key_below_a_key("a:\n  [x]: 2\n", "{a: {[x]: 2}}")]
#[case::anchor_line_then_a_mapping("a: &x\n  b: c\n", "{a: {b: c}}")]
#[case::question_mark_text_value("a: ?b\n", "{a: ?b}")]
#[case::two_question_marks_value("a: ??\n", "{a: ??}")]
#[case::explicit_key_in_an_item("- ? b\n", "[{b: ~}]")]
#[case::flow_mapping_key_at_the_root("{a: b}: c\n", "{{a: b}: c}")]
#[case::flow_key_and_a_tab_before_the_value("[x]:\t2\n", "{[x]: 2}")]
#[case::flow_key_and_the_line_end_after_the_colon("[x]:\r\n", "{[x]: ~}")]
fn a_node_on_the_line_of_a_colon_loads_as_a_value(#[case] input: &str, #[case] expected: &str) {
    let docs = load(input).expect("load failed");
    assert_eq!(docs.len(), 1, "{input:?}");
    assert_eq!(shape(&docs[0].root), expected, "{input:?}");
}

/// LC-E8: multi-document YAML with explicit markers produces correct document count.
#[test]
fn multi_document_yaml_with_explicit_markers() {
    let yaml = "---\nfoo\n---\nbar\n";
    let docs = load(yaml).expect("load failed");
    assert_eq!(docs.len(), 2);
    assert!(
        matches!(&docs[0].root, Node::Scalar { value, .. } if value == "foo"),
        "expected scalar 'foo', got: {:?}",
        docs[0].root
    );
    assert!(
        matches!(&docs[1].root, Node::Scalar { value, .. } if value == "bar"),
        "expected scalar 'bar', got: {:?}",
        docs[1].root
    );
}

// ---- Unit tests for tree-parser helpers -------------------------------------

#[cfg(test)]
mod tree_parser_tests {
    use super::*;

    /// TP-1: plain scalar token parsed correctly.
    #[test]
    fn plain_scalar_token_parsed_correctly() {
        let token = parse_tree_line("=VAL :hello").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::Scalar {
                    style: StyleVariant::Plain,
                    value,
                    anchor: None,
                    tag: None,
                } if value == "hello"
            ),
            "got: {token:?}"
        );
    }

    /// TP-2: single-quoted scalar token parsed correctly.
    #[test]
    fn single_quoted_scalar_token_parsed_correctly() {
        let token = parse_tree_line("=VAL 'world").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::Scalar {
                    style: StyleVariant::SingleQuoted,
                    value,
                    anchor: None,
                    tag: None,
                } if value == "world"
            ),
            "got: {token:?}"
        );
    }

    /// TP-3: double-quoted scalar token parsed correctly.
    #[test]
    fn double_quoted_scalar_token_parsed_correctly() {
        let token = parse_tree_line("=VAL \"text").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::Scalar {
                    style: StyleVariant::DoubleQuoted,
                    value,
                    anchor: None,
                    tag: None,
                } if value == "text"
            ),
            "got: {token:?}"
        );
    }

    /// TP-4: literal block scalar token parsed correctly.
    #[test]
    fn literal_block_scalar_token_parsed_correctly() {
        let token = parse_tree_line("=VAL |content").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::Scalar {
                    style: StyleVariant::Literal,
                    value,
                    ..
                } if value == "content"
            ),
            "got: {token:?}"
        );
    }

    /// TP-5: folded block scalar token parsed correctly.
    #[test]
    fn folded_block_scalar_token_parsed_correctly() {
        let token = parse_tree_line("=VAL >content").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::Scalar {
                    style: StyleVariant::Folded,
                    value,
                    ..
                } if value == "content"
            ),
            "got: {token:?}"
        );
    }

    /// TP-6: scalar with anchor parsed correctly.
    #[test]
    fn scalar_with_anchor_parsed_correctly() {
        let token = parse_tree_line("=VAL &myanchor :value").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::Scalar {
                    anchor: Some(anchor),
                    style: StyleVariant::Plain,
                    value,
                    tag: None,
                } if anchor == "myanchor" && value == "value"
            ),
            "got: {token:?}"
        );
    }

    /// TP-7: scalar with tag parsed correctly.
    #[test]
    fn scalar_with_tag_parsed_correctly() {
        let token = parse_tree_line("=VAL <tag:str> :value").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::Scalar {
                    tag: Some(tag),
                    style: StyleVariant::Plain,
                    value,
                    anchor: None,
                } if tag == "tag:str" && value == "value"
            ),
            "got: {token:?}"
        );
    }

    /// TP-8: scalar with both anchor and tag parsed correctly.
    #[test]
    fn scalar_with_anchor_and_tag_parsed_correctly() {
        let token = parse_tree_line("=VAL &a <tag:str> :val").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::Scalar {
                    anchor: Some(anchor),
                    tag: Some(tag),
                    style: StyleVariant::Plain,
                    value,
                } if anchor == "a" && tag == "tag:str" && value == "val"
            ),
            "got: {token:?}"
        );
    }

    /// TP-9: alias token parsed correctly.
    #[test]
    fn alias_token_parsed_correctly() {
        let token = parse_tree_line("=ALI *myanchor").unwrap();
        assert!(
            matches!(&token, TreeToken::Alias { name } if name == "myanchor"),
            "got: {token:?}"
        );
    }

    /// TP-10: mapping start token parsed correctly (no anchor, no tag).
    #[test]
    fn mapping_start_token_parsed_correctly() {
        let token = parse_tree_line("+MAP").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::MapStart {
                    anchor: None,
                    tag: None,
                    style: CollectionStyle::Block,
                }
            ),
            "got: {token:?}"
        );
    }

    /// TP-11: mapping start with anchor parsed correctly.
    #[test]
    fn mapping_start_with_anchor_parsed_correctly() {
        let token = parse_tree_line("+MAP &mapanchor").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::MapStart {
                    anchor: Some(a),
                    tag: None,
                    style: CollectionStyle::Block,
                } if a == "mapanchor"
            ),
            "got: {token:?}"
        );
    }

    /// TP-12: sequence start with tag parsed correctly.
    #[test]
    fn sequence_start_with_tag_parsed_correctly() {
        let token = parse_tree_line("+SEQ <tag:seq>").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::SeqStart {
                    tag: Some(t),
                    anchor: None,
                    style: CollectionStyle::Block,
                } if t == "tag:seq"
            ),
            "got: {token:?}"
        );
    }

    /// TP-13: document start line recognized.
    #[test]
    fn document_start_with_explicit_marker_recognized() {
        let token = parse_tree_line("+DOC ---").unwrap();
        assert!(
            matches!(token, TreeToken::DocStart { explicit: true }),
            "got: {token:?}"
        );
    }

    /// TP-14: document start without explicit marker recognized.
    #[test]
    fn document_start_without_marker_recognized() {
        let token = parse_tree_line("+DOC").unwrap();
        assert!(
            matches!(token, TreeToken::DocStart { explicit: false }),
            "got: {token:?}"
        );
    }

    /// TP-15: empty scalar value (null scalar).
    #[test]
    fn empty_scalar_value_parsed_correctly() {
        let token = parse_tree_line("=VAL :").unwrap();
        assert!(
            matches!(
                &token,
                TreeToken::Scalar {
                    style: StyleVariant::Plain,
                    value,
                    anchor: None,
                    tag: None,
                } if value.is_empty()
            ),
            "got: {token:?}"
        );
    }

    #[rstest]
    #[case::a_line_that_is_no_event("+STR\n+DOC\n+FOO\n-DOC\n-STR\n", "\"+FOO\"")]
    #[case::a_start_marker_with_another_suffix(
        "+STR\n+DOC --\n=VAL :a\n-DOC\n-STR\n",
        "\"+DOC --\""
    )]
    #[case::a_start_marker_with_the_end_suffix(
        "+STR\n+DOC ...\n=VAL :a\n-DOC\n-STR\n",
        "\"+DOC ...\""
    )]
    #[case::an_end_marker_with_another_suffix(
        "+STR\n+DOC\n=VAL :a\n-DOC ..\n-STR\n",
        "\"-DOC ..\""
    )]
    #[case::an_end_marker_with_the_start_suffix(
        "+STR\n+DOC\n=VAL :a\n-DOC ---\n-STR\n",
        "\"-DOC ---\""
    )]
    #[case::a_document_without_its_end(
        "+STR\n+DOC\n=VAL :a\n+DOC\n=VAL :b\n-DOC\n-STR\n",
        "expected -DOC after the node of a document, found \"+DOC\""
    )]
    #[case::a_document_without_its_end_before_the_stream_end(
        "+STR\n+DOC\n=VAL :a\n-STR\n",
        "expected -DOC after the node of a document, found \"-STR\""
    )]
    #[case::a_document_without_a_node(
        "+STR\n+DOC\n-DOC\n-STR\n",
        "expected a node, found \"-DOC\""
    )]
    #[case::a_node_between_two_documents(
        "+STR\n+DOC\n=VAL :a\n-DOC\n=VAL :b\n+DOC\n=VAL :c\n-DOC\n-STR\n",
        "expected +DOC or -STR, found \"=VAL :b\""
    )]
    #[case::a_missing_stream_start("+DOC\n=VAL :a\n-DOC\n-STR\n", "expected +STR, found \"+DOC\"")]
    #[case::an_empty_tree("", "expected +STR, found the end of the tree")]
    #[case::a_missing_stream_end(
        "+STR\n+DOC\n=VAL :a\n-DOC\n",
        "expected +DOC or -STR, found the end of the tree"
    )]
    #[case::a_line_after_the_stream_end(
        "+STR\n+DOC\n=VAL :a\n-DOC\n-STR\n+DOC\n",
        "line after -STR: \"+DOC\""
    )]
    #[case::a_collection_without_its_end(
        "+STR\n+DOC\n+SEQ\n=VAL :a\n-DOC\n-STR\n",
        "expected a node, found \"-DOC\""
    )]
    #[case::a_sequence_start_with_a_longer_name(
        "+STR\n+DOC\n+SEQX\n-SEQ\n-DOC\n-STR\n",
        "\"+SEQX\""
    )]
    #[case::a_sequence_start_with_text_after_it(
        "+STR\n+DOC\n+SEQ [] junk\n-SEQ\n-DOC\n-STR\n",
        "\"+SEQ [] junk\""
    )]
    #[case::a_mapping_start_with_text_after_it(
        "+STR\n+DOC\n+MAP junk\n-MAP\n-DOC\n-STR\n",
        "\"+MAP junk\""
    )]
    #[case::a_mapping_start_with_an_unclosed_tag(
        "+STR\n+DOC\n+MAP {} <tag:x\n-MAP\n-DOC\n-STR\n",
        "\"+MAP {} <tag:x\""
    )]
    #[case::a_mapping_start_with_the_marker_of_a_sequence(
        "+STR\n+DOC\n+MAP []\n-MAP\n-DOC\n-STR\n",
        "\"+MAP []\""
    )]
    #[case::an_alias_without_its_indicator("+STR\n+DOC\n=ALI a\n-DOC\n-STR\n", "\"=ALI a\"")]
    #[case::an_alias_without_a_name("+STR\n+DOC\n=ALI\n-DOC\n-STR\n", "\"=ALI\"")]
    #[case::a_scalar_without_a_style("+STR\n+DOC\n=VAL a\n-DOC\n-STR\n", "\"=VAL a\"")]
    fn a_tree_outside_the_notation_is_an_error_that_names_the_line(
        #[case] tree: &str,
        #[case] names: &str,
    ) {
        let error = parse_expected_documents(tree).expect_err("the tree must be rejected");
        assert!(error.contains(names), "got: {error}");
    }

    #[rstest]
    #[case::no_marker("+STR\n+DOC\n=VAL :a\n-DOC\n-STR\n", false, false)]
    #[case::start_marker("+STR\n+DOC ---\n=VAL :a\n-DOC\n-STR\n", true, false)]
    #[case::end_marker("+STR\n+DOC\n=VAL :a\n-DOC ...\n-STR\n", false, true)]
    #[case::both_markers("+STR\n+DOC ---\n=VAL :a\n-DOC ...\n-STR\n", true, true)]
    fn the_expected_model_records_the_document_markers(
        #[case] tree: &str,
        #[case] explicit_start: bool,
        #[case] explicit_end: bool,
    ) {
        let docs = parse_expected_documents(tree).unwrap();
        let [doc] = docs.as_slice() else {
            panic!("expected one document, got: {docs:?}");
        };
        assert_eq!(
            (doc.explicit_start, doc.explicit_end),
            (explicit_start, explicit_end)
        );
    }
}
