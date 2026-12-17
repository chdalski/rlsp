// SPDX-License-Identifier: MIT

//! Blank-line restoration for formatted output.
//!
//! The formatter builds its output from the AST, which carries every comment
//! but no blank lines.  This module copies the input's blank lines back into
//! the output.  It never creates, moves, or removes a comment line: every
//! non-blank line of the output stays exactly as the formatter printed it.
//!
//! The output is loaded, and its tree is walked in step with the tree it was
//! printed from: each node of the output pairs with the node at the same place
//! in the source, and each comment with the next source comment of the same
//! text.  A blank line goes before an output line when the source had one
//! above the node or comment that starts that line.  Which blank lines count
//! is said at [`Place`].  Two cases go beyond that rule: a comment that the
//! formatter moved from the end of a line to the line above takes the blank
//! line of that line, so the two stay together, and the blank line between
//! the last comment of a document and the marker below it stays.  So does
//! the blank line between a document with content and the marker below it:
//! its `...`, or the `---` of the next document.
//!
//! A line inside a scalar starts no node and no comment, so it takes no blank
//! line: a block scalar prints the blank lines of its own value.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{Chomp, LineIndex, ScalarStyle, Span};

use super::scalar_render::block_value_needs_indent_indicator;
use super::{YamlFormatOptions, stream_comments};
use crate::lsp_util::source_lines;

/// Where a node stands among its siblings, which decides whether a blank line
/// above it is kept.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A mapping entry or sequence item that follows another one: the blank
    /// line above it separates the two and is kept.
    Later,
    /// A root, a value, or the first entry or item of a collection.  The blank
    /// line above it stands below a `---`, a key or a `-`, and is not kept;
    /// below a comment it separates the comment from the node and is kept.
    First,
}

/// The lines of the source as the parser counts them, and what the blank-line
/// rules need to know of each.
struct Lines<'a> {
    text: Vec<&'a str>,
    /// Whether the line is blank: white space alone, and no content of a
    /// block scalar.
    blank: Vec<bool>,
    /// For each line, the nearest line above it that is not blank.
    content_above: Vec<Option<usize>>,
    /// Whether a comment starts on the line.
    holds_comment: Vec<bool>,
}

impl<'a> Lines<'a> {
    /// The lines of `source`, from which `documents` were loaded.
    fn new(source: &'a str, documents: &[Document<Span>]) -> Self {
        let text: Vec<&str> = source_lines(source).collect();
        let mut blank: Vec<bool> = text.iter().map(|line| line.chars().all(is_white)).collect();
        let mut holds_comment = vec![false; text.len()];
        for document in documents {
            let index = document.line_index();
            // The comments before the `---` of a document with directives
            // print above the directives: the blank line below such a
            // comment's line no longer stands between it and the node below.
            let comments_above_directives =
                if document.version.is_some() || !document.tags.is_empty() {
                    document.prefix_comments.len()
                } else {
                    0
                };
            for span in document
                .comment_spans()
                .iter()
                .skip(comments_above_directives)
            {
                let (line, _) = line_and_column(index, span.start);
                if let Some(holds) = holds_comment.get_mut(line) {
                    *holds = true;
                }
            }
            mark_block_scalar_content(&document.root, index, &text, &mut blank);
        }
        // One entry more than there are lines: the last is for the end of the
        // text.
        let mut content_above = Vec::with_capacity(text.len() + 1);
        let mut last_content = None;
        for (number, is_blank) in blank.iter().enumerate() {
            content_above.push(last_content);
            if !is_blank {
                last_content = Some(number);
            }
        }
        content_above.push(last_content);
        Self {
            text,
            blank,
            content_above,
            holds_comment,
        }
    }

    /// Whether a blank line stands directly below `line`.
    fn blank_below(&self, line: usize) -> bool {
        self.blank.get(line + 1) == Some(&true)
    }

    /// Whether a blank line stands below the last line of content above
    /// `line`.
    fn blank_below_the_content_above(&self, line: usize) -> bool {
        let line = line.min(self.text.len());
        matches!(self.content_above.get(line), Some(Some(content)) if self.blank_below(*content))
    }

    /// Whether the blank line above `line` is kept for a node or comment at
    /// `place` that starts there.
    fn blank_above(&self, line: usize, place: Place) -> bool {
        let directly_above = line
            .checked_sub(1)
            .is_some_and(|above| self.blank.get(above) == Some(&true));
        let Some(Some(content)) = self.content_above.get(line) else {
            return false;
        };
        directly_above
            && match place {
                Place::Later => true,
                Place::First => self.holds_comment.get(*content) == Some(&true),
            }
    }

    /// Whether only white space stands before `column` on `line`.
    fn starts_line(&self, line: usize, column: usize) -> bool {
        self.text
            .get(line)
            .is_some_and(|text| text.chars().take(column).all(is_white))
    }
}

