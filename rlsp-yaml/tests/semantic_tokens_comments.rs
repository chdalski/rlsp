// SPDX-License-Identifier: MIT
//
// The comment tokens of semantic highlighting stand where the parser reads
// the comments: for every case of the yaml-test-suite and every file in
// `tests/corpus/`, the comment tokens are at the spans of the comment events
// that `parse_events` yields before its first error. The documents are the
// ones a server holds for the text: the loaded ones, or none when the text
// does not load.

#![expect(missing_docs, reason = "test code")]

#[expect(
    dead_code,
    reason = "shared test support, of which this crate uses a part"
)]
mod inputs;
#[expect(
    dead_code,
    reason = "shared test support, of which this crate uses a part"
)]
mod suite_cases;

use inputs::{corpus_files, corpus_source, suite_files};
use rlsp_yaml::analysis::semantic_tokens::{absolute_tokens, legend};
use rlsp_yaml_parser::{Event, LineIndex, load, parse_events};
use tower_lsp::lsp_types::SemanticTokenType;

/// A comment as 0-based line, start column and length in code points.
type Comment = (u32, u32, u32);

/// The comments the parser reads in `text` before its first error.
fn comments_read(text: &str) -> Vec<Comment> {
    let idx = LineIndex::new(text);
    parse_events(text)
        .map_while(Result::ok)
        .filter_map(|(event, span)| {
            matches!(event, Event::Comment { .. }).then(|| {
                let (line, start) = idx.line_column(span.start);
                let (_, end) = idx.line_column(span.end);
                (line - 1, start, end - start)
            })
        })
        .collect()
}

/// The comment tokens of `text`, in the order of the token list.
fn comment_tokens(text: &str) -> Vec<Comment> {
    let comment_type = legend()
        .token_types
        .iter()
        .position(|token_type| *token_type == SemanticTokenType::COMMENT)
        .and_then(|index| u32::try_from(index).ok());
    let docs = load(text).unwrap_or_default();
    absolute_tokens(&docs, text)
        .into_iter()
        .filter(|token| Some(token.token_type) == comment_type)
        .map(|token| (token.line, token.start, token.length))
        .collect()
}

#[test]
fn comment_tokens_stand_at_the_comments_the_parser_reads() {
    let suite = suite_files().into_iter().flat_map(|path| {
        suite_cases::load_cases_from_file(&path)
            .into_iter()
            .map(|case| {
                (
                    format!("{}[{}] {}", case.file, case.index, case.name),
                    case.yaml,
                )
            })
    });
    let corpus = corpus_files().into_iter().map(|path| {
        (
            corpus_source(&path),
            std::fs::read_to_string(&path).unwrap_or_default(),
        )
    });

    let mut inputs = 0;
    let mut comments = 0;
    for (source, text) in suite.chain(corpus) {
        let expected = comments_read(&text);
        assert_eq!(comment_tokens(&text), expected, "{source}");
        inputs += 1;
        comments += expected.len();
    }
    // The sweep proves nothing if the inputs are not found or hold no comment.
    assert!(inputs > 300, "inputs found: {inputs}");
    assert!(comments > 100, "comments found: {comments}");
}
