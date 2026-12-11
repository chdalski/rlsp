// SPDX-License-Identifier: MIT
//
// Every `Comment` event of a stream that loads is stored in the AST, once:
// the comment count of the event stream equals the number of comments in the
// `Document` fields and on the nodes of the lossless AST.  Checked on every
// yaml-test-suite input that loads and has a document; a stream that holds
// only comments has no document to keep them.
//
// Every document also holds the span of each of its comments, once
// (`Document::comment_spans`): the spans of all documents of a stream, in
// order, are the spans of its `Comment` events.

use std::path::PathBuf;
use std::time::Duration;

use rlsp_yaml_parser::loader::LoaderBuilder;
use rlsp_yaml_parser::{Document, Event, LoadError, Node, Span, load, parse_events};
use rstest::rstest;

use super::load_cases_from_file;

fn comments_on_nodes(node: &Node<Span>) -> usize {
    let own = node.leading_comments().len() + usize::from(node.trailing_comment().is_some());
    let nested = match node {
        Node::Mapping { entries, .. } => entries
            .iter()
            .map(|(key, value)| comments_on_nodes(key) + comments_on_nodes(value))
            .sum(),
        Node::Sequence { items, .. } => items.iter().map(comments_on_nodes).sum(),
        Node::Scalar { .. } | Node::Alias { .. } => 0,
    };
    own + nested
}

/// `None` when `yaml` does not load or has no document; otherwise the number
/// of comment events and the number of stored comments.
fn event_and_stored_comments(yaml: &str) -> Option<(usize, usize)> {
    let docs = load(yaml).ok().filter(|docs| !docs.is_empty())?;
    let events = parse_events(yaml)
        .filter(|item| matches!(item, Ok((Event::Comment { .. }, _))))
        .count();
    let stored = docs
        .iter()
        .map(|doc| {
            doc.prefix_comments.len()
                + doc.comments.len()
                + doc.end_comments.len()
                + doc.after_end_comments.len()
                + comments_on_nodes(&doc.root)
        })
        .sum();
    Some((events, stored))
}

/// Returns the number of comments compared.
fn assert_every_comment_is_stored(yaml: &str, tag: &str) -> usize {
    let Some((events, stored)) = event_and_stored_comments(yaml) else {
        return 0;
    };
    assert_eq!(stored, events, "comments stored vs comment events: {tag}");
    events
}

#[rstest]
#[timeout(Duration::from_secs(5))]
pub fn every_comment_in_suite_is_stored_in_the_ast(
    #[files("../tests/yaml-test-suite/src/*.yaml")] path: PathBuf,
) {
    for case in &load_cases_from_file(&path) {
        let tag = format!("{}[{}] {}", case.file, case.index, case.name);
        assert_every_comment_is_stored(&case.yaml, &tag);
    }
}

// The sweep must not pass by comparing nothing.
#[test]
fn comment_storage_sweep_compares_many_comments_in_the_suite() {
    let dir = std::path::Path::new("../tests/yaml-test-suite/src");
    let mut compared = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        for case in &load_cases_from_file(&entry.unwrap().path()) {
            compared += assert_every_comment_is_stored(&case.yaml, &case.name);
        }
    }
    assert!(compared > 50, "only {compared} comments were compared");
}

// Inputs for the positions the suite does not cover.
#[rstest]
#[case::double_quoted_value("a: \"q\" # c\n")]
#[case::key_without_value("k: # c\n")]
#[case::block_header("a: | # c\n  t\n")]
#[case::directives("%YAML 1.2 # c\n---\na: 1\n")]
#[case::document_end("a: 1\n... # c\n")]
#[case::between_documents("a: 1\n# d\n...\n# e\n---\nb: 2\n")]
#[case::mixed("%YAML 1.2 # a\n---  # b\nk: &x # c\n  - \"q\" # d\n  - | # e\n    t\n... # f\n")]
fn every_comment_in_explicit_inputs_is_stored(#[case] yaml: &str) {
    assert!(assert_every_comment_is_stored(yaml, yaml) > 0);
}

// ---- Comment spans ----

fn load_resolved(yaml: &str) -> Result<Vec<Document<Span>>, LoadError> {
    LoaderBuilder::new().resolved().build().load(yaml)
}

fn comment_event_spans(yaml: &str) -> Vec<Span> {
    parse_events(yaml)
        .filter_map(|item| match item {
            Ok((Event::Comment { .. }, span)) => Some(span),
            _ => None,
        })
        .collect()
}

fn comment_texts(doc: &Document<Span>) -> usize {
    doc.prefix_comments.len()
        + doc.comments.len()
        + doc.end_comments.len()
        + doc.after_end_comments.len()
        + comments_on_nodes(&doc.root)
}

fn spans_per_document(docs: &[Document<Span>]) -> Vec<Vec<Span>> {
    docs.iter()
        .map(|doc| doc.comment_spans().to_vec())
        .collect()
}

/// The span of the one comment `comment` in `yaml`.
fn span_of(yaml: &str, comment: &str) -> Span {
    let start = yaml.find(comment).unwrap();
    assert_eq!(yaml.matches(comment).count(), 1, "{comment} is unique");
    Span {
        start: u32::try_from(start).unwrap(),
        end: u32::try_from(start + comment.len()).unwrap(),
    }
}

/// Returns the number of spans compared; 0 when `docs` holds no document.
fn assert_spans_are_the_comment_events(docs: &[Document<Span>], yaml: &str, tag: &str) -> usize {
    if docs.is_empty() {
        return 0;
    }
    let stored: Vec<Span> = docs
        .iter()
        .flat_map(|doc| doc.comment_spans().iter().copied())
        .collect();
    assert_eq!(stored, comment_event_spans(yaml), "comment spans: {tag}");
    for (index, doc) in docs.iter().enumerate() {
        assert_eq!(
            doc.comment_spans().len(),
            comment_texts(doc),
            "spans vs comment texts of document {index}: {tag}"
        );
    }
    stored.len()
}

