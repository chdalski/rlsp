// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{CollectionStyle, LineIndex, Span};
use tower_lsp::lsp_types::{Position, Range, SelectionRange};

use crate::lsp_util::span_to_lsp;

/// Compute selection ranges for the given YAML documents and cursor positions.
///
/// Returns one entry per position, in the order of `positions`, as the
/// protocol pairs `result[i]` with `positions[i]`. A position with a node gets
/// a chain that expands from the innermost range to the document root. A
/// position without one (a comment line, a document separator, a position past
/// the document, or no document at all) gets `None`: the caller answers the
/// empty range at the position the client sent, which this function cannot
/// know when it was converted on the way in.
/// Returns an empty `Vec` if `positions` is empty.
#[must_use]
pub fn selection_ranges(
    docs: &[Document<Span>],
    positions: &[Position],
) -> Vec<Option<SelectionRange>> {
    positions
        .iter()
        .map(|pos| selection_range_for_position(docs, *pos))
        .collect()
}

/// Build a `SelectionRange` chain for a single cursor position.
fn selection_range_for_position(
    docs: &[Document<Span>],
    position: Position,
) -> Option<SelectionRange> {
    let line = position.line as usize;
    let col = position.character as usize;

    // Find the document whose root span contains this cursor position.
    // Pos convention: line is 1-based, column is 0-based.
    let (doc, doc_root) = docs
        .iter()
        .map(|d| (d, span_to_lsp(node_span(&d.root), d.line_index())))
        .find(|(_, root)| line >= root.start.line as usize && line <= root.end.line as usize)?;

    let idx = doc.line_index();

    // Collect ancestor spans innermost-first from the AST walk
    let mut ancestor_spans: Vec<Span> = Vec::new();
    collect_ancestor_spans(&doc.root, line, col, &mut ancestor_spans, idx);

    if ancestor_spans.is_empty() {
        return None;
    }

    // Chain ranges innermost-first, the document root last. The walk matches
    // by line, so a range can miss the cursor's column; those are dropped, as
    // the protocol requires every range of the chain to contain the position.
    // Wrap outermost-first so that the innermost range ends up on top.
    ancestor_spans
        .iter()
        .map(|span| span_to_lsp(*span, idx))
        // Avoid emitting the doc root twice
        .filter(|range| *range != doc_root)
        .chain(std::iter::once(doc_root))
        .filter(|range| range_contains(range, position))
        .rev()
        .fold(None, |parent, range| {
            Some(SelectionRange {
                range,
                parent: parent.map(Box::new),
            })
        })
}

/// Whether `position` lies between the start and the end of `range`, both
/// included. Compares lines first, then columns.
fn range_contains(range: &Range, position: Position) -> bool {
    range.start <= position && position <= range.end
}

/// Extract the `Span` (loc) from a `Node<Span>`.
const fn node_span(node: &Node<Span>) -> Span {
    match node {
        Node::Scalar { loc, .. }
        | Node::Mapping { loc, .. }
        | Node::Sequence { loc, .. }
        | Node::Alias { loc, .. } => *loc,
    }
}

/// The 0-based line and the column in code points of a byte offset.
fn line_and_column(offset: u32, idx: &LineIndex) -> (usize, usize) {
    let (line, col) = idx.line_column(offset);
    (line.saturating_sub(1) as usize, col as usize)
}

/// The widest collection whose siblings [`containing_sibling`] scans.
const SCANNED_SIBLINGS: usize = 8;

/// The start and the end of a sibling, each as 0-based line and column.
type Resolved = ((usize, usize), (usize, usize));

/// The sibling that holds the cursor, with the positions resolved to find it.
struct ContainingSibling {
    index: usize,
    resolved: Resolved,
}

/// The sibling that holds the cursor, between its start and its end, both
/// included. Siblings are in document order, so the last one that starts at or
/// before the cursor is the only candidate.
///
/// A collection of at most [`SCANNED_SIBLINGS`] siblings is scanned from its
/// first sibling, which resolves fewer positions than a search on the usual
/// small mapping. A wider one is searched by halving: a scan would cost time
/// with the square of the width of a flow collection on one line, where every
/// column lookup counts the line again, and the limit bounds that to a
/// constant number of lookups.
fn containing_sibling<T>(
    siblings: &[T],
    span_of: impl Fn(&T) -> Span,
    line: usize,
    col: usize,
    idx: &LineIndex,
) -> Option<ContainingSibling> {
    let starts_at_or_before_cursor =
        |sibling: &T| line_and_column(span_of(sibling).start, idx) <= (line, col);
    let (index, start) = if siblings.len() <= SCANNED_SIBLINGS {
        siblings
            .iter()
            .map(|sibling| line_and_column(span_of(sibling).start, idx))
            .take_while(|start| *start <= (line, col))
            .enumerate()
            .last()?
    } else {
        let index = siblings
            .partition_point(starts_at_or_before_cursor)
            .checked_sub(1)?;
        let start = line_and_column(span_of(siblings.get(index)?).start, idx);
        (index, start)
    };
    let end = line_and_column(span_of(siblings.get(index)?).end, idx);
    (end >= (line, col)).then_some(ContainingSibling {
        index,
        resolved: (start, end),
    })
}

/// The siblings in the order the walk tries them: the one at `containing`
/// first, with the start and end that [`containing_sibling`] resolved,
/// because a block collection ends at the start of the next sibling and flow
/// siblings share a line, so an earlier sibling can hold the cursor's line
/// without holding the cursor. The others follow in document order, each
/// sibling once, without positions.
fn sibling_order<T>(
    siblings: &[T],
    containing: Option<ContainingSibling>,
) -> impl Iterator<Item = (&T, Option<Resolved>)> {
    let first = containing.as_ref().map(|found| found.index);
    containing
        .into_iter()
        .map(|found| (found.index, Some(found.resolved)))
        .chain(
            (0..siblings.len())
                .filter(move |index| Some(*index) != first)
                .map(|index| (index, None)),
        )
        .filter_map(|(index, resolved)| Some((siblings.get(index)?, resolved)))
}