/// YAML's white space within a line (production [33] `s-white`).  Any other
/// character, a no-break space too, is content.
const fn is_white(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

/// Take the lines that hold content of a block scalar below `node` out of the
/// blank lines: a line of white space there can be part of the value.
fn mark_block_scalar_content(
    node: &Node<Span>,
    index: &LineIndex,
    text: &[&str],
    blank: &mut [bool],
) {
    match node {
        Node::Scalar {
            style: ScalarStyle::Literal(chomp) | ScalarStyle::Folded(chomp),
            value,
            loc,
            ..
        } => {
            let below_header = lines_below_the_first(*loc, index);
            let lines = text.get(below_header.clone()).unwrap_or_default();
            let content = BlockContent::of(*chomp, value, lines);
            for (line, text) in below_header.zip(lines) {
                if let Some(blank) = blank.get_mut(line)
                    && content.holds(text.chars().count())
                {
                    *blank = false;
                }
            }
        }
        Node::Scalar { .. } | Node::Alias { .. } => {}
        Node::Mapping { entries, .. } => {
            for (key, value) in entries {
                mark_block_scalar_content(key, index, text, blank);
                mark_block_scalar_content(value, index, text, blank);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                mark_block_scalar_content(item, index, text, blank);
            }
        }
    }
}

/// Which lines of white space below the header of a block scalar are content.
enum BlockContent {
    /// Every line: the scalar keeps its trailing lines (`|+`).
    EveryLine,
    /// Every line that is not empty: where the indentation of the content is
    /// not known, white space may reach beyond it.
    EveryLineWithWhiteSpace,
    /// A line longer than the indentation of the content (production [170]
    /// `l-nb-literal-text`); a shorter one after the last line of text
    /// separates the scalar from what follows ([167] `l-strip-empty`).
    LongerThan(usize),
}

impl BlockContent {
    /// For a scalar with `chomp` and `value` whose lines below the header are
    /// `lines`.  The first line of text gives the indentation, unless the
    /// header gives it: a value that needs an indentation indicator has one.
    fn of(chomp: Chomp, value: &str, lines: &[&str]) -> Self {
        if chomp == Chomp::Keep {
            return Self::EveryLine;
        }
        if block_value_needs_indent_indicator(value) {
            return Self::EveryLineWithWhiteSpace;
        }
        // A tab is content: the first line that holds more than spaces gives
        // the indentation (YAML 1.2.2 section 8.1.1.1).
        lines
            .iter()
            .find(|line| line.chars().any(|c| c != ' '))
            .map_or(Self::EveryLineWithWhiteSpace, |line| {
                Self::LongerThan(line.chars().take_while(|c| *c == ' ').count())
            })
    }

    /// Whether a line of white space of `width` characters is content.
    const fn holds(&self, width: usize) -> bool {
        match self {
            Self::EveryLine => true,
            Self::EveryLineWithWhiteSpace => width > 0,
            Self::LongerThan(indentation) => width > *indentation,
        }
    }
}

/// The lines below the first that `span` covers.  A span that ends at the
/// start of a line does not cover that line.
fn lines_below_the_first(span: Span, index: &LineIndex) -> Range<usize> {
    let (first, _) = line_and_column(index, span.start);
    let (end_line, end_column) = line_and_column(index, span.end);
    let end = if end_column == 0 {
        end_line
    } else {
        end_line + 1
    };
    first + 1..end
}

/// The 0-based line and the column of `offset`.
fn line_and_column(index: &LineIndex, offset: u32) -> (usize, usize) {
    let (line, column) = index.line_column(offset);
    (line.saturating_sub(1) as usize, column as usize)
}

/// Where the text of `node` starts in `whole`, the text it was loaded from: at
/// its anchor or tag when it has one.
///
/// An empty node has no text, and the parser places it where the next token
/// starts, which can be a later line.  It stands where the text before it
/// ends: at the `-`, `?` or `:` that it belongs to.
fn start_of(node: &Node<Span>, whole: &str) -> u32 {
    let (Node::Scalar { loc, .. }
    | Node::Mapping { loc, .. }
    | Node::Sequence { loc, .. }
    | Node::Alias { loc, .. }) = node;
    let property = [node.anchor_loc(), node.tag_loc()]
        .into_iter()
        .flatten()
        .map(|property| property.start)
        .min();
    if let Some(property) = property {
        return property.min(loc.start);
    }
    if !is_empty(node) {
        return loc.start;
    }
    whole
        .get(..loc.start as usize)
        .and_then(|before| before.rfind(|c: char| !matches!(c, ' ' | '\t' | '\n' | '\r')))
        .and_then(|last| u32::try_from(last).ok())
        .unwrap_or(loc.start)
}

/// Whether `node` has no text: no content, no anchor and no tag.
fn is_empty(node: &Node<Span>) -> bool {
    let (Node::Scalar { loc, .. }
    | Node::Mapping { loc, .. }
    | Node::Sequence { loc, .. }
    | Node::Alias { loc, .. }) = node;
    loc.start == loc.end && node.anchor_loc().is_none() && node.tag_loc().is_none()
}

/// The place of the entry or item at `position` in its collection.
const fn place_at(position: usize) -> Place {
    if position == 0 {
        Place::First
    } else {
        Place::Later
    }
}

/// The start and the place of every node below `node` that has text, parents
/// before children.
fn node_places(node: &Node<Span>, whole: &str, place: Place, out: &mut Vec<(u32, Place)>) {
    if !is_empty(node) {
        out.push((start_of(node, whole), place));
    }
    match node {
        Node::Scalar { .. } | Node::Alias { .. } => {}
        Node::Mapping { entries, .. } => {
            for (position, (key, value)) in entries.iter().enumerate() {
                node_places(key, whole, place_at(position), out);
                node_places(value, whole, Place::First, out);
            }
        }
        Node::Sequence { items, .. } => {
            for (position, item) in items.iter().enumerate() {
                node_places(item, whole, place_at(position), out);
            }
        }
    }
}

/// What starts an output line: where it starts in the output, the source line
/// it comes from, and whether the source had a blank line above it that is
/// kept.
#[derive(Clone, Copy)]
struct LineStart {
    offset: u32,
    source_line: Option<usize>,
    blank_above: bool,
}

/// The output lines and what the walk found out about them.
struct Output<'a> {
    /// The formatted text.
    whole: &'a str,
    index: &'a LineIndex,
    /// The first node or comment that starts on each line.
    starts: Vec<Option<LineStart>>,
    /// Whether the line continues a scalar that starts on an earlier line.
    inside_scalar: Vec<bool>,
    /// Whether the line ends a document that had a blank line between it and
    /// the marker below, which is kept.
    blank_below: Vec<bool>,
}