/// Checks `yaml` in lossless and in resolved mode, where it loads.
fn assert_spans_in_both_modes(yaml: &str, tag: &str) -> usize {
    [load(yaml), load_resolved(yaml)]
        .into_iter()
        .flatten()
        .map(|docs| assert_spans_are_the_comment_events(&docs, yaml, tag))
        .sum()
}

#[rstest]
#[timeout(Duration::from_secs(5))]
pub fn every_comment_span_in_suite_is_stored_in_its_document(
    #[files("../tests/yaml-test-suite/src/*.yaml")] path: PathBuf,
) {
    for case in &load_cases_from_file(&path) {
        let tag = format!("{}[{}] {}", case.file, case.index, case.name);
        assert_spans_in_both_modes(&case.yaml, &tag);
    }
}

// The sweep must not pass by comparing nothing.
#[test]
fn comment_span_sweep_compares_many_spans_in_the_suite() {
    let dir = std::path::Path::new("../tests/yaml-test-suite/src");
    let mut compared = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        for case in &load_cases_from_file(&entry.unwrap().path()) {
            compared += assert_spans_in_both_modes(&case.yaml, &case.name);
        }
    }
    assert!(compared > 100, "only {compared} spans were compared");
}

const REGIONS: &str = concat!(
    "# c0\n",           // before the first `---`
    "%YAML 1.2 # c1\n", // on a directive line
    "--- # c2\n",       // on the `---` line
    "a: 1\n",
    "---\n",
    "b: 2 # c3\n", // in the body of the second document
    "---\n",
    "c: 3\n",
    "# c4\n", // in the body of the third document
    "...\n",
    "# c5\n", // between `...` and the next `---`
    "---\n",
    "d: 4\n",
    "...\n",
    "# c6\n", // after the last `...`
);

// A document owns the comments from the end of the document before it to its
// own end; the last one also owns those after its `...`.
#[rstest]
#[case::lossless(load(REGIONS))]
#[case::resolved(load_resolved(REGIONS))]
fn comment_span_of_every_region_is_in_the_document_that_owns_it(
    #[case] docs: Result<Vec<Document<Span>>, LoadError>,
) {
    let at = |comment| span_of(REGIONS, comment);
    assert_eq!(
        spans_per_document(&docs.unwrap()),
        vec![
            vec![at("# c0"), at("# c1"), at("# c2")],
            vec![at("# c3")],
            vec![at("# c4")],
            vec![at("# c5"), at("# c6")],
        ]
    );
}

#[test]
fn comment_after_the_last_document_without_an_end_marker_is_in_that_document() {
    let yaml = "a: 1\n---\nb: 2\n# tail\n";
    assert_eq!(
        spans_per_document(&load(yaml).unwrap()),
        vec![vec![], vec![span_of(yaml, "# tail")]]
    );
}

#[test]
fn stream_of_many_documents_stores_every_comment_span_once() {
    const DOCUMENTS: usize = 40;
    // Two digits, so that no comment is the start of another one.
    let yaml = (10..10 + DOCUMENTS)
        .map(|n| format!("--- # start {n}\nk: v # value {n}\n# end {n}\n"))
        .collect::<Vec<_>>()
        .concat();
    let docs = load(&yaml).unwrap();
    let expected: Vec<Vec<Span>> = (10..10 + DOCUMENTS)
        .map(|n| {
            vec![
                span_of(&yaml, &format!("# start {n}")),
                span_of(&yaml, &format!("# value {n}")),
                span_of(&yaml, &format!("# end {n}")),
            ]
        })
        .collect();
    assert_eq!(spans_per_document(&docs), expected);
    let total: usize = docs.iter().map(|doc| doc.comment_spans().len()).sum();
    assert_eq!(total, comment_event_spans(&yaml).len());
    assert_eq!(total, 3 * DOCUMENTS);
}

// Expanding an alias copies nodes, not comment spans: the spans stay one per
// comment of the text, however often an anchor with comments is used.
#[rstest]
#[case::anchor_with_comments_used_four_times(
    "a: &x # c1\n  # c2\n  - 1 # c3\nb: [*x, *x, *x]\nc: *x\n",
    3
)]
#[case::aliases_of_aliases(
    "a: &a [x, x] # c1\nb: &b [*a, *a] # c2\nc: &c [*b, *b] # c3\nd: [*c, *c] # c4\n",
    4
)]
fn alias_expansion_does_not_multiply_comment_spans(#[case] yaml: &str, #[case] comments: usize) {
    let events = comment_event_spans(yaml);
    assert_eq!(events.len(), comments);
    for docs in [load(yaml).unwrap(), load_resolved(yaml).unwrap()] {
        let stored: Vec<Span> = docs
            .iter()
            .flat_map(|doc| doc.comment_spans().iter().copied())
            .collect();
        assert_eq!(stored, events);
    }
}

// A text that does not load yields no documents, so no spans either.
#[rstest]
#[case::nesting_limit(format!("# a\n# b\n{}\n", "[".repeat(300)))]
#[case::syntax_error("# a\n# b\na: b: c\n".to_owned())]
fn text_with_comments_that_fails_to_load_is_an_error(#[case] yaml: String) {
    assert!(load(&yaml).is_err());
    assert!(load_resolved(&yaml).is_err());
}

#[test]
fn stream_of_comments_only_has_no_document_for_its_spans() {
    assert!(load("# a\n  # b\n").unwrap().is_empty());
}