/// Recursively collect ancestor spans for the cursor, innermost-first.
///
/// `rlsp-yaml-parser` Pos convention: line is 1-based, column is 0-based.
/// LSP Position: both 0-based.
///
/// Container nodes (Mapping, Sequence) carry full spans from the loader
/// (start from the opening token, end from the closing token), so `node.loc`
/// is used directly without any recursive child-span fallback.
fn collect_ancestor_spans(
    node: &Node<Span>,
    line: usize,
    col: usize,
    ancestor_spans: &mut Vec<Span>,
    idx: &LineIndex,
) {
    let depth_before = ancestor_spans.len();

    match node {
        Node::Mapping { entries, .. } => {
            let containing = containing_sibling(
                entries,
                |(key, value)| Span {
                    start: node_span(key).start,
                    end: node_span(value).end,
                },
                line,
                col,
                idx,
            );
            for ((key, value), resolved) in sibling_order(entries, containing) {
                let key_span = node_span(key);
                let val_end = node_span(value).end;
                let ((key_line_0, key_start_col), (entry_end_line_0, _)) =
                    resolved.unwrap_or_else(|| {
                        (
                            line_and_column(key_span.start, idx),
                            line_and_column(val_end, idx),
                        )
                    });

                if line < key_line_0 || line > entry_end_line_0 {
                    continue;
                }

                // Recurse into value first (innermost wins)
                collect_ancestor_spans(value, line, col, ancestor_spans, idx);
                if ancestor_spans.len() > depth_before {
                    let entry_span = Span {
                        start: key_span.start,
                        end: val_end,
                    };
                    // An entry whose key is empty at the end of its value has
                    // the range of the value, which is pushed already.
                    if ancestor_spans.last() != Some(&entry_span) {
                        ancestor_spans.push(entry_span);
                    }
                    break;
                }

                // Check if cursor is on the key itself
                let key_end_col = idx.line_column(key_span.end).1 as usize;
                if key_line_0 == line && col >= key_start_col && col <= key_end_col {
                    ancestor_spans.push(key_span);
                    let entry_span = Span {
                        start: key_span.start,
                        end: val_end,
                    };
                    // An entry whose value is empty at the end of its key has
                    // the range of the key, which is pushed already.
                    if entry_span != key_span {
                        ancestor_spans.push(entry_span);
                    }
                    break;
                }

                // Cursor is within the entry's line range but not in key or value
                if key_line_0 == line {
                    ancestor_spans.push(Span {
                        start: key_span.start,
                        end: val_end,
                    });
                    break;
                }
            }
        }
        Node::Sequence { items, .. } => {
            let containing = containing_sibling(items, node_span, line, col, idx);
            for (item, resolved) in sibling_order(items, containing) {
                let item_span = node_span(item);
                let ((start_line_0, start_col), (end_line_0, _)) = resolved.unwrap_or_else(|| {
                    (
                        line_and_column(item_span.start, idx),
                        line_and_column(item_span.end, idx),
                    )
                });

                if line < start_line_0 || line > end_line_0 {
                    continue;
                }

                collect_ancestor_spans(item, line, col, ancestor_spans, idx);
                if ancestor_spans.len() > depth_before {
                    // A single pair of a flow sequence has the range of its
                    // entry, which the walk of the mapping pushed already.
                    let repeats_the_entry = matches!(
                        item,
                        Node::Mapping {
                            style: CollectionStyle::Flow,
                            ..
                        }
                    ) && ancestor_spans.last() == Some(&item_span);
                    if !repeats_the_entry {
                        ancestor_spans.push(item_span);
                    }
                    break;
                }

                // Leaf item — cursor is within its line range
                if col >= start_col {
                    ancestor_spans.push(item_span);
                    break;
                }
            }
        }
        Node::Scalar { loc, .. } | Node::Alias { loc, .. } => {
            let (start_line_0, start_col) = line_and_column(loc.start, idx);
            let end_line_0 = idx.line_column(loc.end).0.saturating_sub(1) as usize;
            if line >= start_line_0 && line <= end_line_0 && col >= start_col {
                ancestor_spans.push(*loc);
            }
        }
    }
}

#[cfg(test)]
#[expect(clippy::cast_possible_truncation, reason = "test code")]
mod tests {
    use std::fmt::Write as _;

    use rstest::rstest;

    use super::*;
    use crate::test_utils::parse_docs as parse_docs_inner;

    #[expect(clippy::unnecessary_wraps, reason = "callers use Option API")]
    fn parse_docs(text: &str) -> Option<Vec<Document<Span>>> {
        Some(parse_docs_inner(text))
    }

    fn pos(line: u32, character: u32) -> Position {
        Position::new(line, character)
    }

    /// The chains of positions that all lie on a node.
    fn chains(docs: &[Document<Span>], positions: &[Position]) -> Vec<SelectionRange> {
        selection_ranges(docs, positions)
            .into_iter()
            .map(|chain| chain.expect("a node at the position"))
            .collect()
    }

    // ---- Basic expansion tests ----

    #[test]
    fn should_return_value_range_expanding_to_key_value_then_document() {
        let text = "key: value\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(0, 6)]);

        assert_eq!(
            result.len(),
            1,
            "should return one SelectionRange per position"
        );
        let sr = &result[0];
        assert_eq!(sr.range.start.line, 0);
        assert!(
            sr.parent.is_some(),
            "should have a parent range (key-value pair)"
        );
        let parent = sr.parent.as_ref().expect("parent");
        assert_eq!(parent.range.start.line, 0);
        assert!(
            parent.parent.is_some(),
            "should have a grandparent range (document root)"
        );
    }

    #[test]
    fn should_return_key_range_expanding_to_key_value_then_document() {
        let text = "key: value\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(0, 1)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        assert_eq!(sr.range.start.line, 0);
        assert!(sr.parent.is_some(), "should have parent (key-value pair)");
        let parent = sr.parent.as_ref().expect("parent");
        assert_eq!(parent.range.start.line, 0);
        assert!(
            parent.parent.is_some(),
            "should have grandparent (document root)"
        );
    }

    #[test]
    fn should_return_sequence_item_expanding_to_sequence_then_document() {
        let text = "items:\n  - one\n  - two\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(1, 5)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        assert_eq!(sr.range.start.line, 1);
        assert!(sr.parent.is_some(), "should have parent (sequence)");
        assert!(
            sr.parent.as_ref().expect("parent").parent.is_some(),
            "should have grandparent (document root)"
        );
    }

    #[test]
    fn should_handle_nested_mapping() {
        let text = "server:\n  host: localhost\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(1, 8)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        assert_eq!(sr.range.start.line, 1);
        assert!(sr.parent.is_some(), "should have parent (host: localhost)");
        let parent = sr.parent.as_ref().expect("parent");
        // Grandparent is the server mapping, which is also the doc root — no further parent.
        assert!(
            parent.parent.is_some(),
            "should have grandparent (server mapping = doc root)"
        );
    }

    #[test]
    fn should_handle_multiple_positions() {
        let text = "name: Alice\nage: 30\n";
        let docs = parse_docs(text);
        let positions = [pos(0, 6), pos(1, 5)];
        let result = chains(docs.as_deref().unwrap_or(&[]), &positions);

        assert_eq!(
            result.len(),
            2,
            "should return one SelectionRange per position"
        );
        assert_eq!(result[0].range.start.line, 0);
        assert_eq!(result[1].range.start.line, 1);
    }

    #[test]
    fn should_handle_sequence_of_mappings() {
        let text = "users:\n  - name: Alice\n    age: 30\n  - name: Bob\n    age: 25\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(1, 10)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        assert_eq!(sr.range.start.line, 1);
        assert!(sr.parent.is_some(), "should have parent (name: Alice)");
    }

    #[test]
    fn should_scope_selection_to_current_document_in_multi_doc_yaml() {
        let text = "doc1key: value1\n---\ndoc2key: value2\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(2, 0)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        let mut outermost = sr;
        while let Some(ref p) = outermost.parent {
            outermost = p;
        }
        assert!(
            outermost.range.start.line >= 2,
            "outermost range should be scoped to the second document (start >= line 2), \
             got start line {}",
            outermost.range.start.line
        );
    }

    #[test]
    fn should_handle_first_document_in_multi_doc_yaml() {
        let text = "doc1key: value1\n---\ndoc2key: value2\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(0, 0)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        let mut outermost = sr;
        while let Some(ref p) = outermost.parent {
            outermost = p;
        }
        assert!(
            outermost.range.end.line <= 1,
            "outermost range should not cross the --- separator (end line must be <= 1), \
             got end line {}",
            outermost.range.end.line
        );
    }

    // ---- Safety / edge case tests ----

    #[test]
    fn should_handle_empty_positions_slice() {
        let text = "key: value\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[]);
        assert!(
            result.is_empty(),
            "should return empty Vec for empty positions slice"
        );
        assert!(selection_ranges(&[], &[]).is_empty());
    }

    #[test]
    fn should_not_panic_on_deeply_nested_yaml_ast_walk() {
        // Build 64 levels of nesting (kept modest for stack safety in debug builds).
        let mut text = String::new();
        for i in 0..64usize {
            let indent = "  ".repeat(i);
            writeln!(text, "{indent}l{i}:").unwrap();
        }
        let leaf_indent = "  ".repeat(64);
        writeln!(text, "{leaf_indent}leaf: deep").unwrap();

        let docs = parse_docs(&text);
        let result = chains(
            docs.as_deref().unwrap_or(&[]),
            &[pos(64, leaf_indent.len() as u32)],
        );

        let mut depth = 0usize;
        if let Some(sr) = result.first() {
            let mut current = sr;
            while let Some(ref p) = current.parent {
                depth += 1;
                current = p;
                assert!(
                    depth <= 200,
                    "parent chain should be bounded (not infinite)"
                );
            }
        }
    }

    // ---- Additional coverage tests ----