impl Output<'_> {
    /// Record that a node or comment starts at `offset`.  The first one on a
    /// line stays; of two at one offset, the one recorded first (the parent).
    fn record(&mut self, offset: u32, source_line: Option<usize>, blank_above: bool) {
        let (line, _) = line_and_column(self.index, offset);
        if let Some(slot) = self.starts.get_mut(line)
            && slot.is_none_or(|first| offset < first.offset)
        {
            *slot = Some(LineStart {
                offset,
                source_line,
                blank_above,
            });
        }
    }

    fn record_blank_below(&mut self, offset: u32) {
        let (line, _) = line_and_column(self.index, offset);
        self.record_blank_below_line(line);
    }

    /// Record that a blank line follows the last line of `node`.
    fn record_blank_below_node(&mut self, node: &Node<Span>) {
        let below = lines_below_the_first(span_of(node), self.index).end;
        self.record_blank_below_line(below.saturating_sub(1));
    }

    fn record_blank_below_line(&mut self, line: usize) {
        if let Some(below) = self.blank_below.get_mut(line) {
            *below = true;
        }
    }

    /// Whether each line takes a blank line above it.
    ///
    /// A comment that the formatter moved from the end of a line to the line
    /// above comes from the source line of the node below it: the blank line
    /// of that node goes above the comment, not between the two.
    fn blank_lines(&self) -> Vec<bool> {
        let start = |line: usize| self.starts.get(line).copied().flatten();
        let mut blank: Vec<bool> = (0..self.starts.len())
            .map(|line| {
                self.inside_scalar.get(line) != Some(&true)
                    && (start(line).is_some_and(|start| start.blank_above)
                        || line
                            .checked_sub(1)
                            .is_some_and(|above| self.blank_below.get(above) == Some(&true)))
            })
            .collect();
        // The first line of the run of lines that come from one source line,
        // for each line: found in one pass, so that a long run costs no more
        // than its length.
        let mut top_of_run: Vec<usize> = Vec::with_capacity(blank.len());
        for line in 0..blank.len() {
            let source_line = start(line).and_then(|start| start.source_line);
            let above = line.checked_sub(1);
            let continues = source_line.is_some()
                && above.and_then(start).and_then(|start| start.source_line) == source_line;
            let top = above
                .filter(|_| continues)
                .and_then(|above| top_of_run.get(above).copied())
                .unwrap_or(line);
            top_of_run.push(top);
        }
        for (line, top) in top_of_run.into_iter().enumerate() {
            if top < line && blank.get(line) == Some(&true) {
                if let Some(here) = blank.get_mut(line) {
                    *here = false;
                }
                if let Some(there) = blank.get_mut(top) {
                    *there = true;
                }
            }
        }
        blank
    }

    /// Record the lines below the first that the scalar at `span` covers.
    fn record_scalar(&mut self, span: Span) {
        for line in lines_below_the_first(span, self.index) {
            if let Some(inside) = self.inside_scalar.get_mut(line) {
                *inside = true;
            }
        }
    }
}

/// The source side of one document: its lines and the index that numbers them.
struct Source<'a> {
    /// The original text.
    whole: &'a str,
    index: &'a LineIndex,
    lines: &'a Lines<'a>,
}

impl Source<'_> {
    /// The line of `offset`, and whether the blank line above it is kept.
    fn line_with_blank_above(&self, offset: u32, place: Place) -> (usize, bool) {
        let (line, _) = line_and_column(self.index, offset);
        (line, self.lines.blank_above(line, place))
    }
}

/// Walk the `source` node and the `formatted` node printed from it in step and
/// record where each node of the output starts.  A subtree whose shape differs
/// from its source is left out: its lines take no blank line.
fn pair_nodes(
    source: &Node<Span>,
    formatted: &Node<Span>,
    place: Place,
    from: &Source<'_>,
    output: &mut Output<'_>,
) {
    let (source_line, blank_above) =
        from.line_with_blank_above(start_of(source, from.whole), place);
    output.record(
        start_of(formatted, output.whole),
        Some(source_line),
        blank_above,
    );
    match (source, formatted) {
        (Node::Scalar { .. }, Node::Scalar { loc, .. }) => output.record_scalar(*loc),
        (
            Node::Mapping {
                entries: source_entries,
                ..
            },
            Node::Mapping { entries, .. },
        ) if source_entries.len() == entries.len() => {
            for (position, ((source_key, source_value), (key, value))) in
                source_entries.iter().zip(entries).enumerate()
            {
                pair_nodes(source_key, key, place_at(position), from, output);
                pair_nodes(source_value, value, Place::First, from, output);
            }
        }
        (
            Node::Sequence {
                items: source_items,
                ..
            },
            Node::Sequence { items, .. },
        ) if source_items.len() == items.len() => {
            for (position, (source_item, item)) in source_items.iter().zip(items).enumerate() {
                pair_nodes(source_item, item, place_at(position), from, output);
            }
        }
        _ => record_scalars(formatted, output),
    }
}

/// Record the lines inside the scalars below `node`, which take no blank line
/// whether or not the node pairs with a source node.
fn record_scalars(node: &Node<Span>, output: &mut Output<'_>) {
    match node {
        Node::Scalar { loc, .. } => output.record_scalar(*loc),
        Node::Alias { .. } => {}
        Node::Mapping { entries, .. } => {
            for (key, value) in entries {
                record_scalars(key, output);
                record_scalars(value, output);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                record_scalars(item, output);
            }
        }
    }
}

/// The span of `node` without its anchor and tag.
pub(super) const fn span_of(node: &Node<Span>) -> Span {
    let (Node::Scalar { loc, .. }
    | Node::Mapping { loc, .. }
    | Node::Sequence { loc, .. }
    | Node::Alias { loc, .. }) = node;
    *loc
}

/// A comment of the source: its text from the `#`, its line, whether a blank
/// line above it is kept, and whether one below it is.
#[derive(Clone, Copy)]
struct SourceComment<'a> {
    text: &'a str,
    line: usize,
    blank_above: bool,
    blank_below: bool,
}

/// The comments of `document` with the blank line each one keeps.
///
/// A comment takes the place of the node that follows it in the document: a
/// blank line between a key and the comment above its first entry goes like
/// the blank line above that entry.  A comment after the last node separates
/// what follows the root from it; one after the `...` marker stands like a
/// root.  Only a comment on a line of its own has a blank line above it.
///
/// The blank line between a comment and the marker below it is kept: below
/// the last comment before the `---` of the document, and below the last
/// comment of the document when a marker follows it (`marker_follows`: its
/// `...` or the `---` of the next document) and no node stands between the
/// two.
fn source_comments<'a>(
    document: &Document<Span>,
    marker_follows: bool,
    text: &'a str,
    lines: &Lines<'_>,
) -> Vec<SourceComment<'a>> {
    let index = document.line_index();
    let mut places = Vec::new();
    node_places(&document.root, text, Place::First, &mut places);
    places.sort_by_key(|(start, _)| *start);
    let spans = document.comment_spans();
    let after_end = spans
        .len()
        .saturating_sub(document.after_end_comments.len());
    let before_start = document.prefix_comments.len();
    let last_before_start = document
        .explicit_start
        .then(|| before_start.checked_sub(1))
        .flatten();
    let last_before_end = (marker_follows
        && (!document.end_comments.is_empty() || is_empty(&document.root)))
    .then(|| after_end.checked_sub(1))
    .flatten()
    .filter(|last| *last >= before_start);
    spans
        .iter()
        .enumerate()
        .filter_map(|(position, span)| {
            let comment = text.get(span.start as usize..span.end as usize)?;
            let next_node = places.partition_point(|(start, _)| *start <= span.start);
            let place = if position >= after_end {
                Place::First
            } else {
                places
                    .get(next_node)
                    .map_or(Place::Later, |(_, place)| *place)
            };
            let (line, column) = line_and_column(index, span.start);
            Some(SourceComment {
                text: comment,
                line,
                blank_above: lines.starts_line(line, column) && lines.blank_above(line, place),
                blank_below: (last_before_start == Some(position)
                    || last_before_end == Some(position))
                    && lines.starts_line(line, column)
                    && lines.blank_below(line),
            })
        })
        .collect()
}

/// The comments of `text`, which holds no document, with the blank line above
/// each.  `None` when the text does not parse.
fn comments_of_a_stream_without_documents<'a>(
    text: &'a str,
    lines: &Lines<'_>,
) -> Option<Vec<SourceComment<'a>>> {
    let index = LineIndex::new(text);
    let comments = stream_comments(text)?
        .into_iter()
        .map(|(offset, text)| {
            let (line, column) = line_and_column(&index, offset);
            SourceComment {
                text,
                line,
                blank_above: lines.starts_line(line, column)
                    && lines.blank_above(line, Place::Later),
                blank_below: false,
            }
        })
        .collect();
    Some(comments)
}

/// Record where each comment of the output starts.  A comment pairs with the
/// first source comment of the same text that no earlier one took; a comment
/// without a counterpart takes no blank line.
fn pair_comments<'a>(
    source: &[SourceComment<'_>],
    formatted: impl Iterator<Item = (u32, &'a str)>,
    output: &mut Output<'_>,
) {
    // Looked up only, never iterated: the output does not depend on its order.
    let mut by_text: HashMap<&str, VecDeque<SourceComment<'_>>> = HashMap::new();
    for comment in source {
        by_text.entry(comment.text).or_default().push_back(*comment);
    }
    for (offset, text) in formatted {
        let paired = by_text.get_mut(text).and_then(VecDeque::pop_front);
        output.record(
            offset,
            paired.map(|comment| comment.line),
            paired.is_some_and(|comment| comment.blank_above),
        );
        if paired.is_some_and(|comment| comment.blank_below) {
            output.record_blank_below(offset);
        }
    }
}

/// The text of every comment of `documents`, document by document.
fn comment_texts<'a>(documents: &[Document<Span>], text: &'a str) -> Vec<Vec<Option<&'a str>>> {
    documents
        .iter()
        .map(|document| {
            document
                .comment_spans()
                .iter()
                .map(|span| text.get(span.start as usize..span.end as usize))
                .collect()
        })
        .collect()
}

/// Restore the blank lines of `original` in `formatted`.
///
/// `source` are the documents `formatted` was printed from: loaded from
/// `original`, with their spans in it.
///
/// Every line of `formatted` appears in the result once and in the same order;
/// the only lines added are blank lines.  The result ends with a newline.  No
/// blank line is added when `formatted` does not load, or when the blank lines
/// would change the structure, a scalar value or a comment.
pub(super) fn restore_blank_lines(
    original: &str,
    source: &[Document<Span>],
    formatted: &str,
    options: &YamlFormatOptions,
) -> String {
    let formatted_lines: Vec<&str> = source_lines(formatted).collect();
    let unchanged = || with_final_newline(&formatted_lines);
    let Ok(formatted_documents) = options.loader().load(formatted) else {
        return unchanged();
    };
    if formatted_documents.len() != source.len() {
        return unchanged();
    }

    let formatted_index = LineIndex::new(formatted);
    let mut output = Output {
        whole: formatted,
        index: &formatted_index,
        starts: vec![None; formatted_lines.len()],
        inside_scalar: vec![false; formatted_lines.len()],
        blank_below: vec![false; formatted_lines.len()],
    };
    let lines = Lines::new(original, source);

    if source.is_empty() {
        let (Some(source_comments), Some(comments)) = (
            comments_of_a_stream_without_documents(original, &lines),
            stream_comments(formatted),
        ) else {
            return unchanged();
        };
        pair_comments(&source_comments, comments.into_iter(), &mut output);
    }

    for (position, (document, formatted_document)) in
        source.iter().zip(&formatted_documents).enumerate()
    {
        let from = Source {
            whole: original,
            index: document.line_index(),
            lines: &lines,
        };
        pair_nodes(
            &document.root,
            &formatted_document.root,
            Place::First,
            &from,
            &mut output,
        );
        // The blank line between a document and the marker below it stays.
        let marker_follows = document.explicit_end || position + 1 < source.len();
        let below_the_root =
            lines_below_the_first(span_of(&document.root), document.line_index()).end;
        if marker_follows
            && document.end_comments.is_empty()
            && !is_empty(&document.root)
            && !is_empty(&formatted_document.root)
            && lines.blank_below_the_content_above(below_the_root)
        {
            output.record_blank_below_node(&formatted_document.root);
        }
        let comments = formatted_document
            .comment_spans()
            .iter()
            .filter_map(|span| {
                formatted
                    .get(span.start as usize..span.end as usize)
                    .map(|text| (span.start, text))
            });
        pair_comments(
            &source_comments(document, marker_follows, original, &lines),
            comments,
            &mut output,
        );
    }

    let mut result_lines: Vec<&str> = Vec::with_capacity(formatted_lines.len());
    for (line, blank_above) in formatted_lines.iter().zip(output.blank_lines()) {
        // A line that is blank in the formatter's output takes no second
        // blank line above it.
        if blank_above && !line.chars().all(is_white) {
            push_blank(&mut result_lines);
        }
        result_lines.push(line);
    }

    let restored = with_final_newline(&result_lines);
    // One load of the restored text serves both checks.
    let unchanged_by_the_blank_lines = options.loader().load(&restored).is_ok_and(|loaded| {
        same_shape(&loaded, &formatted_documents)
            && same_comments(&loaded, &restored, &formatted_documents, formatted)
    });
    if unchanged_by_the_blank_lines {
        restored
    } else {
        unchanged()
    }
}