    #[test]
    fn should_scope_document_end_at_dot_dot_dot_terminator() {
        let text = "key: value\n...\nafter: end\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(0, 5)]);

        if let Some(sr) = result.first() {
            let mut outermost = sr;
            while let Some(ref p) = outermost.parent {
                outermost = p;
            }
            assert!(
                outermost.range.end.line <= 1,
                "document root should end at or before '...', got end line {}",
                outermost.range.end.line
            );
        }
    }

    #[test]
    fn should_handle_single_line_document() {
        let text = "key: value";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(0, 5)]);
        if let Some(sr) = result.first() {
            let mut outermost = sr;
            while let Some(ref p) = outermost.parent {
                outermost = p;
            }
            assert_eq!(outermost.range.start.line, outermost.range.end.line);
        }
    }

    #[test]
    fn should_correctly_find_document_for_line_after_separator() {
        let text = "a: 1\n---\nb: 2\n---\nc: 3\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(4, 3)]);
        if let Some(sr) = result.first() {
            let mut outermost = sr;
            while let Some(ref p) = outermost.parent {
                outermost = p;
            }
            assert!(
                outermost.range.start.line >= 4,
                "outermost range should be scoped to third document, got start line {}",
                outermost.range.start.line
            );
        }
    }

    // ---- Tests for real-span traversal (containers have correct spans after loader fix) ----

    /// nested mapping value selection produces correct line bounds.
    ///
    /// With real container spans, `node.loc` is used directly; no recursive
    /// `effective_start`/`effective_end` fallback is needed.
    #[test]
    fn nested_mapping_value_selection_has_correct_line_bounds() {
        let text = "server:\n  host: localhost\n  port: 8080\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(2, 8)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        assert_eq!(
            sr.range.start.line, 2,
            "innermost should be on line 2 (port value)"
        );

        let parent = sr
            .parent
            .as_ref()
            .expect("should have parent (port: 8080 entry)");
        assert_eq!(
            parent.range.start.line, 2,
            "entry range should start on line 2"
        );

        let grandparent = parent
            .parent
            .as_ref()
            .expect("should have grandparent (server mapping)");
        assert!(
            grandparent.range.start.line <= 1,
            "server mapping should start at line 0 or 1, got {}",
            grandparent.range.start.line
        );
    }

    /// sequence item selection produces correct line bounds.
    ///
    /// Sequence items were the primary consumer of `effective_start`/`effective_end`
    /// for zero-span containers. With real spans, direct `node.loc` access suffices.
    #[test]
    fn sequence_item_selection_has_correct_line_bounds() {
        let text = "items:\n  - alpha\n  - beta\n  - gamma\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(3, 5)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        assert_eq!(
            sr.range.start.line, 3,
            "innermost should be on line 3 (gamma)"
        );

        assert!(
            sr.parent.is_some(),
            "should have parent covering sequence items"
        );
        assert!(
            sr.parent.as_ref().expect("parent").parent.is_some(),
            "should have at least three levels of parent chain"
        );
    }

    /// cursor on key of nested mapping expands correctly.
    ///
    /// `collect_ancestor_spans` key-detection logic must work after replacing
    /// `effective_end(value).unwrap_or(key_span.end)` with direct `node.loc.end`.
    #[test]
    fn cursor_on_key_of_nested_mapping_expands_correctly() {
        let text = "outer:\n  inner: leaf\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(1, 2)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        // Innermost: the `inner` key span
        assert_eq!(sr.range.start.line, 1, "key span should be on line 1");

        let parent = sr
            .parent
            .as_ref()
            .expect("should have parent (inner: leaf entry)");
        assert_eq!(
            parent.range.start.line, 1,
            "entry range should start at line 1"
        );

        let grandparent = parent.parent.as_ref().expect("should have grandparent");
        assert!(
            grandparent.range.start.line <= 1,
            "outer mapping parent should start at line 0 or 1, got {}",
            grandparent.range.start.line
        );
    }

    /// three-level nesting produces at least 4 levels in the selection chain.
    #[test]
    fn deeply_nested_sequence_selection_chain_depth() {
        let text = "list:\n  - nested:\n      - leaf\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(2, 8)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];

        let mut depth = 1usize;
        let mut current = sr;
        while let Some(ref p) = current.parent {
            depth += 1;
            current = p;
        }
        assert!(
            depth >= 4,
            "expected at least 4 levels in selection chain, got {depth}"
        );
    }

    /// regression: top-level key:value selection has exact line 0 bounds.
    #[test]
    fn regression_value_range_start_line_is_zero_for_top_level_key() {
        let text = "key: value\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(0, 6)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        assert_eq!(sr.range.start.line, 0, "value range start should be line 0");
        assert_eq!(sr.range.end.line, 0, "value range end should be line 0");

        let parent = sr
            .parent
            .as_ref()
            .expect("should have parent (key-value entry)");
        assert_eq!(
            parent.range.start.line, 0,
            "entry range start should be line 0"
        );
        assert_eq!(parent.range.end.line, 0, "entry range end should be line 0");
    }

    /// regression: nested mapping selection has correct grandparent line.
    ///
    /// With real container spans, the outer `server` mapping now has a proper span
    /// that covers both lines. The grandparent range should start at line 0.
    #[test]
    fn regression_nested_mapping_host_line_is_one() {
        let text = "server:\n  host: localhost\n";
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[pos(1, 8)]);

        assert_eq!(result.len(), 1);
        let sr = &result[0];
        assert_eq!(
            sr.range.start.line, 1,
            "value (localhost) should be on line 1"
        );
        assert_eq!(sr.range.end.line, 1, "value end should also be line 1");

        let parent = sr
            .parent
            .as_ref()
            .expect("should have parent (host: localhost)");
        assert_eq!(parent.range.start.line, 1, "entry should start on line 1");

        let grandparent = parent
            .parent
            .as_ref()
            .expect("should have grandparent (server mapping = doc root)");
        assert_eq!(
            grandparent.range.start.line, 0,
            "server mapping should start at line 0 (has real span now)"
        );
        // grandparent IS the doc root (the server mapping is the top-level node);
        // no further parent is expected.
    }

    // ---- Regression cases (AST-based scoping) ----

    #[rstest]
    #[case::key_expands_to_entry_to_mapping_to_root(
        "server:\n  host: localhost\n  port: 8080\n",
        pos(1, 2)
    )]
    #[case::nested_leaf_scalar_produces_full_chain(
        "outer:\n  inner:\n    leaf: deep\n",
        pos(2, 10)
    )]
    #[case::multi_doc_cursor_in_doc2_excludes_doc1_ranges(
        "doc1key: value1\n---\ndoc2key: value2\n",
        pos(2, 0)
    )]
    fn selection_ranges_regression(#[case] text: &str, #[case] position: Position) {
        let docs = parse_docs(text);
        let result = chains(docs.as_deref().unwrap_or(&[]), &[position]);

        match position {
            // case (a): key expands to entry → mapping → doc root; at least 4 levels
            p if p == pos(1, 2) && text.starts_with("server:") => {
                assert_eq!(result.len(), 1, "case (a): should return one range");
                let sr = &result[0];
                assert_eq!(sr.range.start.line, 1, "case (a): innermost on line 1");
                // Walk to outermost and verify it starts at line 0
                let mut outermost = sr;
                let mut depth = 1usize;
                while let Some(ref p) = outermost.parent {
                    depth += 1;
                    outermost = p;
                }
                assert!(depth >= 3, "case (a): expected >= 3 levels, got {depth}");
                assert_eq!(
                    outermost.range.start.line, 0,
                    "case (a): outermost (doc root) starts at line 0"
                );
            }
            // case (b): nested leaf scalar produces full chain; depth >= 5
            p if p == pos(2, 10) => {
                assert_eq!(result.len(), 1, "case (b): should return one range");
                let sr = &result[0];
                assert_eq!(sr.range.start.line, 2, "case (b): innermost on line 2");
                let mut depth = 1usize;
                let mut current = sr;
                while let Some(ref p) = current.parent {
                    depth += 1;
                    current = p;
                }
                assert!(depth >= 4, "case (b): expected >= 4 levels, got {depth}");
            }
            // case (c): cursor in doc 2 — outermost must be scoped to doc 2
            p if p == pos(2, 0) && text.starts_with("doc1key") => {
                assert_eq!(result.len(), 1, "case (c): should return one range");
                let sr = &result[0];
                let mut outermost = sr;
                while let Some(ref p) = outermost.parent {
                    outermost = p;
                }
                assert!(
                    outermost.range.start.line >= 2,
                    "case (c): outermost start must be >= 2 (doc 2), got {}",
                    outermost.range.start.line
                );
                assert!(
                    outermost.range.end.line >= 2,
                    "case (c): outermost end must be >= 2 (doc 2), got {}",
                    outermost.range.end.line
                );
            }
            _ => {}
        }
    }

    // LSP-3: multibyte key — selection range character offsets are codepoint-based
    #[test]
    fn selection_ranges_multibyte_key_character_correct() {
        let text = "日本語: val\n";
        let docs = parse_docs(text);
        let positions = vec![Position {
            line: 0,
            character: 0,
        }];
        let result = chains(docs.as_deref().unwrap_or(&[]), &positions);
        assert!(!result.is_empty(), "expected at least one selection range");
        // Walk the range chain and look for a range that covers [0:0..0:3]
        // (3 codepoints for "日本語", not 9 bytes).
        let sr = &result[0];
        let mut current = sr;
        let mut found_key_range = false;
        loop {
            if current.range.start.line == 0
                && current.range.start.character == 0
                && current.range.end.line == 0
                && current.range.end.character == 3
            {
                found_key_range = true;
                break;
            }
            match &current.parent {
                Some(p) => current = p,
                None => break,
            }
        }
        assert!(
            found_key_range,
            "expected a selection range [0:0..0:3] for '日本語' (3 codepoints, not 9 bytes)"
        );
    }

    /// The selection chain of `yaml` at `position` as `(start, end)` pairs of
    /// `(line, character)`, innermost first.
    /// Empty for a position without a node.
    fn chain(yaml: &str, position: Position) -> Vec<((u32, u32), (u32, u32))> {
        let docs = parse_docs(yaml);
        let result = selection_ranges(docs.as_deref().unwrap_or(&[]), &[position]);
        assert_eq!(result.len(), 1, "one entry per position: {result:?}");
        let mut ranges = Vec::new();
        let mut current = result.first().and_then(Option::as_ref);
        while let Some(sr) = current {
            ranges.push((
                (sr.range.start.line, sr.range.start.character),
                (sr.range.end.line, sr.range.end.character),
            ));
            current = sr.parent.as_deref();
        }
        ranges
    }

    type Chain = Vec<((u32, u32), (u32, u32))>;

    /// Shorthand for the expected `(start, end)` pair of a chain entry.
    const fn r(start: (u32, u32), end: (u32, u32)) -> ((u32, u32), (u32, u32)) {
        (start, end)
    }

    // Golden chains, innermost range first. A range that does not contain the
    // position is left out; a range whose start or end equals the position is
    // kept. Where a sequence item holds a scalar the item and the scalar have
    // the same range, so the chain lists it twice.
    #[rstest]
    #[case::range_end_is_inclusive(
        "k: v\n", pos(0, 4),
        vec![r((0, 3), (0, 4)), r((0, 0), (0, 4)), r((0, 0), (1, 0))]
    )]
    #[case::range_start_is_inclusive(
        "k: v\n", pos(0, 3),
        vec![r((0, 3), (0, 4)), r((0, 0), (0, 4)), r((0, 0), (1, 0))]
    )]
    #[case::one_past_end_keeps_only_root("k: v\n", pos(0, 5), vec![r((0, 0), (1, 0))])]
    #[case::comment_after_single_line_value(
        "k: v # c\n", pos(0, 6), vec![r((0, 0), (1, 0))]
    )]
    #[case::comment_after_multiline_double_quoted(
        "k: \"aaa\n  bbb\" # c\n", pos(1, 9), vec![r((0, 0), (2, 0))]
    )]
    #[case::multiline_double_quoted_inside_last_line(
        "k: \"aaa\n  bbb\" # c\n", pos(1, 5),
        vec![r((0, 3), (1, 6)), r((0, 0), (1, 6)), r((0, 0), (2, 0))]
    )]
    #[case::multiline_double_quoted_closing_quote_end_inclusive(
        "k: \"aaa\n  bbb\" # c\n", pos(1, 6),
        vec![r((0, 3), (1, 6)), r((0, 0), (1, 6)), r((0, 0), (2, 0))]
    )]
    #[case::multiline_double_quoted_first_line(
        "k: \"aaa\n  bbb\" # c\n", pos(0, 4),
        vec![r((0, 3), (1, 6)), r((0, 0), (1, 6)), r((0, 0), (2, 0))]
    )]
    #[case::multiline_double_quoted_space_before_comment(
        "k: \"aaa\n  bbb\" # c\n", pos(1, 7), vec![r((0, 0), (2, 0))]
    )]
    #[case::double_quoted_escaped_newline_comment(
        "k: \"aaa\\n  bbb\" # c\n", pos(0, 17), vec![r((0, 0), (1, 0))]
    )]
    #[case::quoted_value_closing_line(
        "k: \"a\n    b\"\nz: 1\n", pos(1, 4),
        vec![r((0, 3), (1, 6)), r((0, 0), (1, 6)), r((0, 0), (3, 0))]
    )]
    #[case::quoted_value_opening_line(
        "k: \"a\n    b\"\nz: 1\n", pos(0, 4),
        vec![r((0, 3), (1, 6)), r((0, 0), (1, 6)), r((0, 0), (3, 0))]
    )]
    #[case::single_quoted_value_opening_line(
        "k: 'a\n    b'\nz: 1\n", pos(0, 4),
        vec![r((0, 3), (1, 6)), r((0, 0), (1, 6)), r((0, 0), (3, 0))]
    )]
    #[case::next_entry_after_quoted_value(
        "k: \"a\n    b\"\nz: 1\n", pos(2, 3),
        vec![r((2, 3), (2, 4)), r((2, 0), (2, 4)), r((0, 0), (3, 0))]
    )]
    #[case::comment_after_multiline_plain(
        "k: aaa\n  bbb # c\nz: 1\n", pos(1, 8), vec![r((0, 0), (3, 0))]
    )]
    #[case::multiline_plain_end_inclusive(
        "k: aaa\n  bbb # c\nz: 1\n", pos(1, 5),
        vec![r((0, 3), (1, 5)), r((0, 0), (1, 5)), r((0, 0), (3, 0))]
    )]
    #[case::next_entry_after_multiline_plain(
        "k: aaa\n  bbb # c\nz: 1\n", pos(2, 3),
        vec![r((2, 3), (2, 4)), r((2, 0), (2, 4)), r((0, 0), (3, 0))]
    )]
    #[case::next_entry_past_line_end(
        "k: aaa\n  bbb # c\nz: 1\n", pos(2, 5), vec![r((0, 0), (3, 0))]
    )]
    #[case::indentation_of_nested_entry(
        "a:\n  # inside\n  b: 1\n\n  # gap\n  c: \"x\n    y\"\n", pos(2, 0),
        vec![r((0, 0), (7, 0))]
    )]
    #[case::explicit_key_indicator_not_in_entry(
        "? a\n  b\n: v\n  w\nz: 1\n", pos(0, 0), vec![r((0, 0), (5, 0))]
    )]
    #[case::explicit_key_content_keeps_key_and_entry(
        "? a\n  b\n: v\n  w\nz: 1\n", pos(0, 2),
        vec![r((0, 2), (1, 3)), r((0, 2), (3, 3)), r((0, 0), (5, 0))]
    )]
    #[case::explicit_value_line(
        "? a\n  b\n: v\n  w\nz: 1\n", pos(2, 2),
        vec![r((2, 2), (3, 3)), r((0, 2), (3, 3)), r((0, 0), (5, 0))]
    )]
    #[case::explicit_value_past_end(
        "? a\n  b\n: v\n  w\nz: 1\n", pos(3, 4), vec![r((0, 0), (5, 0))]
    )]
    #[case::explicit_block_scalar_key_indicator(
        "? |\n  a\n  b\n: v\n", pos(0, 0), vec![r((0, 0), (4, 0))]
    )]
    #[case::sequence_comment_after_multiline_item(
        "l:\n  - a\n    b\n  - \"c\n    d\" # e\n  # f\n  - g\n", pos(4, 8),
        vec![r((0, 0), (7, 0))]
    )]
    #[case::sequence_item_end_inclusive(
        "l:\n  - a\n    b\n  - \"c\n    d\" # e\n  # f\n  - g\n", pos(4, 6),
        vec![r((3, 4), (4, 6)), r((3, 4), (4, 6)), r((0, 0), (7, 0))]
    )]
    #[case::sequence_last_item_past_end(
        "l:\n  - a\n    b\n  - \"c\n    d\" # e\n  # f\n  - g\n", pos(6, 6),
        vec![r((0, 0), (7, 0))]
    )]
    #[case::flow_sequence_between_items(
        "f: [a, b,\n  c]\ng: {x: 1,\n  y: 2}\n", pos(0, 6),
        vec![r((0, 0), (1, 3)), r((0, 0), (4, 0))]
    )]
    #[case::flow_mapping_left_of_inner_entry(
        "f: [a, b,\n  c]\ng: {x: 1,\n  y: 2}\n", pos(2, 0),
        vec![r((2, 0), (3, 6)), r((0, 0), (4, 0))]
    )]
    #[case::multibyte_key_past_end("日本語: val\n", pos(0, 9), vec![r((0, 0), (1, 0))])]
    #[case::multibyte_value_end_inclusive(
        "日本語: val\n", pos(0, 8),
        vec![r((0, 5), (0, 8)), r((0, 0), (0, 8)), r((0, 0), (1, 0))]
    )]
    #[case::second_document_comment_after_multiline(
        "a: 1\n---\nb: \"x\n  y\" # c\n", pos(3, 7), vec![r((2, 0), (4, 0))]
    )]
    #[case::flow_sequence_between_items_keeps_root_only("[a, b]", pos(0, 3), vec![r((0, 0), (0, 5))])]
    #[case::flow_mapping_value_of_second_entry(
        "{a: 1, b: 2}", pos(0, 10),
        vec![r((0, 10), (0, 11)), r((0, 7), (0, 11)), r((0, 0), (0, 11))]
    )]
    #[case::flow_mapping_key_of_second_entry(
        "{a: 1, b: 2}", pos(0, 7),
        vec![r((0, 7), (0, 8)), r((0, 7), (0, 11)), r((0, 0), (0, 11))]
    )]
    #[case::flow_mapping_between_entries_keeps_root_only(
        "{a: 1, b: 2}", pos(0, 6), vec![r((0, 0), (0, 11))]
    )]
    #[case::flow_mapping_first_entry_unchanged(
        "{a: 1, b: 2}", pos(0, 4),
        vec![r((0, 4), (0, 5)), r((0, 1), (0, 5)), r((0, 0), (0, 11))]
    )]
    #[case::flow_mapping_value_end_before_comma(
        "{a: 1,b: 2}", pos(0, 5),
        vec![r((0, 4), (0, 5)), r((0, 1), (0, 5)), r((0, 0), (0, 10))]
    )]
    #[case::block_sequence_of_mappings_second_item(
        "- a: 1\n  b: 2\n- c: 3\n", pos(2, 5),
        vec![r((2, 5), (2, 6)), r((2, 2), (2, 6)), r((2, 2), (3, 0)), r((0, 0), (3, 0))]
    )]
    #[case::block_entry_after_sequence_value(
        "a:\n- k: 1\nb: 2\n", pos(2, 3),
        vec![r((2, 3), (2, 4)), r((2, 0), (2, 4)), r((0, 0), (3, 0))]
    )]
    #[case::block_boundary_selects_the_entry_that_starts_there(
        "a:\n- k: 1\nb: 2\n", pos(2, 0),
        vec![r((2, 0), (2, 1)), r((2, 0), (2, 4)), r((0, 0), (3, 0))]
    )]
    #[case::nested_mapping_boundary_selects_the_entry_that_starts_there(
        "a:\n  b: 1\nc: 2\n", pos(2, 0),
        vec![r((2, 0), (2, 1)), r((2, 0), (2, 4)), r((0, 0), (3, 0))]
    )]
    #[case::empty_value_before_entry(
        "a:\nb: 2\nc:\n", pos(1, 3),
        vec![r((1, 3), (1, 4)), r((1, 0), (1, 4)), r((0, 0), (3, 0))]
    )]
    #[case::nested_flow_across_lines(
        "a:\n  b: [x, {y: 1,\n   z: 2}]\n  c: 3\n", pos(2, 6),
        vec![
            r((2, 6), (2, 7)), r((2, 3), (2, 7)), r((1, 9), (2, 7)),
            r((1, 2), (2, 8)), r((0, 0), (4, 0))
        ]
    )]
    #[case::flow_explicit_key_entries(
        "{? a : b, ? c : d}", pos(0, 16),
        vec![r((0, 16), (0, 17)), r((0, 12), (0, 17)), r((0, 0), (0, 17))]
    )]
    #[case::flow_single_pair_key(
        "[a: 1, b: 2]", pos(0, 1),
        vec![r((0, 1), (0, 2)), r((0, 1), (0, 5)), r((0, 0), (0, 11))]
    )]
    #[case::flow_single_pair_value(
        "[a: 1, b: 2]", pos(0, 4),
        vec![r((0, 4), (0, 5)), r((0, 1), (0, 5)), r((0, 0), (0, 11))]
    )]
    #[case::flow_second_single_pair_value(
        "[a: 1, b: 2]", pos(0, 10),
        vec![r((0, 10), (0, 11)), r((0, 7), (0, 11)), r((0, 0), (0, 11))]
    )]
    #[case::flow_single_pair_empty_value(
        "[a: , b]", pos(0, 4),
        vec![r((0, 4), (0, 4)), r((0, 1), (0, 4)), r((0, 0), (0, 7))]
    )]
    #[case::flow_single_pair_explicit_key_without_value(
        "[? a, b]", pos(0, 3),
        vec![r((0, 3), (0, 4)), r((0, 1), (0, 4)), r((0, 0), (0, 7))]
    )]
    #[case::flow_mapping_explicit_key_without_value(
        "x: {? a}\n", pos(0, 6),
        vec![r((0, 6), (0, 7)), r((0, 0), (0, 7)), r((0, 0), (1, 0))]
    )]
    #[case::flow_single_pair_without_key_and_value(
        "[? , b]", pos(0, 3),
        vec![r((0, 3), (0, 3)), r((0, 1), (0, 3)), r((0, 0), (0, 6))]
    )]
    #[case::flow_mapping_without_key_and_value(
        "{? }", pos(0, 3), vec![r((0, 3), (0, 3)), r((0, 0), (0, 3))]
    )]
    #[case::block_explicit_key_without_value_at_the_end_of_the_text(
        "? a", pos(0, 2),
        vec![r((0, 2), (0, 3)), r((0, 0), (0, 3))]
    )]
    #[case::flow_mapping_item_keeps_its_own_range(
        "[{a: 1}, b]", pos(0, 5),
        vec![r((0, 5), (0, 6)), r((0, 2), (0, 6)), r((0, 1), (0, 6)), r((0, 0), (0, 10))]
    )]
    #[case::flow_single_pair_in_a_block_sequence(
        "- [a: 1]\n", pos(0, 3),
        vec![r((0, 3), (0, 4)), r((0, 3), (0, 7)), r((0, 2), (0, 7)), r((0, 0), (1, 0))]
    )]
    #[case::crlf_entry_after_sequence_value(
        "a:\r\n- k: 1\r\nb: 2\r\n", pos(2, 3),
        vec![r((2, 3), (2, 4)), r((2, 0), (2, 4)), r((0, 0), (3, 0))]
    )]
    // The next two rows pin the unchanged baseline of the open decision on
    // positions without a node range (the root alone), not a wanted result.
    #[case::simple_sequence_item_boundary_keeps_root_only(
        "- a: 1\n- b: 2\n", pos(1, 0), vec![r((0, 0), (2, 0))]
    )]
    #[case::simple_sequence_item_indentation_keeps_root_only(
        "- a: 1\n- b: 2\n", pos(1, 1), vec![r((0, 0), (2, 0))]
    )]
    fn selection_chain_exact(
        #[case] text: &str,
        #[case] position: Position,
        #[case] expected: Chain,
    ) {
        assert_eq!(chain(text, position), expected);
    }

    // ---- Collections of every width from one to sixteen siblings ----
    //
    // Sibling `i` of a generated collection has a fixed width, so its range
    // follows from `i`. The range of the collection is the span the loader
    // gives the root node. A chain holds the node at the position, its entry
    // in a mapping, and the collection: each range contains the position and
    // the range before it, as the protocol's Selection Range Request asks.

    const WIDTHS: std::ops::RangeInclusive<u32> = 1..=16;

    /// The first, a middle and the last sibling of `width` siblings.
    fn probed_siblings(width: u32) -> [u32; 3] {
        [0, width / 2, width - 1]
    }

    /// The range of the root node of the first document of `yaml`.
    fn root_range(yaml: &str) -> ((u32, u32), (u32, u32)) {
        let docs = parse_docs_inner(yaml);
        let doc = docs.first().expect("a document");
        let range = span_to_lsp(node_span(&doc.root), doc.line_index());
        (
            (range.start.line, range.start.character),
            (range.end.line, range.end.character),
        )
    }

    /// `k00: v00` to `k<width - 1>: v<width - 1>`, one entry per line.
    fn block_mapping(width: u32) -> String {
        (0..width).fold(String::new(), |mut yaml, i| {
            let _ = writeln!(yaml, "k{i:02}: v{i:02}");
            yaml
        })
    }

    /// `- i00` to `- i<width - 1>`, one item per line.
    fn block_sequence(width: u32) -> String {
        (0..width).fold(String::new(), |mut yaml, i| {
            let _ = writeln!(yaml, "- i{i:02}");
            yaml
        })
    }

    /// `{k00: v00, k01: v01}` with `width` entries on one line. Entry `i`
    /// starts at column `1 + 10 * i`.
    fn flow_mapping(width: u32) -> String {
        let entries: Vec<String> = (0..width).map(|i| format!("k{i:02}: v{i:02}")).collect();
        format!("{{{}}}", entries.join(", "))
    }

    /// `[i00, i01]` with `width` items on one line. Item `i` starts at column
    /// `1 + 5 * i`.
    fn flow_sequence(width: u32) -> String {
        let items: Vec<String> = (0..width).map(|i| format!("i{i:02}")).collect();
        format!("[{}]", items.join(", "))
    }

    #[test]
    fn block_mapping_of_every_width_selects_key_or_value_then_entry_then_mapping() {
        for width in WIDTHS {
            let yaml = block_mapping(width);
            let root = root_range(&yaml);
            for i in probed_siblings(width) {
                let entry = r((i, 0), (i, 8));
                assert_eq!(
                    chain(&yaml, pos(i, 1)),
                    vec![r((i, 0), (i, 3)), entry, root],
                    "key of entry {i} of {width}"
                );
                assert_eq!(
                    chain(&yaml, pos(i, 6)),
                    vec![r((i, 5), (i, 8)), entry, root],
                    "value of entry {i} of {width}"
                );
            }
        }
    }

    #[test]
    fn flow_mapping_of_every_width_selects_key_or_value_then_entry_then_mapping() {
        for width in WIDTHS {
            let yaml = flow_mapping(width);
            let root = root_range(&yaml);
            for i in probed_siblings(width) {
                let start = 1 + 10 * i;
                let entry = r((0, start), (0, start + 8));
                assert_eq!(
                    chain(&yaml, pos(0, start + 1)),
                    vec![r((0, start), (0, start + 3)), entry, root],
                    "key of entry {i} of {width}"
                );
                assert_eq!(
                    chain(&yaml, pos(0, start + 6)),
                    vec![r((0, start + 5), (0, start + 8)), entry, root],
                    "value of entry {i} of {width}"
                );
            }
        }
    }

    // A scalar item and its scalar have the same range, which the chain lists
    // twice (see `selection_chain_ignoring_repeated_ranges`), so an adjacent
    // repeated range counts once in the two sequence tests.

    #[test]
    fn block_sequence_of_every_width_selects_item_then_sequence() {
        for width in WIDTHS {
            let yaml = block_sequence(width);
            let root = root_range(&yaml);
            for i in probed_siblings(width) {
                let mut found = chain(&yaml, pos(i, 3));
                found.dedup();
                assert_eq!(found, vec![r((i, 2), (i, 5)), root], "item {i} of {width}");
            }
        }
    }

    #[test]
    fn flow_sequence_of_every_width_selects_item_then_sequence() {
        for width in WIDTHS {
            let yaml = flow_sequence(width);
            let root = root_range(&yaml);
            for i in probed_siblings(width) {
                let start = 1 + 5 * i;
                let mut found = chain(&yaml, pos(0, start + 1));
                found.dedup();
                assert_eq!(
                    found,
                    vec![r((0, start), (0, start + 3)), root],
                    "item {i} of {width}"
                );
            }
        }
    }

    // The space after a comma lies in no sibling: only the collection holds it.
    #[test]
    fn flow_collection_of_every_width_selects_only_itself_between_siblings() {
        for width in WIDTHS {
            for i in probed_siblings(width).into_iter().filter(|i| *i > 0) {
                let mapping = flow_mapping(width);
                assert_eq!(
                    chain(&mapping, pos(0, 10 * i)),
                    vec![root_range(&mapping)],
                    "before entry {i} of {width}"
                );
                let sequence = flow_sequence(width);
                assert_eq!(
                    chain(&sequence, pos(0, 5 * i)),
                    vec![root_range(&sequence)],
                    "before item {i} of {width}"
                );
            }
        }
    }

    // The second entry has an empty key: a node without text at the column of
    // its `:`. Its entry runs from there to the end of its value.
    #[rstest]
    #[case::value_of_the_entry_before(
        pos(0, 3), vec![r((0, 3), (0, 4)), r((0, 0), (0, 4)), r((0, 0), (3, 0))]
    )]
    #[case::empty_key(
        pos(1, 0), vec![r((1, 0), (1, 0)), r((1, 0), (1, 3)), r((0, 0), (3, 0))]
    )]
    #[case::value_of_the_entry_with_the_empty_key(
        pos(1, 2), vec![r((1, 2), (1, 3)), r((1, 0), (1, 3)), r((0, 0), (3, 0))]
    )]
    #[case::key_of_the_entry_after(
        pos(2, 0), vec![r((2, 0), (2, 1)), r((2, 0), (2, 4)), r((0, 0), (3, 0))]
    )]
    #[case::value_of_the_entry_after(
        pos(2, 3), vec![r((2, 3), (2, 4)), r((2, 0), (2, 4)), r((0, 0), (3, 0))]
    )]
    fn mapping_with_an_empty_key_selects_the_entry_at_the_position(
        #[case] position: Position,
        #[case] expected: Chain,
    ) {
        assert_eq!(chain("a: 1\n: 2\nc: 3\n", position), expected);
    }

    // The chains of scalar sequence items list the item and the scalar, which
    // have the same range, twice: an open bug that these rows must not pin, so
    // an adjacent repeated range counts once.
    #[rstest]
    #[case::flow_sequence_second_item(
        "[a, b]", pos(0, 4), vec![r((0, 4), (0, 5)), r((0, 0), (0, 5))]
    )]
    #[case::flow_sequence_in_mapping_before_next_entry(
        "x: [a, b]\ny: 2\n", pos(0, 7),
        vec![r((0, 7), (0, 8)), r((0, 0), (0, 8)), r((0, 0), (2, 0))]
    )]
    #[case::nested_flow_sequences(
        "[[a, b], [c, d]]", pos(0, 13),
        vec![r((0, 13), (0, 14)), r((0, 9), (0, 14)), r((0, 0), (0, 15))]
    )]
    #[case::multibyte_flow_columns_are_code_points(
        "日本: [é, ü]\nk: v\n", pos(0, 8),
        vec![r((0, 8), (0, 9)), r((0, 0), (0, 9)), r((0, 0), (2, 0))]
    )]
    #[case::second_document_flow_sequence(
        "a: 1\n---\n[a, b]\n", pos(2, 4), vec![r((2, 4), (2, 5)), r((2, 0), (2, 5))]
    )]
    fn selection_chain_ignoring_repeated_ranges(
        #[case] text: &str,
        #[case] position: Position,
        #[case] expected: Chain,
    ) {
        let mut found = chain(text, position);
        found.dedup();
        assert_eq!(found, expected);
    }

    // A position without a node gets no chain: the handler answers the empty
    // range at the position the client sent. Selecting a node for such
    // positions is decided separately.
    #[rstest]
    #[case::continuation_line_left_of_scalar_start("k: aaa\n  bbb\n", pos(1, 1))]
    #[case::continuation_line_of_double_quoted("k: \"aaa\n  bbb\" # c\n", pos(1, 2))]
    #[case::comment_between_entries("k: v # c\n# between\nz: 1\n", pos(1, 3))]
    #[case::comment_after_last_entry("k: v # c\n# between\nz: 1\n# trailing\n", pos(3, 0))]
    #[case::comment_line_after_entry("k: v\n# c\n", pos(1, 1))]
    #[case::comment_line_inside_mapping("key: value\n# a comment\nother: data\n", pos(1, 5))]
    #[case::dot_dot_dot_line("key: value\n...\nother: val\n", pos(1, 0))]
    #[case::past_end_of_last_line_without_final_newline("key: value", pos(0, 11))]
    #[case::line_beyond_document("k: v\n", pos(99, 0))]
    #[case::empty_text("", pos(0, 0))]
    #[case::sequence_item_ends_where_the_next_line_starts(
        "- a: 1\n  b: \"p\n    q\"\n- c\n",
        pos(3, 0)
    )]
    #[case::sequence_item_ends_before_the_next_item_indentation(
        "- a: 1\n  b: \"p\n    q\"\n- c\n",
        pos(3, 1)
    )]
    fn selection_chain_without_node_is_none(#[case] text: &str, #[case] position: Position) {
        let docs = parse_docs_inner(text);
        assert_eq!(selection_ranges(&docs, &[position]), vec![None]);
    }

    #[test]
    fn no_documents_give_no_chain_per_position() {
        assert_eq!(
            selection_ranges(&[], &[pos(0, 0), pos(3, 7)]),
            vec![None, None]
        );
    }

    // The end of the last line is inside the document root without a final
    // line break; one column further is the case above.
    #[test]
    fn end_inclusive_without_final_newline() {
        assert_eq!(
            chain("key: value", pos(0, 10)),
            vec![r((0, 5), (0, 10)), r((0, 0), (0, 10))]
        );
    }

    // A result entry belongs to the position at the same index.
    #[rstest]
    #[case::chain_then_empty(vec![pos(0, 0), pos(1, 1)])]
    #[case::empty_then_chain(vec![pos(1, 1), pos(0, 0)])]
    #[case::chain_empty_chain(vec![pos(0, 0), pos(1, 1), pos(2, 0)])]
    #[case::two_empty(vec![pos(1, 1), pos(1, 2)])]
    #[case::duplicate_chains(vec![pos(0, 0), pos(0, 0)])]
    #[case::duplicate_empty(vec![pos(1, 1), pos(1, 1)])]
    fn results_follow_the_order_of_the_positions(#[case] positions: Vec<Position>) {
        let docs = parse_docs_inner("k: v\n# c\nz: 1\n");
        let result = selection_ranges(&docs, &positions);
        assert_eq!(result.len(), positions.len());
        for (entry, position) in result.iter().zip(&positions) {
            assert_eq!(*entry, selection_ranges(&docs, &[*position])[0]);
        }
        // The first line is a node, the comment line is not.
        let node = &selection_ranges(&docs, &[pos(0, 0)])[0];
        assert_eq!(
            node.as_ref().map(|chain| chain.range),
            Some(Range::new(pos(0, 0), pos(0, 1)))
        );
        assert!(node.as_ref().is_some_and(|chain| chain.parent.is_some()));
        for (entry, position) in result.iter().zip(&positions) {
            assert_eq!(entry.is_none(), position.line == 1);
        }
    }

    #[test]
    fn multi_document_positions_stay_aligned() {
        let docs = parse_docs_inner("a: 1\n---\nb: 2\n");
        let positions = [pos(2, 0), pos(1, 0), pos(0, 0)];
        let result = selection_ranges(&docs, &positions);
        assert_eq!(result.len(), 3);
        for (entry, position) in result.iter().zip(&positions) {
            assert_eq!(*entry, selection_ranges(&docs, &[*position])[0]);
        }
        let mut outermost = result[0].as_ref().expect("a chain");
        while let Some(parent) = outermost.parent.as_deref() {
            outermost = parent;
        }
        assert!(outermost.range.start.line >= 2, "{outermost:?}");
    }

    fn contains(range: ((u32, u32), (u32, u32)), position: (u32, u32)) -> bool {
        range.0 <= position && position <= range.1
    }

    /// The span of every scalar of `node`.
    fn scalar_spans(node: &Node<Span>, out: &mut Vec<Span>) {
        match node {
            Node::Scalar { loc, .. } => out.push(*loc),
            Node::Mapping { entries, .. } => {
                for (key, value) in entries {
                    scalar_spans(key, out);
                    scalar_spans(value, out);
                }
            }
            Node::Sequence { items, .. } => {
                for item in items {
                    scalar_spans(item, out);
                }
            }
            Node::Alias { .. } => {}
        }
    }

    // A position inside a single-line scalar is never answered with the
    // document root alone: its innermost range lies within the scalar.
    #[rstest]
    #[case::flow_sequence("[a, b, c]")]
    #[case::nested_flow_sequences("[[a, b], [c, d]]")]
    #[case::flow_mapping("{a: 1, b: 2, c: 3}")]
    #[case::flow_mapping_without_space("{a: 1,b: 2}")]
    #[case::flow_explicit_keys("{? a : b, ? c : d}")]
    #[case::flow_sequence_before_entry("x: [a, b]\ny: 2\n")]
    #[case::entry_after_sequence_value("a:\n- k: 1\nb: 2\n")]
    #[case::entries_around_empty_value("a:\nb: 2\nc:\n")]
    #[case::sequence_of_mappings("- a: 1\n  b: 2\n- c: 3\n")]
    #[case::sequence_of_mappings_with_multiline_value("- a: 1\n  b: \"p\n    q\"\n- c: 2\n")]
    #[case::multibyte_flow_sequence("日本: [é, ü]\nk: v\n")]
    #[case::second_document("a: 1\n---\n[a, b]\n")]
    fn a_position_in_a_scalar_selects_inside_that_scalar(#[case] text: &str) {
        let docs = parse_docs_inner(text);
        let mut scalars = Vec::new();
        for doc in &docs {
            let mut spans = Vec::new();
            scalar_spans(&doc.root, &mut spans);
            scalars.extend(
                spans
                    .into_iter()
                    .map(|span| span_to_lsp(span, doc.line_index()))
                    .filter(|range| range.start.line == range.end.line && range.start != range.end),
            );
        }
        assert!(!scalars.is_empty(), "{text:?} has no scalar");
        for scalar in scalars {
            for character in scalar.start.character..=scalar.end.character {
                let position = pos(scalar.start.line, character);
                let innermost = selection_ranges(&docs, &[position])
                    .remove(0)
                    .map(|chain| chain.range);
                let inside = innermost
                    .is_some_and(|range| scalar.start <= range.start && range.end <= scalar.end);
                assert!(
                    inside,
                    "{text:?} at {position:?}: {innermost:?} is not inside {scalar:?}"
                );
            }
        }
    }

    // The walk visits every node at most once per request: a wide document
    // and a deep one, with the position on a late sibling at every level, stay
    // fast and give the node under the position.
    #[test]
    fn a_late_sibling_of_a_wide_collection_is_selected() {
        let wide = 100_000;
        let mapping: String = (0..wide).fold(String::new(), |mut text, i| {
            writeln!(text, "k{i}: {i}").unwrap();
            text
        });
        let sequence: String = (0..wide).fold(String::new(), |mut text, i| {
            writeln!(text, "- {i}").unwrap();
            text
        });
        // The parser takes time with the square of the width of a flow
        // collection on one line, so this one is narrower.
        let flow_width = 10_000;
        let flow = format!(
            "[{}]",
            (0..flow_width)
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        for (text, position, innermost) in [
            (
                &mapping,
                pos(wide - 1, 0),
                ((wide - 1, 0), (wide - 1, 2 + digits(wide - 1))),
            ),
            (
                &sequence,
                pos(wide - 1, 2),
                ((wide - 1, 2), (wide - 1, 2 + digits(wide - 1))),
            ),
            (
                &mapping,
                pos(wide / 2, 0),
                ((wide / 2, 0), (wide / 2, 2 + digits(wide / 2))),
            ),
        ] {
            let found = chain(text, position);
            assert_eq!(
                found.first().map(|range| range.0),
                Some(innermost.0),
                "{position:?}"
            );
        }
        let last = flow.chars().count() as u32 - 1 - digits(flow_width - 1);
        let found = chain(&flow, pos(0, last));
        assert_eq!(found.first().map(|range| range.0), Some((0, last)));
    }

    fn digits(number: u32) -> u32 {
        number.to_string().len() as u32
    }

    #[test]
    fn the_later_sibling_is_selected_at_every_level_of_a_deep_flow_sequence() {
        let levels = 100;
        let mut text = String::new();
        for _ in 0..levels {
            text.push_str("[a, ");
        }
        text.push('z');
        text.push_str(&"]".repeat(levels));
        let column = (levels * 4) as u32;
        let found = chain(&text, pos(0, column));
        assert_eq!(found.first(), Some(&r((0, column), (0, column + 1))));
        assert!(found.len() > levels, "{} ranges", found.len());
    }

    // Every range of every chain contains its position and every parent range
    // contains its child, for each position of a grid that reaches past the
    // ends of the lines and of the document.
    #[rstest]
    #[case::multiline_plain("k: aaa\n  bbb\n")]
    #[case::multiline_double_quoted_with_comment("k: \"aaa\n  bbb\" # c\n")]
    #[case::multiline_single_quoted("k: 'aaa\n  bbb' # c\n")]
    #[case::double_quoted_escaped_newline_single_line("k: \"aaa\\n  bbb\" # c\n")]
    #[case::explicit_key_multiline_plain("? a\n  b\n: v\n  w\nz: 1\n")]
    #[case::explicit_key_block_scalar("? |\n  a\n  b\n: v\n")]
    #[case::comment_after_multiline_value("k: aaa\n  bbb # c\nz: 1\n")]
    #[case::comment_lines_between_entries("k: v # c\n# between\nz: 1\n# trailing\n")]
    #[case::comments_and_blank_line_inside_nested_mapping(
        "a:\n  # inside\n  b: 1\n\n  # gap\n  c: \"x\n    y\"\n"
    )]
    #[case::literal_block_scalar_value("k: |\n  a\n  b\nz: 1\n")]
    #[case::sequence_of_multiline_items_with_comments(
        "l:\n  - a\n    b\n  - \"c\n    d\" # e\n  # f\n  - g\n"
    )]
    #[case::sequence_of_mappings_with_multiline_value("- a: 1\n  b: \"p\n    q\"\n- c\n")]
    #[case::flow_collections_multiline("f: [a, b,\n  c]\ng: {x: 1,\n  y: 2}\n")]
    #[case::multibyte_key("日本語: val\n")]
    #[case::multibyte_multiline_value("k: \"日本\n  語\" # c\n")]
    #[case::multi_document_with_terminator("doc1: 1\n---\ndoc2: \"a\n  b\"\n...\n")]
    #[case::crlf_multiline_quoted("k: \"aaa\r\n  bbb\" # c\r\n")]
    #[case::no_trailing_newline("key: value")]
    #[case::simple_mapping("key: value\n")]
    #[case::document_separator("a: 1\n---\nb: 2\n")]
    #[case::comment_only_document("# just a comment\n")]
    #[case::sequence_values("items:\n  - alpha\n  - beta\n  - gamma\n")]
    #[case::nested_sequence_values("data:\n  - nested:\n      - deep_value\n")]
    #[case::empty_value("empty:\nother: val\n")]
    #[case::alias_in_sequence("base: &anchor value\ncopy:\n  - *anchor\n")]
    #[case::flow_sequence_grid("[a, b]")]
    #[case::comment_line_inside_mapping_grid("key: value\n# a comment\nother: data\n")]
    #[case::nested_flow_sequences_grid("[[a, b], [c, d]]")]
    #[case::flow_sequence_before_entry("x: [a, b]\ny: 2\n")]
    #[case::flow_mapping("{a: 1, b: 2}")]
    #[case::flow_mapping_without_space("{a: 1,b: 2}")]
    #[case::flow_mapping_empty_value("{a: , b: 2}")]
    #[case::flow_explicit_keys("{? a : b, ? c : d}")]
    #[case::flow_single_pairs("[a: 1, b: 2]")]
    #[case::flow_single_pair_empty_value_before_a_comma("[a: , b]")]
    #[case::flow_single_pair_empty_value_without_blank("[a:, b]")]
    #[case::flow_single_pair_explicit_key_only("[? a, b]")]
    #[case::flow_single_pair_without_key_and_value("[? , b]")]
    #[case::flow_single_pair_value_on_the_next_line("[a:\n  1,\n b]")]
    #[case::nested_flow_across_lines_grid("a:\n  b: [x, {y: 1,\n   z: 2}]\n  c: 3\n")]
    #[case::entry_after_sequence_value("a:\n- k: 1\nb: 2\n")]
    #[case::entry_after_sequence_value_crlf("a:\r\n- k: 1\r\nb: 2\r\n")]
    #[case::entries_around_empty_value("a:\nb: 2\nc:\n")]
    #[case::sequence_of_mappings("- a: 1\n  b: 2\n- c: 3\n")]
    #[case::sequence_of_one_line_mappings("- a: 1\n- b: 2\n")]
    #[case::multibyte_flow_sequence("日本: [é, ü]\nk: v\n")]
    #[case::second_document_flow_sequence_grid("a: 1\n---\n[a, b]\n")]
    fn selection_chain_invariants(#[case] text: &str) {
        let docs = parse_docs_inner(text);
        let line_lengths: Vec<u32> = text
            .split('\n')
            .map(|line| line.chars().count() as u32)
            .collect();
        let mut positions = vec![pos(99, 0), pos(0, 999), pos(u32::MAX, 0), pos(0, u32::MAX)];
        for line in 0..line_lengths.len() as u32 + 2 {
            let length = line_lengths.get(line as usize).copied().unwrap_or(0);
            positions.extend((0..length + 3).map(|character| pos(line, character)));
        }

        let batch = selection_ranges(&docs, &positions);
        assert_eq!(batch.len(), positions.len(), "{text:?}");

        for (index, position) in positions.into_iter().enumerate() {
            let result = selection_ranges(&docs, &[position]);
            assert_eq!(result.len(), 1, "{text:?} at {position:?}: {result:?}");
            assert_eq!(batch[index], result[0], "{text:?} at {position:?}");
            let ranges = chain(text, position);
            let at = (position.line, position.character);
            for range in &ranges {
                assert!(
                    contains(*range, at),
                    "{text:?} at {position:?}: {range:?} misses the position in {ranges:?}"
                );
            }
            for pair in ranges.windows(2) {
                assert!(
                    pair[1].0 <= pair[0].0 && pair[0].1 <= pair[1].1,
                    "{text:?} at {position:?}: {:?} does not contain {:?} in {ranges:?}",
                    pair[1],
                    pair[0]
                );
            }
        }
    }
}