/// Whether `loaded`, the documents of `restored`, hold the comments of
/// `documents`, which were loaded from `text`: the same texts in the same order
/// in each document.
fn same_comments(
    loaded: &[Document<Span>],
    restored: &str,
    documents: &[Document<Span>],
    text: &str,
) -> bool {
    comment_texts(loaded, restored) == comment_texts(documents, text)
}

/// Whether `restored` loads to the structure and scalar values of `documents`.
///
/// A blank line in the wrong place can change a value (after an empty `|+`,
/// say).  This check makes the restoration safe wherever a blank line lands:
/// when it fails, the formatter's own output stands.
/// The same check guards the removal of the final line break, which ends the
/// value of a last `|+` scalar.
pub(super) fn same_content(
    restored: &str,
    documents: &[Document<Span>],
    options: &YamlFormatOptions,
) -> bool {
    options
        .loader()
        .load(restored)
        .is_ok_and(|loaded| same_shape(&loaded, documents))
}

/// Whether `loaded` and `documents` have the same structure and scalar values.
fn same_shape(loaded: &[Document<Span>], documents: &[Document<Span>]) -> bool {
    fn shape(node: &Node<Span>, out: &mut Vec<String>) {
        match node {
            Node::Scalar { value, .. } => out.push(format!("={value}")),
            Node::Alias { name, .. } => out.push(format!("*{name}")),
            Node::Mapping { entries, .. } => {
                out.push("{".to_string());
                for (key, value) in entries {
                    shape(key, out);
                    shape(value, out);
                }
                out.push("}".to_string());
            }
            Node::Sequence { items, .. } => {
                out.push("[".to_string());
                for item in items {
                    shape(item, out);
                }
                out.push("]".to_string());
            }
        }
    }
    let shape_of = |documents: &[Document<Span>]| {
        let mut out = Vec::new();
        for document in documents {
            out.push("---".to_string());
            shape(&document.root, &mut out);
        }
        out
    };
    shape_of(loaded) == shape_of(documents)
}

/// Join `output_lines` with `\n` and end the result with a newline.
fn with_final_newline(output_lines: &[&str]) -> String {
    let mut out = output_lines.join("\n");
    out.push('\n');
    out
}

/// Push a blank line unless the output is empty or already ends in one.
fn push_blank(result_lines: &mut Vec<&str>) {
    if result_lines
        .last()
        .is_some_and(|l| !l.chars().all(is_white))
    {
        result_lines.push("");
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// `restore_blank_lines` for an `original` that loads.
    fn restore(original: &str, formatted: &str) -> String {
        restore_with(original, formatted, &YamlFormatOptions::default())
    }

    fn restore_with(original: &str, formatted: &str, options: &YamlFormatOptions) -> String {
        let documents = rlsp_yaml_parser::load(original).expect("test input must parse");
        restore_blank_lines(original, &documents, formatted, options)
    }

    fn with_limit(max_nesting_depth: usize) -> YamlFormatOptions {
        YamlFormatOptions {
            max_nesting_depth,
            ..YamlFormatOptions::default()
        }
    }

    const THREE_LEVELS: &str = "a:\n  b:\n    c: 1\n    d: 2\n";

    #[rstest]
    #[case::at_the_limit(3, "a:\n  b:\n    c: 1\n\n    d: 2\n")]
    #[case::one_level_over_the_limit(2, THREE_LEVELS)]
    fn restore_blank_lines_loads_the_formatted_text_within_the_limit(
        #[case] limit: usize,
        #[case] expected: &str,
    ) {
        let original = "a:\n  b:\n    c: 1\n\n    d: 2\n";
        assert_eq!(
            restore_with(original, THREE_LEVELS, &with_limit(limit)),
            expected
        );
    }

    #[rstest]
    #[case::at_the_limit(3, true)]
    #[case::one_level_over_the_limit(2, false)]
    fn same_content_loads_the_restored_text_within_the_limit(
        #[case] limit: usize,
        #[case] expected: bool,
    ) {
        let documents = rlsp_yaml_parser::load(THREE_LEVELS).expect("test input must parse");
        assert_eq!(
            same_content(THREE_LEVELS, &documents, &with_limit(limit)),
            expected
        );
    }

    #[rstest]
    #[case::before_content_line("# a\n\nb: 1\n", "# a\nb: 1\n", "# a\n\nb: 1\n")]
    #[case::before_comment_line("a: 1\n\n# c\nb: 2\n", "a: 1\n# c\nb: 2\n", "a: 1\n\n# c\nb: 2\n")]
    #[case::several_blank_lines_collapse("a: 1\n\n\n\nb: 2\n", "a: 1\nb: 2\n", "a: 1\n\nb: 2\n")]
    #[case::leading_blank_lines_are_dropped("\n\na: 1\n", "a: 1\n", "a: 1\n")]
    #[case::crlf_source("a: 1\r\n\r\nb: 2\r\n", "a: 1\nb: 2\n", "a: 1\n\nb: 2\n")]
    #[case::lone_cr_source("a: 1\r\rb: 2\r", "a: 1\nb: 2\n", "a: 1\n\nb: 2\n")]
    #[case::line_of_spaces_and_tabs_is_blank("a: 1\n \t\nb: 2\n", "a: 1\nb: 2\n", "a: 1\n\nb: 2\n")]
    #[case::comment_changed_whitespace(
        "a: 1 # c\n\nb: 2\n",
        "a: 1  # c\nb: 2\n",
        "a: 1  # c\n\nb: 2\n"
    )]
    #[case::rewritten_line_keeps_the_blank_lines_after_it(
        "a: \"x\"\n\nb: 1\n\nc: 2\n",
        "a: x\nb: 1\nc: 2\n",
        "a: x\n\nb: 1\n\nc: 2\n"
    )]
    #[case::value_with_fewer_lines_keeps_the_blank_line_after_it(
        "a: x\n  y\n\nb: 1\n",
        "a: x y\nb: 1\n",
        "a: x y\n\nb: 1\n"
    )]
    #[case::sequence_items("- a\n\n- b\n", "- a\n- b\n", "- a\n\n- b\n")]
    #[case::empty_sequence_items(
        "- a\n\n-\n\n-\n- b\n",
        "- a\n-\n-\n- b\n",
        "- a\n\n-\n\n-\n- b\n"
    )]
    #[case::empty_value_before_a_comment(
        "a:\n\n# c\nb: 1\n",
        "a:\n# c\nb: 1\n",
        "a:\n\n# c\nb: 1\n"
    )]
    #[case::second_entry_of_a_nested_mapping(
        "- a: 1\n\n  b: 2\n",
        "- a: 1\n  b: 2\n",
        "- a: 1\n\n  b: 2\n"
    )]
    #[case::comment_above_a_first_entry(
        "g:\n  # c\n\n  h: 1\n",
        "g:\n  # c\n  h: 1\n",
        "g:\n  # c\n\n  h: 1\n"
    )]
    #[case::comment_below_a_document_start(
        "---\n# c\n\na: 1\n",
        "---\n# c\na: 1\n",
        "---\n# c\n\na: 1\n"
    )]
    #[case::end_comment("a: 1\n\n# e\n", "a: 1\n# e\n", "a: 1\n\n# e\n")]
    #[case::comments_after_the_document_end(
        "a: 1\n...\n# y\n\n# z\n",
        "a: 1\n...\n# y\n# z\n",
        "a: 1\n...\n# y\n\n# z\n"
    )]
    #[case::comment_in_a_flow_collection_on_more_lines_than_the_source(
        "k: [a, # c\n\n  # d\n  b]\n",
        "k:\n  [\n    a, # c\n    # d\n    b,\n  ]\n",
        "k:\n  [\n    a, # c\n\n    # d\n    b,\n  ]\n"
    )]
    #[case::no_blank_line_between_comment_and_its_line(
        "# a\n# b\nc: 1\n",
        "# a\n# b\nc: 1\n",
        "# a\n# b\nc: 1\n"
    )]
    fn restores_the_blank_lines_of_the_original(
        #[case] original: &str,
        #[case] formatted: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(restore(original, formatted), expected);
    }

    // A blank line below a key, a `-`, a `---` or a `...` separates nothing:
    // Prettier removes it, and so does the formatter.
    #[rstest]
    #[case::between_a_key_and_its_first_entry("g:\n\n  h: 1\nk: 2\n", "g:\n  h: 1\nk: 2\n")]
    #[case::between_a_key_and_its_first_item("k:\n\n  - a\n", "k:\n  - a\n")]
    #[case::between_a_key_and_the_comment_above_its_first_entry(
        "g:\n\n  # c\n  h: 1\n",
        "g:\n  # c\n  h: 1\n"
    )]
    #[case::between_a_key_and_its_value_on_the_next_line("b:\n\n  2\n", "b: 2\n")]
    #[case::below_a_document_start_and_below_a_document_end(
        "a: 1\n---\n\nb: 2\n...\n\n---\nc: 3\n",
        "a: 1\n---\nb: 2\n...\n---\nc: 3\n"
    )]
    #[case::between_a_document_start_and_a_comment("---\n\n# c\na: 1\n", "---\n# c\na: 1\n")]
    #[case::between_a_document_end_and_a_comment("a: 1\n...\n\n# z\n", "a: 1\n...\n# z\n")]
    #[case::before_a_closing_bracket(
        "k: [\n  a, # c\n  b\n\n  ]\n",
        "k:\n  [\n    a, # c\n    b,\n  ]\n"
    )]
    fn a_blank_line_that_separates_nothing_is_removed(
        #[case] original: &str,
        #[case] formatted: &str,
    ) {
        assert_eq!(restore(original, formatted), formatted);
    }

    #[rstest]
    #[case::above_the_comment_and_not_below_it(
        "a: 1\n\nb: # c\n  2\n",
        "a: 1\n# c\nb: 2\n",
        "a: 1\n\n# c\nb: 2\n"
    )]
    #[case::not_for_a_comment_of_another_line(
        "--- # c\n\na: 1\n",
        "---\n# c\na: 1\n",
        "---\n# c\n\na: 1\n"
    )]
    fn a_comment_moved_above_its_line_takes_the_blank_line_of_that_line(
        #[case] original: &str,
        #[case] formatted: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(restore(original, formatted), expected);
    }

    #[rstest]
    #[case::before_the_next_document(
        "a: 1\n# d\n\n---\nb: 2\n",
        "a: 1\n# d\n---\nb: 2\n",
        "a: 1\n# d\n\n---\nb: 2\n"
    )]
    #[case::before_the_document_end("a: 1\n# d\n\n...\n", "a: 1\n# d\n...\n", "a: 1\n# d\n\n...\n")]
    #[case::not_at_the_end_of_the_input("a: 1\n# d\n\n", "a: 1\n# d\n", "a: 1\n# d\n")]
    #[case::before_the_start_of_the_document(
        "# p\n\n---\na: 1\n",
        "# p\n---\na: 1\n",
        "# p\n\n---\na: 1\n"
    )]
    #[case::not_above_a_blank_line_of_the_output(
        "# a\n---\n# b\n\n---\n# c\n",
        "# a\n---\n# b\n\n---\n# c\n",
        "# a\n---\n# b\n\n---\n# c\n"
    )]
    fn the_blank_line_between_the_last_comment_of_a_document_and_a_marker(
        #[case] original: &str,
        #[case] formatted: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(restore(original, formatted), expected);
    }

    // A blank line of the input above a `---` or `...` stays when the document
    // above the marker has content or a comment; several print as one.
    #[rstest]
    #[case::two_entries("a: 1\nb: 2\n\n---\nc: 3\n", "a: 1\nb: 2\n\n---\nc: 3\n")]
    #[case::several_blank_lines("- a\n- b\n\n\n\n---\nc: 3\n", "- a\n- b\n\n---\nc: 3\n")]
    #[case::one_entry("a: 1\n\n---\nc: 3\n", "a: 1\n\n---\nc: 3\n")]
    #[case::nested_content(
        "a:\n  b: 1\n  c: 2\n\n---\nd: 3\n",
        "a:\n  b: 1\n  c: 2\n\n---\nd: 3\n"
    )]
    #[case::block_scalar("a: |\n  x\n\n---\nc: 3\n", "a: |\n  x\n\n---\nc: 3\n")]
    #[case::comment_on_the_last_line("a: 1 # c\n\n---\nc: 3\n", "a: 1 # c\n\n---\nc: 3\n")]
    #[case::flow_collection("[a, b]\n\n---\nc: 3\n", "[a, b]\n\n---\nc: 3\n")]
    #[case::scalar("a\n\n---\nc\n", "a\n\n---\nc\n")]
    #[case::above_a_document_end("a: 1\n\n...\n---\nc: 3\n", "a: 1\n\n...\n---\nc: 3\n")]
    #[case::above_the_last_document_end("a: 1\n---\nc: 3\n\n...\n", "a: 1\n---\nc: 3\n\n...\n")]
    #[case::below_a_comment_after_the_content(
        "a: 1\n# c\n\n---\nc: 3\n",
        "a: 1\n# c\n\n---\nc: 3\n"
    )]
    #[case::below_a_document_of_comments(
        "a: 1\n---\n# c\n\n---\nc: 3\n",
        "a: 1\n---\n# c\n\n---\nc: 3\n"
    )]
    #[case::below_a_last_document_of_comments("a: 1\n---\n# c\n\n...\n", "a: 1\n---\n# c\n\n...\n")]
    #[case::below_a_comment_before_the_first_document_start(
        "# c\n\n---\nc: 3\n",
        "# c\n\n---\nc: 3\n"
    )]
    #[case::below_a_comment_between_two_markers(
        "a: 1\n...\n# c\n\n---\nc: 3\n",
        "a: 1\n...\n# c\n\n---\nc: 3\n"
    )]
    #[case::not_below_the_markers("a: 1\n...\n\n---\n\nc: 3\n", "a: 1\n...\n---\nc: 3\n")]
    #[case::not_at_the_end_of_the_input("a: 1\nb: 2\n\n", "a: 1\nb: 2\n")]
    #[case::not_below_an_empty_document("---\n\n---\nc: 3\n", "---\n---\nc: 3\n")]
    #[case::no_blank_line("a: 1\nb: 2\n---\nc: 3\n", "a: 1\nb: 2\n---\nc: 3\n")]
    fn the_blank_line_between_a_document_and_the_marker_below_it(
        #[case] original: &str,
        #[case] expected: &str,
    ) {
        let formatted: String = original
            .lines()
            .filter(|line| !line.is_empty())
            .flat_map(|line| [line, "\n"])
            .collect();
        assert_eq!(restore(original, &formatted), expected);
    }

    #[test]
    fn never_adds_a_line_that_is_missing_from_formatted() {
        assert_eq!(restore("a: 1 # x\n# y\n", "a: 1\n"), "a: 1\n");
    }

    #[test]
    fn keeps_a_comment_line_that_the_original_lacks() {
        let formatted = "---\n# c\na: 1\n";
        assert_eq!(
            restore("--- # c\n\na: 1\n", formatted),
            "---\n# c\n\na: 1\n"
        );
    }

    #[test]
    fn keeps_a_comment_line_that_moved() {
        let formatted = "a: v\n# c\n";
        assert_eq!(restore("a:\n  # c\n  v\n", formatted), formatted);
    }

    #[rstest]
    #[case::moved_comment("--- # c\n\na: 1\n\nb: 2\n", "---\n# c\na: 1\nb: 2\n")]
    #[case::dropped_directive("%YAML 1.2 # c\n---\n\na: 1\n", "# c\n---\na: 1\n")]
    #[case::block_scalar("a: |\n  t\n\n  # d\n\nb: 1\n", "a: |\n  t\n  # d\nb: 1\n")]
    #[case::comment_only("# a\n\n\n# b\n", "# a\n# b\n")]
    fn only_blank_lines_are_added(#[case] original: &str, #[case] formatted: &str) {
        let restored = restore(original, formatted);
        let without_blank_lines = |s: &str| {
            s.lines()
                .filter(|l| !l.trim().is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            without_blank_lines(&restored),
            without_blank_lines(formatted)
        );
    }

    #[rstest]
    #[case::keeps_the_blank_line_between_two_comments(
        "# a\n\n\n# b\n",
        "# a\n# b\n",
        "# a\n\n# b\n"
    )]
    #[case::drops_the_blank_lines_above_the_first_comment("\n\n# a\n", "# a\n", "# a\n")]
    #[case::without_a_final_line_break("# a\n\n# b", "# a\n# b\n", "# a\n\n# b\n")]
    #[case::after_a_byte_order_mark("\u{feff}# a\n\n# b\n", "# a\n# b\n", "# a\n\n# b\n")]
    #[case::with_multibyte_text(
        "# \u{e9}\n\n# \u{1f600} b\n",
        "# \u{e9}\n# \u{1f600} b\n",
        "# \u{e9}\n\n# \u{1f600} b\n"
    )]
    fn a_stream_of_comments_alone(
        #[case] original: &str,
        #[case] formatted: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(restore(original, formatted), expected);
    }

    #[rstest]
    #[case::blank_line_inside_block_is_not_added(
        "a: |\n  x\n\n  y\nb: 1\n",
        "a: |\n  x\n  y\nb: 1\n",
        "a: |\n  x\n  y\nb: 1\n"
    )]
    #[case::block_line_does_not_pair_with_a_line_outside(
        "a: 1\n\nb: \"y\"\nc: |\n  b: \"y\"\n  z\n",
        "a: 1\nb: y\nc: |\n  b: \"y\"\n  z\n",
        "a: 1\n\nb: y\nc: |\n  b: \"y\"\n  z\n"
    )]
    #[case::blank_line_after_block_separates_it_from_the_next_line(
        "a: |\n  x\n\nb: 1\n",
        "a: |\n  x\nb: 1\n",
        "a: |\n  x\n\nb: 1\n"
    )]
    #[case::blank_line_before_block_is_restored(
        "a: 1\n\nb: |\n  x\n",
        "a: 1\nb: |\n  x\n",
        "a: 1\n\nb: |\n  x\n"
    )]
    #[case::blank_lines_of_the_value_are_not_doubled(
        "a: |+\n  x\n\nb: 1\n",
        "a: |+\n  x\n\nb: 1\n",
        "a: |+\n  x\n\nb: 1\n"
    )]
    #[case::hash_lines_in_block_scalar_stay(
        "a: |\n  t\n\n  # d\n",
        "a: |\n  t\n\n  # d\n",
        "a: |\n  t\n\n  # d\n"
    )]
    #[case::line_of_a_multi_line_plain_scalar(
        "- a\n\n- b\n  c\n",
        "- a\n- b\n  c\n",
        "- a\n\n- b\n  c\n"
    )]
    fn leaves_scalars_alone(
        #[case] original: &str,
        #[case] formatted: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(restore(original, formatted), expected);
    }

    // The second item starts on the line that continues the first: a blank
    // line there would be a line break in the value of the first.
    #[test]
    fn no_blank_line_goes_into_a_scalar_that_another_node_follows_on_its_last_line() {
        let original = "[a,\n\n b]\n";
        let formatted = "[a\n  x, b]\n";
        let documents = rlsp_yaml_parser::load(original).expect("test input must parse");
        assert_eq!(
            restore_blank_lines(
                original,
                &documents,
                formatted,
                &YamlFormatOptions::default()
            ),
            formatted
        );
    }

    #[test]
    fn drops_the_restoration_when_a_blank_line_would_change_a_value() {
        // The blank line above the second `c` would land after the empty `|+`
        // of the first and become part of its value.
        let original = "c: |+\n\nd: |+\n";
        let formatted = "c: |+\nd: |+\n";
        assert_eq!(restore(original, formatted), formatted);
    }

    #[test]
    fn a_subtree_of_another_shape_takes_no_blank_line() {
        let original = "a:\n  - x\n\n  - y\nb: 1\n\nc: 2\n";
        let formatted = "a:\n  - x\nb: 1\nc: 2\n";
        assert_eq!(restore(original, formatted), "a:\n  - x\nb: 1\n\nc: 2\n");
    }

    #[test]
    fn output_with_another_number_of_documents_takes_no_blank_line() {
        let formatted = "a: 1\nb: 2\n---\nc: 3\n";
        assert_eq!(restore("a: 1\n\nb: 2\n", formatted), formatted);
    }

    #[test]
    fn same_comments_fails_when_a_comment_differs() {
        let formatted = "a: 1 # c\nb: 2\n";
        let documents = rlsp_yaml_parser::load(formatted).expect("test input must parse");
        let same = |restored: &str| {
            let loaded = rlsp_yaml_parser::load(restored).expect("test input must parse");
            same_comments(&loaded, restored, &documents, formatted)
        };
        assert!(same(formatted));
        assert!(!same("a: 1 # d\nb: 2\n"));
        assert!(!same("a: 1\nb: 2\n"));
    }

    #[test]
    fn a_long_run_of_lines_from_one_source_line_takes_one_blank_line() {
        let items: Vec<String> = (0..100_000).map(|n| format!("a{n}")).collect();
        let original = format!("x: 1\n\nk: [{}]\n", items.join(", "));
        let formatted = format!("x: 1\nk:\n  - {}\n", items.join("\n  - "));
        let expected = format!("x: 1\n\nk:\n  - {}\n", items.join("\n  - "));
        assert_eq!(restore(&original, &formatted), expected);
    }

    // Each of the three lines below `x: 1` comes from the one source line
    // under the blank line: the blank line goes above the first of them.
    #[test]
    fn lines_from_one_source_line_under_a_blank_line_take_it_above_the_first() {
        assert_eq!(
            restore(
                "x: 1\n\nk: [a, b]\n\ny: 2\n",
                "x: 1\nk:\n  - a\n  - b\ny: 2\n"
            ),
            "x: 1\n\nk:\n  - a\n  - b\n\ny: 2\n"
        );
    }

    #[test]
    fn many_comments_of_one_text_keep_their_blank_lines() {
        let original = "# x\n\n".repeat(10_000);
        let formatted = "# x\n".repeat(10_000);
        let expected = format!("{}# x\n", "# x\n\n".repeat(9_999));
        assert_eq!(restore_comments(&original, &formatted), expected);
    }

    /// `restore_blank_lines` for a stream that holds no document.
    fn restore_comments(original: &str, formatted: &str) -> String {
        restore_blank_lines(original, &[], formatted, &YamlFormatOptions::default())
    }
}
