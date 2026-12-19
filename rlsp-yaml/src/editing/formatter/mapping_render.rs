// SPDX-License-Identifier: MIT

use std::collections::HashSet;
use std::{iter, ptr};

use rlsp_fmt::{
    Doc, concat, flat_alt, group, hard_line, head_then, indent, join, line, line_suffix, text,
};
use rlsp_yaml_parser::CollectionStyle;
use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Chomp, ScalarStyle, Span};

use super::blank_lines::span_of;
use super::node_to_doc::{
    block_scalar_parts, prints_block_header, prints_no_text, renders_empty, value_to_doc,
};
use super::options::{Print, YamlFormatOptions};
use super::properties::{collection_properties, empty_scalar_prints_tag, is_set};

/// The colon that ends a key whose value is a block collection, followed by the
/// collection's properties on the same line: `: &anchor !tag`, or `bare_colon`
/// (`:` or ` :`) when the collection carries none.  A key that needs the space
/// before its colon (`*a : &x`) keeps it.
fn collection_colon(bare_colon: &str, node: &Node<Span>, print: Print<'_>) -> Doc {
    collection_properties(node, print).map_or_else(
        || text(bare_colon),
        |props| text(format!("{bare_colon} {props}")),
    )
}

/// The comment to print at the end of the line a node is printed on: its
/// trailing comment, unless the node is a block scalar whose header line carries
/// it.  After a block scalar's content it would be part of the value.
pub(super) fn line_end_comment(node: &Node<Span>) -> Option<&str> {
    if prints_block_header(node) {
        None
    } else {
        node.trailing_comment()
    }
}

/// A comment at the end of a line: one space, then the comment.  Nothing when
/// there is none.  The comment does not count toward the width of its line, as
/// in Prettier's output.
pub(super) fn trailing_comment_doc(comment: Option<&str>) -> Doc {
    line_suffix(comment.map_or_else(String::new, |c| format!(" {c}")))
}

/// Append a comment to the end of the last line of `doc`.
pub(super) fn with_line_end_comment(doc: Doc, comment: Option<&str>) -> Doc {
    concat(vec![doc, trailing_comment_doc(comment)])
}

/// Print each comment on its own line above `doc`.
pub(super) fn with_comments_above<'a>(
    doc: Doc,
    comments: impl IntoIterator<Item = &'a str>,
) -> Doc {
    let mut parts: Vec<Doc> = comments
        .into_iter()
        .flat_map(|c| [text(c.to_string()), hard_line()])
        .collect();
    if parts.is_empty() {
        return doc;
    }
    parts.push(doc);
    concat(parts)
}

/// Where the comments of a mapping entry print.  The entry's value line has one
/// slot for a comment.  A comment that stays on its line takes it; the other
/// moves to its own line above the entry.
struct EntryComments<'a> {
    above: Option<&'a str>,
    slot: Option<&'a str>,
}

/// Place the comment on the key's line and the comment on the value's line.
/// Each stays on its line when the output has that line and a slot on it: the
/// value line of the entry.  A key comment shares that line with a value that
/// prints on the key's line; when that value has a comment of its own, the key
/// comment moves above the entry.  A block scalar with a comment on its header,
/// and an empty value with a comment, keep `?` instead and do not come here
/// (see `comments_keep_question_mark`).  A value
/// that stays below the key's comment does not come here (see
/// `key_comment_before_value_below`).
fn place_entry_comments<'a>(
    key_comment: Option<&'a str>,
    value_comment: Option<&'a str>,
) -> EntryComments<'a> {
    match (key_comment, value_comment) {
        (Some(key), Some(_)) => EntryComments {
            above: Some(key),
            slot: value_comment,
        },
        (key, value) => EntryComments {
            above: None,
            slot: key.or(value),
        },
    }
}

/// Prepend anchor and user-defined tag node properties to a collection Doc.
///
/// For **block** collections the properties must appear on their own line — emitting
/// `&anchor ` as inline text before the first block indicator (`-` or `key:`) produces
/// invalid YAML such as `&anchor - item`.  A `hard_line()` separates the properties
/// from the collection content.
///
/// For **flow** collections the properties stay inline: `&anchor {key: val}`.
///
/// The properties are the anchor and the tag `collection_properties` prints for
/// `node`, in the order they were written.
pub(super) fn prepend_collection_properties(
    doc: Doc,
    node: &Node<Span>,
    print: Print<'_>,
    style: CollectionStyle,
) -> Doc {
    let props = collection_properties(node, print);

    let Some(props_str) = props else {
        return doc;
    };

    match style {
        CollectionStyle::Block => {
            // Block collections: properties on own line, then hard-break to content.
            concat(vec![text(props_str), hard_line(), doc])
        }
        CollectionStyle::Flow => {
            // Flow collections: properties inline before the opening bracket.
            concat(vec![text(format!("{props_str} ")), doc])
        }
    }
}

/// What decides the form of the entries of a block mapping besides the entries
/// themselves: what the first entry follows on the line above it, where a key
/// can read as something else (see `forced_explicit_key`), and whether the
/// mapping is a set.
#[derive(Clone, Copy)]
pub(super) struct Lead {
    /// The mapping's anchor or tag is printed there.
    pub(super) properties: bool,
    /// The mapping is a set (`!!set`): its members print as `? key`.
    pub(super) set: bool,
    /// The byte offset where the mapping starts: the `?` of its first entry,
    /// or its first key.  A `?` before it is not the first entry's.
    pub(super) start: u32,
}

impl Lead {
    /// The lead of the block mapping `node`.  Its properties lead it also
    /// when the caller keeps them in the text before it.
    pub(super) fn of(node: &Node<Span>, print: Print<'_>) -> Self {
        Self {
            properties: collection_properties(node, print).is_some()
                || print.tree.stands_below_properties(node),
            set: is_set(node),
            start: span_of(node).start,
        }
    }
}

/// The form a block mapping entry prints in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyForm {
    /// `key: value`, or `? key` and `: value` where the key needs it.
    AsNeeded,
    /// `? key` and `: value` (see `forced_explicit_key`).
    Explicit,
    /// `? key` alone, with no `:` line: an entry whose value prints nothing
    /// (see `prints_key_alone`).
    KeyAlone,
}

/// Convert a YAML mapping to its Doc and the comments above its first entry, for
/// a caller that puts the mapping's properties before the first entry: the
/// comments print above them, as a reader of the output attaches a comment under
/// the properties to the first entry or the document, not to the collection.
pub(super) fn mapping_to_parts<'a>(
    entries: &'a [(Node<Span>, Node<Span>)],
    style: CollectionStyle,
    print: Print<'_>,
    lead: Lead,
) -> Entry<'a> {
    if entries.is_empty() {
        return Entry {
            above: Vec::new(),
            doc: text("{}"),
        };
    }

    let effective_style = if print.options.format_enforce_block_style {
        CollectionStyle::Block
    } else {
        style
    };

    match effective_style {
        CollectionStyle::Flow => Entry {
            above: Vec::new(),
            doc: flow_mapping_to_doc(entries, print),
        },
        CollectionStyle::Block => block_mapping_parts(entries, print, lead),
    }
}

/// Convert the entries of a block mapping to their Doc and the comments above
/// the first one.  A caller that puts text before the first entry (`- ` or `? `)
/// prints these above that text: between the text and the entry, they would be
/// read as the comments of the collection.
///
/// `lead` tells what the first entry follows: the mapping's properties, where a
/// first key that is a collection would take them (see `forced_explicit_key`).
pub(super) fn block_mapping_parts<'a>(
    entries: &'a [(Node<Span>, Node<Span>)],
    print: Print<'_>,
    lead: Lead,
) -> Entry<'a> {
    let previous_values = iter::once(None).chain(entries.iter().map(|(_, value)| Some(value)));
    let next_keys = entries
        .iter()
        .skip(1)
        .map(|(key, _)| Some(key))
        .chain(iter::once(None));
    join_entries(
        entries.iter().zip(previous_values).zip(next_keys).map(
            |(((key, value), previous), next_key)| {
                let explicit = forced_explicit_key(previous, key, lead, print);
                let neighbors = Neighbors {
                    previous,
                    mapping_start: lead.start,
                    next_key,
                };
                let form = if prints_key_alone(key, value, neighbors, lead.set || explicit, print) {
                    KeyForm::KeyAlone
                } else if explicit || comments_keep_question_mark(key, value, lead.set, print) {
                    KeyForm::Explicit
                } else {
                    KeyForm::AsNeeded
                };
                entry_to_parts(key, value, print, form)
            },
        ),
        "{}",
    )
}

/// Whether the comments of an entry keep it written with `?`, each on its own
/// line: a member of a set whose empty value has a comment (`? a` above
/// `: # c`), where `a: # c` would give the comment to the key, which then
/// prints `? a # c`; and a key with a comment at the end of its line whose
/// value prints nothing but has a comment, or is a block scalar with a comment
/// on its header (`? a # c` above `: # d` or `: | # d`): the `:` line of `a:`
/// has room for one comment.
fn comments_keep_question_mark(
    key: &Node<Span>,
    value: &Node<Span>,
    set: bool,
    print: Print<'_>,
) -> bool {
    let value_line_comment = value.trailing_comment().is_some()
        && (renders_empty(value, print)
            || matches!(
                value,
                Node::Scalar {
                    style: ScalarStyle::Literal(_) | ScalarStyle::Folded(_),
                    ..
                }
            ));
    value_line_comment && (set || key.trailing_comment().is_some())
}

/// What stands around an entry of a block mapping.
#[derive(Clone, Copy)]
struct Neighbors<'a> {
    /// The value of the entry before it.
    previous: Option<&'a Node<Span>>,
    /// The byte offset where the mapping starts (see `Lead`).
    mapping_start: u32,
    /// The key of the entry after it.
    next_key: Option<&'a Node<Span>>,
}

impl Neighbors<'_> {
    /// The byte offset where the text of the entry can start: the end of the
    /// value before it, or the start of the mapping for the first entry.
    fn text_start(self) -> usize {
        self.previous
            .map_or(self.mapping_start as usize, end_of_last_node)
    }
}

/// Whether an entry prints as `? key` with no `:` line, as Prettier prints it:
/// an entry whose value prints nothing and has no comment, which would need the
/// `:` line, and whose key prints with `?` anyway: a member of a set, a key
/// that `explicit` forces, a collection or block scalar key, a key longer than
/// an implicit key, and a key with a comment after it that was written after a
/// `?` (`? a # c`; `a: # c` stays).
///
/// The key prints something, and so does the next key: an entry whose key
/// prints nothing starts with its `:`, which on the line below a `? key` would
/// be read as that key's value.  A key of properties alone that has a comment
/// keeps the form `&a : # c`: the `?` line of a key without text has no place
/// for the comment (see `explicit_key_to_doc`).  A key that ends in a block
/// scalar with the keep indicator (`|+`) keeps the `:` line: every blank line
/// after its text would belong to the scalar, so the blank lines of the input
/// below the entry could not print.
fn prints_key_alone(
    key: &Node<Span>,
    value: &Node<Span>,
    neighbors: Neighbors<'_>,
    explicit: bool,
    print: Print<'_>,
) -> bool {
    renders_empty(value, print)
        && value.leading_comments().is_empty()
        && value.trailing_comment().is_none()
        && !renders_empty(key, print)
        && !(prints_no_text(key, print) && key.trailing_comment().is_some())
        && !neighbors
            .next_key
            .is_some_and(|key| renders_empty(key, print))
        && !ends_in_a_keep_block_scalar(key)
        && (explicit
            || needs_explicit_key(key)
            || exceeds_implicit_key_limit(key, print)
            || (key.trailing_comment().is_some()
                && written_after_a_question_mark(key, neighbors, print)))
}

/// Whether the last text `node` prints is a block scalar with the keep
/// indicator: `node` itself, or the last node of its last item or entry.  The
/// walk follows one node per level, without recursion.
fn ends_in_a_keep_block_scalar(node: &Node<Span>) -> bool {
    let mut last = node;
    loop {
        last = match last {
            Node::Scalar {
                style: ScalarStyle::Literal(Chomp::Keep) | ScalarStyle::Folded(Chomp::Keep),
                ..
            } => return true,
            Node::Sequence { items, .. } => match items.last() {
                Some(item) => item,
                None => return false,
            },
            // A value with no text prints after its key, on the `:` line.
            Node::Mapping { entries, .. } => match entries.last() {
                Some((
                    key,
                    Node::Scalar {
                        value,
                        style: ScalarStyle::Plain,
                        ..
                    },
                )) if value.is_empty() => key,
                Some((_, value)) => value,
                None => return false,
            },
            Node::Scalar { .. } | Node::Alias { .. } => return false,
        };
    }
}

/// Whether `key` was written after the `?` of an explicit entry: before the
/// key, with its anchor and tag, stand only blanks and line breaks back to a
/// `?`, and before that `?` on its line only indentation and the indicators
/// `-`, `?` and `:`, and the `?` stands where the text of the entry can start
/// or after it (see `Neighbors::text_start`).  A `?` in a comment or a
/// scalar does not count: a block scalar or a plain scalar over several lines
/// can end in a line of only `?`.  Nor does the `?` of an outer entry whose
/// key is this mapping (`? a: # c`).  A span outside the source counts as no
/// `?`.
fn written_after_a_question_mark(
    key: &Node<Span>,
    neighbors: Neighbors<'_>,
    print: Print<'_>,
) -> bool {
    let Some(before) = print.tree.source.get(..start_with_properties(key) as usize) else {
        return false;
    };
    let Some(before_question_mark) = before
        .trim_end_matches([' ', '\t', '\n', '\r'])
        .strip_suffix('?')
    else {
        return false;
    };
    let line_start = before_question_mark
        .rfind(['\n', '\r'])
        .map_or(0, |i| i + 1);
    before.len() > before_question_mark.len() + 1
        && before_question_mark.len() >= neighbors.text_start()
        && before_question_mark.get(line_start..).is_some_and(|line| {
            line.split([' ', '\t'])
                .all(|token| matches!(token, "" | "-" | "?" | ":"))
        })
}

/// The byte offset where the text of `node` ends: the end of `node` or of the
/// last node inside it, whichever comes last.  The walk follows one node per
/// level, without recursion.
fn end_of_last_node(node: &Node<Span>) -> usize {
    let mut end = span_of(node).end;
    let mut last = node;
    loop {
        last = match last {
            Node::Sequence { items, .. } => match items.last() {
                Some(item) => item,
                None => return end as usize,
            },
            Node::Mapping { entries, .. } => match entries.last() {
                Some((key, value)) => {
                    end = end.max(span_of(key).end);
                    value
                }
                None => return end as usize,
            },
            Node::Scalar { .. } | Node::Alias { .. } => return end as usize,
        };
        end = end.max(span_of(last).end);
    }
}

/// Whether an entry prints with `? ` although its key does not need it
/// (see `block_mapping_parts`): `previous` is the value of the entry before it,
/// `None` for the first entry, whose key may sit below its mapping's properties.
/// Only a collection key is forced.  Below the properties of its mapping, the
/// parser attaches the properties on the line above `[b]: 1` to the key (`!m`
/// above it is the key's tag, not the mapping's); a key that prints properties
/// of its own keeps them, and those above stay the mapping's.  The check reads
/// the properties the key prints, so a key whose only tag an option removes
/// stays forced.  After a value with no text, a
/// collection key with properties keeps `? ` so that its properties stay apart
/// from the value's; the shorter form reads the same.
fn forced_explicit_key(
    previous: Option<&Node<Span>>,
    key: &Node<Span>,
    lead: Lead,
    print: Print<'_>,
) -> bool {
    previous.map_or_else(
        || lead.properties && is_collection(key) && collection_properties(key, print).is_none(),
        |previous| prints_no_text(previous, print) && is_collection_with_properties(key, print),
    )
}

/// Where `node` starts in the source with its anchor and tag; its span starts
/// after them.
fn start_with_properties(node: &Node<Span>) -> u32 {
    [node.anchor_loc(), node.tag_loc()]
        .into_iter()
        .flatten()
        .fold(span_of(node).start, |start, span| start.min(span.start))
}

/// Whether `node` is a collection that prints an anchor or a tag.
fn is_collection_with_properties(node: &Node<Span>, print: Print<'_>) -> bool {
    is_collection(node) && collection_properties(node, print).is_some()
}

const fn is_collection(node: &Node<Span>) -> bool {
    matches!(node, Node::Mapping { .. } | Node::Sequence { .. })
}

/// Whether `node` is a collection with entries that prints as a block collection:
/// with the style `Block`, or with any style when `enforce_block` is set (the
/// option that prints every collection as block).
pub(super) const fn is_block_collection(node: &Node<Span>, enforce_block: bool) -> bool {
    match node {
        Node::Mapping { entries, style, .. } => {
            !entries.is_empty() && (enforce_block || matches!(style, CollectionStyle::Block))
        }
        Node::Sequence { items, style, .. } => {
            !items.is_empty() && (enforce_block || matches!(style, CollectionStyle::Block))
        }
        Node::Scalar { .. } | Node::Alias { .. } => false,
    }
}

/// Join the Docs of the entries of a block collection, one per line, and take
/// the comments above the first one apart.  `empty` is printed for no entry.
pub(super) fn join_entries<'a>(
    mut entries: impl Iterator<Item = Entry<'a>>,
    empty: &str,
) -> Entry<'a> {
    let Some(Entry { above, doc: first }) = entries.next() else {
        return Entry {
            above: Vec::new(),
            doc: text(empty),
        };
    };
    let rest = entries.map(|entry| with_comments_above(entry.doc, entry.above));
    Entry {
        above,
        doc: join(&hard_line(), iter::once(first).chain(rest).collect()),
    }
}

/// Render a flow mapping as `{ key: val, key2: val2 }` or `{key: val}` depending
/// on `bracket_spacing`. Uses `group()` so the printer keeps it on one line when
/// it fits within `print_width` and holds no comment, and breaks it across lines
/// when it does not.
pub(super) fn flow_mapping_to_doc(entries: &[(Node<Span>, Node<Span>)], print: Print<'_>) -> Doc {
    // The padding only exists on one line; a broken mapping has none, so no line
    // ends in a space and the closing brace sits at the entries' column.
    let pad = if print.options.bracket_spacing {
        " "
    } else {
        ""
    };

    let items = entries
        .iter()
        .map(|(key, value)| flow_entry_item(key, value, print))
        .collect();
    flow_collection_doc("{", "}", pad, items)
}

/// A single pair of a flow sequence that was written without braces
/// (`[a: b]`), printed so, as Prettier prints it (YAML 1.2.2 §7.4.2 allows
/// it).  `None` for a pair written in braces, and where the form without them
/// would not load to the same data or would move a comment: the pair keeps its
/// braces there.
///
/// Without braces the key is an implicit key of one line and at most 1024
/// characters, unless it starts with `?`: a scalar key that may print longer
/// keeps the braces, and a collection key gets `?` once it breaks, as in a
/// flow mapping.  A comment on the key or the value would sit between the
/// pair's parts, so such a pair keeps its braces too.
pub(super) fn pair_without_braces(item: &Node<Span>, print: Print<'_>) -> Option<Doc> {
    let Node::Mapping {
        entries,
        style: CollectionStyle::Flow,
        ..
    } = item
    else {
        return None;
    };
    let [(key, value)] = entries.as_slice() else {
        return None;
    };
    let has_comment = [key, value]
        .iter()
        .any(|node| !node.leading_comments().is_empty() || node.trailing_comment().is_some())
        || print.tree.comment_holders.hold(key);
    let key_fits_one_line = match key {
        Node::Scalar { .. } | Node::Alias { .. } => {
            !may_exceed_implicit_key_limit(key)
                || printed_length(&super::node_to_doc::flow_key_to_doc(key, print), print)
                    + usize::from(key_needs_space_before_colon(key, print))
                    <= IMPLICIT_KEY_LIMIT
        }
        Node::Mapping { .. } | Node::Sequence { .. } => true,
    };
    // After a quoted or collection key, a plain value that starts with `:`
    // does not load without braces (`["a": :b]`).  Whether the key prints
    // plain comes from the decision that prints it: a key written plain may
    // print quoted.
    let plain_key = super::node_to_doc::flow_key_prints_plain(key, print);
    let value_starts_with_colon =
        matches!(value, Node::Scalar { value, .. } if value.starts_with(':'));
    if collection_properties(item, print).is_some()
        || written_in_braces(item, key, print)
        || has_comment
        || !key_fits_one_line
        || (value_starts_with_colon && !plain_key)
    {
        return None;
    }
    if renders_empty(value, print) && !renders_empty(key, print) {
        // The key alone would be an item of its own (`[a]`); `?` keeps the
        // pair, and no `:` follows the key.
        return Some(concat(vec![
            text("? "),
            indent(super::node_to_doc::flow_item_to_doc(key, print)),
        ]));
    }
    Some(flow_entry_item(key, value, print).doc)
}

/// Whether the pair `item` of a flow sequence, whose key is `key`, was written
/// in braces: its text starts with `{` before its key does.  A span outside
/// the source counts as braces.
fn written_in_braces(item: &Node<Span>, key: &Node<Span>, print: Print<'_>) -> bool {
    let start = span_of(item).start;
    print
        .tree
        .source
        .get(start as usize..)
        .is_none_or(|text| text.starts_with('{') && start < start_with_properties(key))
}

/// One element of a flow collection with its comments: those on their own lines
/// above it, and the one at the end of its line.
pub(super) struct FlowItem<'a> {
    pub(super) above: &'a [String],
    pub(super) doc: Doc,
    pub(super) line_end: Option<&'a str>,
    /// Where the comma after the element goes when `line_end` is set.
    pub(super) comma: Comma,
}

/// Where the comma after an element of a flow collection is printed when the
/// element's line ends in a comment.
#[derive(Clone, Copy)]
pub(super) enum Comma {
    /// Before the comment, on the element's line.
    OnLine,
    /// On the next line.  After a mapping entry whose value prints nothing, a
    /// comment that follows the comma reads as a comment of the next entry.
    Below,
}

/// One entry of a flow mapping.  The comment on the key's line prints after the
/// `:`, and the value then starts on the next line, below the comments above it.
/// A function of its own, apart from `flow_mapping_to_doc`, so that its
/// temporaries are not in the frame of every level of nesting.
fn flow_entry_item<'a>(
    key: &'a Node<Span>,
    value: &'a Node<Span>,
    print: Print<'_>,
) -> FlowItem<'a> {
    if key_and_empty_value_have_line_comments(key, value) {
        return flow_explicit_entry(key, value, print);
    }
    // An empty value has no text of its own that its comment could follow:
    // the comment ends the `:` line, which reads back as the key's comment.
    // So it prints as the key's, the comma below it, and the next pass prints
    // the same.
    let (key_comment, value_comment) = match (line_end_comment(key), line_end_comment(value)) {
        (None, Some(comment)) if is_empty_plain_scalar(value) => (Some(comment), None),
        comments => comments,
    };
    let stands_alone =
        key_comment.is_none() && value_comment.is_none() && key_stands_alone(key, value, print);
    // A `:` follows the key unless it stands alone.
    let key_doc = if stands_alone {
        super::node_to_doc::flow_item_to_doc(key, print)
    } else {
        super::node_to_doc::flow_key_to_doc(key, print)
    };
    // An implicit key is one line of at most 1024 characters (YAML
    // 1.2.2 §7.4.2), and a collection key can be longer than that, or
    // break over lines, whose indentation counts; an explicit key has no
    // limit.  The group around the prefix breaks when the key's own group
    // does, since both hold the same text.
    let key_doc = if needs_explicit_key(key) {
        let prefix = if may_exceed_implicit_key_limit(key) {
            text("? ")
        } else {
            flat_alt(text(""), text("? "))
        };
        group(concat(vec![prefix, key_doc]))
    } else {
        key_doc
    };
    // Alias keys and tagged empty scalar keys require a space before `:`
    // to prevent ambiguous re-parsing:
    //   - `*a: v` → alias name `a:` (alias consumes the colon)
    //   - `!!str: v` → tag `tag:yaml.org,2002:str:` (`:` is a valid URI char)
    // Use ` : ` (with leading space) for both to produce `*a : v` / `!!str : v`.
    let bare_colon = if key_needs_space_before_colon(key, print) {
        " :"
    } else {
        ":"
    };
    let above = key.leading_comments();

    if stands_alone {
        return FlowItem {
            above,
            doc: key_doc,
            line_end: None,
            comma: Comma::OnLine,
        };
    }
    if key_comment.is_none() && value.leading_comments().is_empty() {
        let value_doc = super::node_to_doc::flow_item_to_doc(value, print);
        return FlowItem {
            above,
            doc: flow_entry_on_its_line(
                key_doc,
                bare_colon,
                value,
                value_doc,
                value_comment.is_some(),
                print,
            ),
            line_end: value_comment,
            comma: Comma::OnLine,
        };
    }
    // A value that prints nothing has no line of its own: the entry ends at
    // the `:`, and its one comment at the end of that line.
    if renders_empty(value, print) && value.leading_comments().is_empty() && value_comment.is_none()
    {
        return FlowItem {
            above,
            doc: concat(vec![key_doc, text(bare_colon)]),
            line_end: key_comment,
            comma: Comma::Below,
        };
    }
    let value_doc = super::node_to_doc::flow_item_to_doc(value, print);
    FlowItem {
        above,
        doc: concat(vec![
            key_doc,
            text(bare_colon),
            trailing_comment_doc(key_comment),
            indent(concat(vec![
                hard_line(),
                with_comments_above(
                    value_doc,
                    value.leading_comments().iter().map(String::as_str),
                ),
            ])),
        ]),
        line_end: value_comment,
        comma: Comma::OnLine,
    }
}

/// Whether `value` is a plain scalar without text: an empty value, with or
/// without an anchor or tag.
const fn is_empty_plain_scalar(value: &Node<Span>) -> bool {
    matches!(value, Node::Scalar { value, style: ScalarStyle::Plain, .. } if value.is_empty())
}

/// Whether the key and the value of a flow mapping entry each have a comment
/// at the end of their line and the value is empty, with or without an anchor
/// or tag (see `flow_explicit_entry`).  Kept out of `flow_entry_item`, which runs once per
/// level of nesting, so that its temporaries take no room in that function's
/// frame.
#[inline(never)]
fn key_and_empty_value_have_line_comments(key: &Node<Span>, value: &Node<Span>) -> bool {
    line_end_comment(key).is_some()
        && line_end_comment(value).is_some()
        && value.leading_comments().is_empty()
        && is_empty_plain_scalar(value)
}

/// An entry of a flow mapping whose key and empty value each have a comment at
/// the end of their line: `? key # c` above `: # d`, or `: !t # d` with the
/// value's anchor or tag, as written.  The `:` line of `key:` has room for one
/// comment, and the comma goes below the value's comment, which no text of the
/// value could hold.  Not inlined, for the reason
/// `key_and_empty_value_have_line_comments` gives.
#[inline(never)]
fn flow_explicit_entry<'a>(
    key: &'a Node<Span>,
    value: &'a Node<Span>,
    print: Print<'_>,
) -> FlowItem<'a> {
    FlowItem {
        above: key.leading_comments(),
        doc: concat(vec![
            text("? "),
            super::node_to_doc::flow_key_to_doc(key, print),
            trailing_comment_doc(line_end_comment(key)),
            hard_line(),
            text(":"),
            if renders_empty(value, print) {
                text("")
            } else {
                concat(vec![
                    text(" "),
                    super::node_to_doc::flow_item_to_doc(value, print),
                ])
            },
        ]),
        line_end: line_end_comment(value),
        comma: Comma::Below,
    }
}

/// An entry of a flow mapping whose value follows its `:`: `key: value`, or a
/// flow collection value placed as `placed_after_colon` places it.  Kept out of
/// `flow_entry_item`, which runs once per level of nesting, so that its
/// temporaries take no room in that function's frame.
fn flow_entry_on_its_line(
    key_doc: Doc,
    bare_colon: &'static str,
    value: &Node<Span>,
    value_doc: Doc,
    comment_after: bool,
    print: Print<'_>,
) -> Doc {
    let placed = match value {
        Node::Mapping { .. } | Node::Sequence { .. } => {
            placed_after_colon(value, value_doc, comment_after, print)
        }
        // A value that prints nothing would leave the space after the colon
        // before the closing brace or at the end of the line.
        Node::Scalar { .. } | Node::Alias { .. } if renders_empty(value, print) => value_doc,
        Node::Scalar { .. } | Node::Alias { .. } => concat(vec![text(" "), value_doc]),
    };
    concat(vec![key_doc, text(bare_colon), placed])
}

/// Whether an entry of a flow mapping prints as its key alone (`{ a, b }`): a
/// key without `:` and value means the same as one with an empty value (YAML
/// 1.2.2 §7.4.2).  The value prints nothing and has no comment above it, and
/// the key has text of its own: `{ : }` without its colon is the empty
/// mapping, and properties or an alias alone keep the colon that tells them
/// from a value.
fn key_stands_alone(key: &Node<Span>, value: &Node<Span>, print: Print<'_>) -> bool {
    renders_empty(value, print)
        && value.leading_comments().is_empty()
        && !prints_no_text(key, print)
        && !key_needs_space_before_colon(key, print)
}

/// A comment at the end of a line inside a flow collection, and the line break
/// that ends it.  The break is unconditional: whatever followed the comment on
/// its line would be part of it.
fn flow_line_end_comment(comment: &str) -> Doc {
    concat(vec![trailing_comment_doc(Some(comment)), hard_line()])
}

/// Put the items of a flow collection between its brackets: on one line, with
/// `pad` inside each bracket, when they fit within `print_width` and none has a
/// comment; otherwise one item per line, one level in, each followed by a
/// comma, the last one included, and the closing bracket on a line of its own,
/// as Prettier prints them.  A comment stays at its item: above it, or after
/// the comma at the end of its line.
///
/// The closing bracket stands at the indentation the caller gives the
/// collection, which must be deeper than the block node holding it: a line of
/// a flow collection at that node's column does not load.
pub(super) fn flow_collection_doc(
    open: &'static str,
    close: &'static str,
    pad: &'static str,
    items: Vec<FlowItem<'_>>,
) -> Doc {
    let mut inner = vec![flat_alt(text(pad), line())];
    let mut end = text("");
    let mut items = items.into_iter().peekable();
    while let Some(item) = items.next() {
        let last = items.peek().is_none();
        inner.push(with_comments_above(
            item.doc,
            item.above.iter().map(String::as_str),
        ));
        inner.push(match (item.line_end, last, item.comma) {
            (Some(comment), false, Comma::OnLine) => {
                concat(vec![text(","), flow_line_end_comment(comment)])
            }
            (Some(comment), false, Comma::Below) => {
                concat(vec![flow_line_end_comment(comment), text(","), line()])
            }
            (None, false, _) => concat(vec![text(","), line()]),
            (Some(comment), true, Comma::OnLine) => {
                end = hard_line();
                concat(vec![text(","), trailing_comment_doc(Some(comment))])
            }
            // A comma after the comment would stand alone on its line; the
            // last entry needs none.
            (Some(comment), true, Comma::Below) => {
                end = hard_line();
                trailing_comment_doc(Some(comment))
            }
            (None, true, _) => {
                end = flat_alt(text(pad), line());
                flat_alt(text(""), text(","))
            }
        });
    }

    group(concat(vec![
        text(open),
        indent(concat(inner)),
        end,
        text(close),
    ]))
}

/// The flow collection `value`, printed as `value_doc`, after the `:` of its
/// key, with `comment_after` telling whether a comment follows it on its last
/// line.  It stays on the key's line when it fits there, or when a comment
/// stands inside it or after it, which breaks it anyway; otherwise it moves to
/// the line below, one level in, as Prettier prints it.  Either way its lines
/// stand deeper than the key.
fn placed_after_colon(
    value: &Node<Span>,
    value_doc: Doc,
    comment_after: bool,
    print: Print<'_>,
) -> Doc {
    if comment_after || print.tree.comment_holders.hold(value) {
        concat(vec![text(" "), indent(value_doc)])
    } else {
        group(indent(concat(vec![line(), value_doc])))
    }
}

/// `node` as it prints after a `- ` or `: ` on the line of its indicator.  The
/// lines of a flow collection stand one level in, deeper than the indicator;
/// a block scalar keeps the indentation of its own lines.
pub(super) fn flow_lines_in(node: &Node<Span>, print: Print<'_>) -> Doc {
    let doc = super::node_to_doc::node_to_doc(node, print);
    match node {
        Node::Mapping { .. } | Node::Sequence { .. } => indent(doc),
        Node::Scalar { .. } | Node::Alias { .. } => doc,
    }
}

/// The collections of a tree that hold a comment below them, on a node at any
/// depth inside.  Such a flow collection breaks over lines anyway, so it stays
/// on the line of its key (`placed_after_colon`).  Found in one walk of the
/// tree, so that asking costs no walk of the collection at each level of a
/// nested flow structure.
#[derive(Debug)]
pub(super) struct CommentHolders(HashSet<*const Node<Span>>);

impl CommentHolders {
    /// The collections in `root` that hold a comment.  The walk keeps its own
    /// stack, so a deep tree costs no frames, and it marks each collection
    /// once: the marking of a comment's collections stops at the first that
    /// is marked already, since the ones above it are marked too.
    pub(super) fn of(root: &Node<Span>) -> Self {
        let mut holders = HashSet::new();
        // The collections from the root down to the node being visited, each
        // with whether it is marked.
        let mut path: Vec<(&Node<Span>, bool)> = Vec::new();
        let mut pending = vec![(root, 0_usize)];
        while let Some((node, depth)) = pending.pop() {
            path.truncate(depth);
            if !node.leading_comments().is_empty() || node.trailing_comment().is_some() {
                for (holder, marked) in path.iter_mut().rev() {
                    if *marked {
                        break;
                    }
                    *marked = true;
                    holders.insert(ptr::from_ref(*holder));
                }
            }
            match node {
                Node::Mapping { entries, .. } => {
                    path.push((node, false));
                    pending.extend(
                        entries
                            .iter()
                            .flat_map(|(key, value)| [key, value])
                            .map(|child| (child, depth + 1)),
                    );
                }
                Node::Sequence { items, .. } => {
                    path.push((node, false));
                    pending.extend(items.iter().map(|child| (child, depth + 1)));
                }
                Node::Scalar { .. } | Node::Alias { .. } => {}
            }
        }
        Self(holders)
    }

    /// Whether a node inside `collection` has a comment.
    pub(super) fn hold(&self, collection: &Node<Span>) -> bool {
        self.0.contains(&ptr::from_ref(collection))
    }
}

/// The number of characters an implicit key may have (YAML 1.2.2 §7.4.2,
/// §8.2.2); the parser rejects a longer one.
const IMPLICIT_KEY_LIMIT: usize = 1024;

/// The most characters one byte of a scalar prints as: a character without a
/// printable form comes out as an escape such as ` `.
const MAX_ESCAPED_WIDTH: usize = 6;

/// The characters a node prints besides its scalars' text and its properties:
/// brackets, separators, quotes, and the `&`, `!` and spaces of the properties.
const NODE_OVERHEAD: usize = 8;

/// The most characters a tag prints beyond its length: `!<` and `>`.
const TAG_DELIMITERS: usize = 4;

/// Whether the flow form of `node` may be longer than an implicit key may be.
/// An upper bound, so a key that fits is never taken for one that does not, and
/// the walk stops once the bound passes the limit, after
/// `IMPLICIT_KEY_LIMIT / NODE_OVERHEAD` nodes at most.
pub(super) fn may_exceed_implicit_key_limit(node: &Node<Span>) -> bool {
    fn spend(node: &Node<Span>, budget: &mut usize) -> bool {
        let content = match node {
            // A quoted scalar prints its written text, which escapes can
            // make longer than any form of its value (`\U00000041` for `A`),
            // or it prints from its value.
            Node::Scalar { value, loc, .. } => value
                .len()
                .saturating_mul(MAX_ESCAPED_WIDTH)
                .max((loc.end.saturating_sub(loc.start)) as usize),
            Node::Alias { name, .. } => name.len(),
            Node::Mapping { .. } | Node::Sequence { .. } => 0,
        };
        // A tag prints as written, which escapes can make longer than the
        // tag it resolves to (`%21` for `!`), or in its verbatim form.
        let written_tag = node
            .tag_loc()
            .map_or(0, |loc| loc.end.saturating_sub(loc.start));
        let tag = match node {
            Node::Scalar { tag, .. } | Node::Mapping { tag, .. } | Node::Sequence { tag, .. } => {
                tag.as_deref().map_or(0, |tag| tag.len() + TAG_DELIMITERS)
            }
            Node::Alias { .. } => 0,
        }
        .max(written_tag as usize);
        let anchor = node.anchor().map_or(0, str::len);
        let cost = content
            .saturating_add(tag)
            .saturating_add(anchor)
            .saturating_add(NODE_OVERHEAD);
        let Some(left) = budget.checked_sub(cost) else {
            return true;
        };
        *budget = left;
        match node {
            Node::Mapping { entries, .. } => entries
                .iter()
                .any(|(key, value)| spend(key, budget) || spend(value, budget)),
            Node::Sequence { items, .. } => items.iter().any(|item| spend(item, budget)),
            Node::Scalar { .. } | Node::Alias { .. } => false,
        }
    }
    let mut budget = IMPLICIT_KEY_LIMIT;
    spend(node, &mut budget)
}

/// A flow collection key as the head of its entry: with `? ` before it once it
/// breaks.
fn flow_key_head(key_doc: Doc) -> Doc {
    concat(vec![flat_alt(text(""), text("? ")), indent(key_doc)])
}

/// The Doc of `key` when it is a flow collection that may print as an implicit
/// key of a block mapping: not empty (an empty one prints as one anyway), with
/// no comment above its value, and a comment at the end of the key's line only
/// where the entry has a place for it on that line: before a block collection
/// value, which starts below the key, before a value that goes to the line
/// below (`key_comment_before_value_below_applies`), on the header line of a
/// block scalar value (`takes_the_header_line`), or after properties alone
/// written on the key's line (`properties_alone_on_the_key_line`).  Once
/// the key breaks, the comment follows its closing bracket.  The form with `?`
/// has a place for the other comments.  It is no longer than an implicit key
/// may be when printed on one line.  The length is measured on this Doc, the one the entry prints, so the
/// width of the line never decides it.  `None` for any other key.
fn implicit_flow_key(key: &Node<Span>, value: &Node<Span>, print: Print<'_>) -> Option<Doc> {
    let is_flow_collection = match key {
        Node::Mapping { entries, .. } => !entries.is_empty(),
        Node::Sequence { items, .. } => !items.is_empty(),
        Node::Scalar { .. } | Node::Alias { .. } => false,
    } && !is_block_collection(key, false);
    let comment_has_a_place = line_end_comment(key).is_none()
        || is_block_collection(value, print.options.format_enforce_block_style)
        || key_comment_before_value_below_applies(key, value, print)
        || takes_the_header_line(value)
        || properties_alone_on_the_key_line(key, value, print);
    if !is_flow_collection || !comment_has_a_place || !value.leading_comments().is_empty() {
        return None;
    }
    let key_doc = explicit_key_parts(key, print).doc;
    let too_long = may_exceed_implicit_key_limit(key)
        && printed_length(&key_doc, print) + usize::from(key_needs_space_before_colon(key, print))
            > IMPLICIT_KEY_LIMIT;
    (!too_long).then_some(key_doc)
}

/// Whether `value` prints only properties, written on the line of `key`: they
/// stay there, before the key's comment (`[a]: !t # c`), as Prettier prints
/// them and as after any other key.
fn properties_alone_on_the_key_line(
    key: &Node<Span>,
    value: &Node<Span>,
    print: Print<'_>,
) -> bool {
    prints_no_text(value, print)
        && !renders_empty(value, print)
        && properties_follow_on_the_line(key, value, print)
}

/// Whether the comment of a key travels to the header line of `value`, as
/// Prettier prints it (`[a]: | # c`): a block scalar whose header has no comment
/// of its own.  With one, the key keeps the comment on its own line.
fn takes_the_header_line(value: &Node<Span>) -> bool {
    prints_block_header(value) && value.trailing_comment().is_none()
}

/// The characters of `doc` printed on lines without a width limit.
fn printed_length(doc: &Doc, print: Print<'_>) -> usize {
    rlsp_fmt::format(
        doc,
        &rlsp_fmt::FormatOptions {
            print_width: usize::MAX,
            tab_width: print.options.indent_width(),
            use_tabs: false,
        },
    )
    .chars()
    .count()
}

/// Whether the printed form of `key`, with its properties and the space before
/// its colon, is longer than an implicit key may be.  Escaping makes a scalar
/// longer than its value (`\L` for each U+2028), so the value does not tell.
fn exceeds_implicit_key_limit(key: &Node<Span>, print: Print<'_>) -> bool {
    may_exceed_implicit_key_limit(key)
        && printed_length(&super::node_to_doc::block_key_to_doc(key, print), print)
            + usize::from(key_needs_space_before_colon(key, print))
            > IMPLICIT_KEY_LIMIT
}

/// Returns `true` when a mapping key requires the explicit `? key` form.
///
/// Explicit key syntax is required when the key cannot appear as a plain scalar
/// before `: ` — specifically when the key is:
/// - a non-empty collection (mapping or sequence) of any style
/// - a block scalar (literal `|` or folded `>`), whose multi-line representation
///   cannot fit before a `: ` on the same line
///
/// Empty flow collections (`[]`, `{}`) are the one exception: they always render
/// as single-character tokens and are safe as inline implicit keys.
///
/// Non-empty flow collections (`[a, b]`, `{k: v}`) require explicit key form even
/// though they are single-line, because using them as implicit keys in a block
/// mapping can cause re-parsing ambiguity (the YAML parser may confuse them with
/// sequence or mapping indicators in the surrounding context).
///
/// An empty scalar key is handled separately (emitted as `: value` with no `?`).
const fn needs_explicit_key(key: &Node<Span>) -> bool {
    match key {
        // Empty flow collections are safe as inline implicit keys.
        Node::Mapping { entries, .. } if entries.is_empty() => false,
        Node::Sequence { items, .. } if items.is_empty() => false,
        // Plain/quoted scalars and aliases are safe as inline implicit keys.
        Node::Scalar {
            style: ScalarStyle::Plain | ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted,
            ..
        }
        | Node::Alias { .. } => false,
        // Non-empty collections and block scalars require explicit key form.
        Node::Mapping { .. }
        | Node::Sequence { .. }
        | Node::Scalar {
            style: ScalarStyle::Literal(_) | ScalarStyle::Folded(_),
            ..
        } => true,
    }
}

/// Returns `true` when a mapping key is an effectively-untagged empty plain
/// scalar without an anchor (the implicit empty key `:`).
///
/// A quoted empty scalar (`""`) is a string, not the empty key, and an anchor is
/// part of the key: both are printed.
///
/// An empty scalar with a **resolver-injected** core schema tag (`tag_loc: None`)
/// is treated as an empty key because the tag will not be emitted — resolvers inject
/// these automatically and the formatter suppresses them to maintain idempotency.
///
/// An empty scalar with a **user-authored** explicit tag (`tag_loc: Some(_)`) is
/// **not** an empty key — the tag carries semantic meaning and must be emitted, so it
/// routes through the normal key path.
pub(super) fn is_empty_key(key: &Node<Span>, print: Print<'_>) -> bool {
    match key {
        Node::Scalar {
            value,
            style: ScalarStyle::Plain,
            ..
        } if value.is_empty() && key.anchor().is_none() && !empty_scalar_prints_tag(key, print) => {
            true
        }
        Node::Scalar { .. } | Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
            false
        }
    }
}

/// Returns `true` when a mapping key requires a space before the `:` separator.
///
/// Two key forms need ` : ` rather than `: `:
///
/// 1. **Tagged empty scalar** (`!!null`, `!mytag`, etc.) where the tag will actually
///    be emitted — the rendered key ends with a tag; `:` is a valid URI character,
///    so `!!null:` would be parsed as tag `tag:yaml.org,2002:null:` rather than key
///    `!!null` + separator.  Resolver-injected core tags are suppressed (not emitted),
///    so they do not need the extra space.
///
/// 2. **Alias** (`*name`) — `*name:` is parsed as alias name `name:`, breaking
///    idempotency. A space before `:` keeps the alias name and separator distinct.
///
/// 3. **Anchored empty plain scalar** (`&a`) — `&a:` is parsed as the anchor name
///    `a:`.
pub(super) fn key_needs_space_before_colon(key: &Node<Span>, print: Print<'_>) -> bool {
    match key {
        Node::Scalar {
            value,
            style: ScalarStyle::Plain,
            ..
        } if value.is_empty() && key.anchor().is_some() => true,
        // Only a tag that is printed needs the space.
        Node::Scalar { value, .. } if value.is_empty() => empty_scalar_prints_tag(key, print),
        Node::Alias { .. } => true,
        Node::Scalar { .. } | Node::Mapping { .. } | Node::Sequence { .. } => false,
    }
}

/// Render a mapping entry that uses explicit key form: `? key\n: value`, or
/// the `? key` line alone when `form` is `KeyForm::KeyAlone`.
///
/// This form is required when the key is a block scalar, block sequence, or
/// block mapping — types that cannot appear inline before `: `.  The comment on
/// the key's line goes after the key, the comment on the value's line after the
/// value: each line has its own slot.
///
/// The comments above the key's first entry, when the key is a block collection,
/// are returned with the entry's Doc to print above the `?`.
fn explicit_key_to_doc<'a>(
    key: &'a Node<Span>,
    value: &Node<Span>,
    print: Print<'_>,
    form: KeyForm,
) -> Entry<'a> {
    let Entry {
        mut above,
        doc: key_doc,
    } = explicit_key_parts(key, print);
    // A value with an anchor or a tag prints it after the `:`.
    let value_is_empty = renders_empty(value, print);

    // `? key_doc` — the key part.
    // For block scalars/collections as keys, the key_doc spans multiple lines.
    // We render `?` + space + key indented by 2 spaces.
    // A key that prints nothing leaves the space after the `?` at the end of
    // the line, so it is left out.
    let question = if renders_empty(key, print) {
        text("?")
    } else if is_block_collection(key, false) {
        // The first entry shares the line with the `?`; the entries after it
        // continue in its column.
        concat(vec![
            text(print.options.compact_marker('?')),
            indent(key_doc),
        ])
    } else if prints_block_header(key) {
        // The lines of a block scalar are indented in its own Doc.
        concat(vec![text("? "), key_doc])
    } else {
        concat(vec![text("? "), indent(key_doc)])
    };
    // A comment on the line of a `?` that has no key text reads back as a comment
    // above the key, so it is printed there.
    let question_comment = if prints_no_text(key, print) {
        above.extend(line_end_comment(key));
        None
    } else {
        line_end_comment(key)
    };
    let question_line = with_line_end_comment(question, question_comment);
    if form == KeyForm::KeyAlone {
        return Entry {
            above,
            doc: question_line,
        };
    }

    Entry {
        above,
        doc: concat(vec![
            question_line,
            hard_line(),
            explicit_value_line(value, value_is_empty, print),
        ]),
    }
}

/// The `: value` line of an explicit key entry.  A function of its own, apart
/// from `explicit_key_to_doc`: that function recurses into the key before it
/// builds this line, and a debug build keeps the temporaries of this line in the
/// frame of every level of nesting in a key.
fn explicit_value_line(value: &Node<Span>, value_is_empty: bool, print: Print<'_>) -> Doc {
    // `: value_doc` — the value part.
    let value_comment = line_end_comment(value);
    if value_is_empty {
        // Set-like entry or empty value: emit bare `:` with no trailing space.
        concat(vec![text(":"), trailing_comment_doc(value_comment)])
    } else {
        match value {
            // Block mapping value: `: \n  child: val` — indent the mapping.
            Node::Mapping { entries, style, .. }
                if is_block_collection(value, print.options.format_enforce_block_style) =>
            {
                let lead = Lead::of(value, print);
                let below = BuiltBelow::mapping(entries, *style, lead, print);
                explicit_block_value(value, value_comment, below, print)
            }
            // Block sequence value: `:\n  - item` (or `:\n- item` when indentless).
            Node::Sequence { items, style, .. }
                if is_block_collection(value, print.options.format_enforce_block_style) =>
            {
                let below = BuiltBelow::sequence(items, *style, print);
                explicit_block_value(value, value_comment, below, print)
            }
            // Inline value (scalar, flow collection, empty collection, alias).
            Node::Scalar { .. }
            | Node::Mapping { .. }
            | Node::Sequence { .. }
            | Node::Alias { .. } => {
                let value_doc = flow_lines_in(value, print);
                concat(vec![
                    text(": "),
                    value_doc,
                    trailing_comment_doc(value_comment),
                ])
            }
        }
    }
}

/// The `: value` line of an explicit entry whose value is a block collection,
/// built (see `BuiltBelow`), and the lines below it.  A function of its own,
/// apart from `explicit_value_line`, which recurses into the value: a debug
/// build keeps the temporaries of this function in the frame of every level of
/// nesting otherwise.
fn explicit_block_value(
    value: &Node<Span>,
    comment: Option<&str>,
    below: BuiltBelow<'_>,
    print: Print<'_>,
) -> Doc {
    if starts_on_the_colon_line(value, comment, &below.above, print) {
        return compact_value(below.doc, print);
    }
    // A comment after the colon and a comment above the first entry both read
    // back as comments of the first entry.  The first of them prints on the
    // `:` line, as Prettier prints it, and the others above the first entry.
    let indented = below.indented;
    let mut comments = comment.into_iter().chain(below.above);
    let on_colon_line = comments.next();
    let lines = concat(vec![hard_line(), with_comments_above(below.doc, comments)]);
    concat(vec![
        collection_colon(":", value, print),
        trailing_comment_doc(on_colon_line),
        if indented { indent(lines) } else { lines },
    ])
}

/// Whether the block collection `value` of an explicit entry starts on the
/// `:` line (`: - b`, `: b: 1`), as Prettier prints it and as the key starts
/// on the `?` line: where no properties of the value and no comment, after the
/// `:` (`comment`) or above the first entry (`above`), need that line or the
/// lines below it.
fn starts_on_the_colon_line(
    value: &Node<Span>,
    comment: Option<&str>,
    above: &[&str],
    print: Print<'_>,
) -> bool {
    comment.is_none() && above.is_empty() && collection_properties(value, print).is_none()
}

/// `: ` and the block collection `doc` after it, its lines after the first in
/// the column of its first: the width of the marker is the width of the
/// indentation, which a block scalar's indentation indicator counts from.
fn compact_value(doc: Doc, print: Print<'_>) -> Doc {
    concat(vec![text(print.options.compact_marker(':')), indent(doc)])
}

/// Render the key of an explicit key entry.  A block collection key starts on
/// the `? ` line, so the comments above its first entry come back apart from the
/// Doc.
fn explicit_key_parts<'a>(key: &'a Node<Span>, print: Print<'_>) -> Entry<'a> {
    // A flow collection key stays flow, whatever the option says about the
    // other collections.
    let flow_key_options = YamlFormatOptions {
        format_enforce_block_style: false,
        ..print.options.clone()
    };
    match key {
        Node::Mapping {
            entries,
            style,
            tag,
            ..
        } if is_block_collection(key, false) => {
            let lead = Lead::of(key, print);
            let Entry { above, doc } = block_mapping_parts(entries, print, lead);
            Entry {
                above,
                doc: prepend_collection_properties(doc, key, print, CollectionStyle::Block),
            }
        }
        Node::Sequence {
            items, style, tag, ..
        } if is_block_collection(key, false) => {
            let Entry { above, doc } = super::sequence_render::block_sequence_parts(items, print);
            Entry {
                above,
                doc: prepend_collection_properties(doc, key, print, CollectionStyle::Block),
            }
        }
        Node::Scalar { .. } | Node::Alias { .. } => Entry {
            above: Vec::new(),
            doc: super::node_to_doc::node_to_doc(key, print),
        },
        Node::Mapping { .. } | Node::Sequence { .. } => Entry {
            above: Vec::new(),
            doc: super::node_to_doc::node_to_doc(
                key,
                Print {
                    options: &flow_key_options,
                    ..print
                },
            ),
        },
    }
}

/// What follows the key of a block mapping entry whose key has a comment on
/// its line and whose value stands on the line below it: a comment ends its
/// line, so the value was written there.  The comment stays on the key's line
/// and the value on the next, as Prettier prints them; on the value's line the
/// comment would read as the value's.  `None` for any other entry: a value that
/// prints nothing, or only properties written on the key's line, stays on the
/// key's line, a block
/// scalar keeps its header there, with the comment, and a block collection
/// starts below the key anyway.
fn key_comment_before_value_below(
    key: &Node<Span>,
    value: &Node<Span>,
    print: Print<'_>,
) -> Option<Doc> {
    let key_comment = key.trailing_comment()?;
    if !key_comment_before_value_below_applies(key, value, print) {
        return None;
    }
    let bare_colon = if key_needs_space_before_colon(key, print) {
        " :"
    } else {
        ":"
    };
    // The value's anchor and tag stay on the line they were written on, the
    // key's or the value's, as Prettier prints them.
    let (key_line_properties, value_doc) = if properties_follow_on_the_line(key, value, print) {
        super::node_to_doc::value_to_parts(value, print)
    } else {
        (None, value_to_doc(value, print, None))
    };
    Some(concat(vec![
        text(bare_colon),
        key_line_properties.map_or_else(
            || text(""),
            |properties| text(format!(" {}", properties.trim_end())),
        ),
        trailing_comment_doc(Some(key_comment)),
        indent(concat(vec![
            hard_line(),
            value_doc,
            trailing_comment_doc(line_end_comment(value)),
        ])),
    ]))
}

/// Whether `key_comment_before_value_below` prints the entry of `key` and
/// `value`: the key has a comment on its line and prints text, and the value
/// is neither a block scalar nor a block collection and prints text, or prints
/// only properties that were written below the comment (`k: # c` above
/// `  !t`), as Prettier keeps them.
fn key_comment_before_value_below_applies(
    key: &Node<Span>,
    value: &Node<Span>,
    print: Print<'_>,
) -> bool {
    key.trailing_comment().is_some()
        && !is_empty_key(key, print)
        && (!prints_no_text(value, print)
            || (!renders_empty(value, print) && !properties_follow_on_the_line(key, value, print)))
        && !prints_block_header(value)
        && !is_block_collection(value, print.options.format_enforce_block_style)
}

/// Whether the first of `value`'s properties, its anchor or its tag, is written
/// on the line `key` ends on.  `false` without a property that has a place in
/// the source.
fn properties_follow_on_the_line(key: &Node<Span>, value: &Node<Span>, print: Print<'_>) -> bool {
    let key_end = span_of(key).end;
    value
        .anchor_loc()
        .into_iter()
        .chain(value.tag_loc())
        .map(|property| property.start)
        .min()
        .and_then(|start| print.tree.source.get(key_end as usize..start as usize))
        .is_some_and(|between| !between.contains(['\n', '\r']))
}

/// A mapping entry's Doc and the comments that print on their own lines above it.
pub(super) struct Entry<'a> {
    pub(super) above: Vec<&'a str>,
    pub(super) doc: Doc,
}

/// Convert a single key-value pair to its Doc and the comments above it: the
/// key's leading comments, then a comment `place_entry_comments` moves above
/// the entry.  A caller that puts
/// text before the entry (the `- ` of a sequence item) prints these above that
/// text.
///
/// `form` says how the entry prints.  `KeyForm::Explicit` forces `? key` where
/// `forced_explicit_key` says so: a collection key below the properties of its
/// mapping (`[]: v` is taken for the key's properties), and a collection key
/// with properties after a value with no text.  `KeyForm::KeyAlone` prints
/// `? key` with no `:` line (see `prints_key_alone`).
fn entry_to_parts<'a>(
    key: &'a Node<Span>,
    value: &'a Node<Span>,
    print: Print<'_>,
    form: KeyForm,
) -> Entry<'a> {
    let mut above: Vec<&str> = key.leading_comments().iter().map(String::as_str).collect();

    // A flow collection key prints as an implicit key while it fits on the
    // line, as Prettier prints it, and with `?` once it breaks.
    let flow_key = (form == KeyForm::AsNeeded)
        .then(|| implicit_flow_key(key, value, print))
        .flatten();

    // Dispatch to explicit key form when the key type requires it.
    if flow_key.is_none()
        && (needs_explicit_key(key)
            || form != KeyForm::AsNeeded
            || exceeds_implicit_key_limit(key, print))
    {
        let explicit = explicit_key_to_doc(key, value, print, form);
        above.extend(explicit.above);
        return Entry {
            above,
            doc: explicit.doc,
        };
    }

    if let Some(rest) = key_comment_before_value_below(key, value, print) {
        let doc = match flow_key {
            // A key that breaks keeps its comment after its closing bracket.
            Some(key_doc) => head_then(
                flow_key_head(key_doc),
                rest,
                concat(vec![
                    trailing_comment_doc(key.trailing_comment()),
                    hard_line(),
                    explicit_value_line(value, false, print),
                ]),
            ),
            None => concat(vec![super::node_to_doc::block_key_to_doc(key, print), rest]),
        };
        return Entry { above, doc };
    }

    let comments = place_entry_comments(key.trailing_comment(), value.trailing_comment());
    above.extend(comments.above);
    // A block scalar value carries the slot's comment on its header line, any
    // other value after the line the entry ends on.
    let (header_comment, line_end) = if prints_block_header(value) {
        (comments.slot, None)
    } else {
        (None, comments.slot)
    };

    // An empty key (`: value`) has no `?` prefix and no key text; the rest of the
    // entry is the same as with any other key.
    let tail = implicit_entry_tail(
        key,
        value,
        header_comment,
        line_end,
        flow_key.is_some(),
        print,
    );
    let Tail {
        on_the_key_line,
        below,
    } = tail;
    let below = below.build(print);
    // A flow-collection key that breaks prints its comment after its closing
    // bracket, also the one that the header line of a block scalar value takes
    // in the form without `?`.
    let after_the_key = if takes_the_header_line(value) {
        header_comment
    } else {
        line_end
    };
    let doc = implicit_entry_doc(
        key,
        value,
        flow_key,
        on_the_key_line,
        after_the_key,
        below,
        print,
    );
    Entry { above, doc }
}

/// The Doc of an implicit entry from its parts: the key, the text on the key's
/// line, the comment at its end, and the block collection value below it,
/// built (see `Below`).  A function of its own, apart from `entry_to_parts`,
/// which recurses into the value: a debug build keeps the temporaries of this
/// function in the frame of every level of nesting otherwise.
fn implicit_entry_doc(
    key: &Node<Span>,
    value: &Node<Span>,
    flow_key: Option<Doc>,
    on_the_key_line: Doc,
    line_end: Option<&str>,
    below: Option<BuiltBelow<'_>>,
    print: Print<'_>,
) -> Doc {
    match flow_key {
        // The key and what follows it on its line print when they fit on the
        // line; a key that breaks gets the `?` before it and its value on a `:`
        // line below it.  A comment of the key that is not above the entry
        // stays on the line the key ends on, as in the form with `?`.  The
        // lines of a block collection value follow either form: the value
        // is built once, which keeps nested keys from building their values
        // twice at every level.
        Some(key_doc) => {
            let head = flow_key_head(key_doc);
            let Some(below) = below else {
                let broken = concat(vec![
                    trailing_comment_doc(line_end_comment(value).map_or(line_end, |_| None)),
                    hard_line(),
                    explicit_value_line(value, renders_empty(value, print), print),
                ]);
                return head_then(head, on_the_key_line, broken);
            };
            // Once the key breaks, the value starts on the `:` line where
            // nothing needs that line, as after any explicit key: the comment
            // at the end of the key's line prints after `]`.  An indentless
            // sequence keeps its `:` line: its items stand in the key's column
            // after the form without `?`, and in the column of the first after
            // `: `.
            let compact =
                below.indented && starts_on_the_colon_line(value, None, &below.above, print);
            let line_break = below.line_break();
            let broken = if compact {
                concat(vec![
                    trailing_comment_doc(line_end),
                    hard_line(),
                    text(print.options.compact_marker(':')),
                ])
            } else {
                concat(vec![
                    trailing_comment_doc(line_end),
                    hard_line(),
                    collection_colon(":", value, print),
                    line_break.clone(),
                ])
            };
            let flat = concat(vec![on_the_key_line, line_break]);
            concat(vec![head_then(head, flat, broken), below.lines()])
        }
        None if is_empty_key(key, print) => concat(vec![on_the_key_line, below_doc(below)]),
        None => concat(vec![
            super::node_to_doc::block_key_to_doc(key, print),
            on_the_key_line,
            below_doc(below),
        ]),
    }
}

/// The block collection value below the key's line, built: its Doc, the
/// comments above its first entry, and whether its lines are indented below
/// the key (all but an indentless sequence).
struct BuiltBelow<'a> {
    doc: Doc,
    above: Vec<&'a str>,
    indented: bool,
}

/// The lines of a block collection value below the key's line, line break
/// first; nothing for a value on the key's line.
fn below_doc(below: Option<BuiltBelow<'_>>) -> Doc {
    below.map_or_else(
        || concat(Vec::new()),
        |below| concat(vec![below.line_break(), below.lines()]),
    )
}

impl<'a> BuiltBelow<'a> {
    /// The line break between the key's line and the value's first line.
    fn line_break(&self) -> Doc {
        if self.indented {
            indent(hard_line())
        } else {
            hard_line()
        }
    }

    /// The value's lines, the comments above its first entry first.
    fn lines(self) -> Doc {
        let doc = with_comments_above(self.doc, self.above);
        if self.indented { indent(doc) } else { doc }
    }
    /// A block mapping value.
    fn mapping(
        entries: &'a [(Node<Span>, Node<Span>)],
        style: CollectionStyle,
        lead: Lead,
        print: Print<'_>,
    ) -> Self {
        let Entry { above, doc } = mapping_to_parts(entries, style, print, lead);
        Self {
            doc,
            above,
            indented: true,
        }
    }

    /// A block sequence value, indented unless sequences print indentless.
    fn sequence(items: &'a [Node<Span>], style: CollectionStyle, print: Print<'_>) -> Self {
        let Entry { above, doc } = super::sequence_render::sequence_to_parts(
            items,
            style,
            super::sequence_render::Pairs::InBraces,
            print,
        );
        Self {
            doc,
            above,
            indented: print.options.format_indent_sequences,
        }
    }
}

impl<'a> Below<'a> {
    /// Build the value in the caller's frame (see `Below`).
    fn build(self, print: Print<'_>) -> Option<BuiltBelow<'a>> {
        match self {
            Below::Nothing => None,
            Below::Mapping(entries, style, lead) => {
                Some(BuiltBelow::mapping(entries, style, lead, print))
            }
            Below::Sequence(items, style) => Some(BuiltBelow::sequence(items, style, print)),
        }
    }
}

/// What follows the key of an implicit entry, in two parts: the text on the
/// key's line, and the block collection value below it.  The part below
/// follows both forms of a flow collection key (see `entry_to_parts`), so the
/// value is built once.
struct Tail<'a> {
    on_the_key_line: Doc,
    below: Below<'a>,
}

impl Tail<'_> {
    const fn on_the_key_line(doc: Doc) -> Self {
        Self {
            on_the_key_line: doc,
            below: Below::Nothing,
        }
    }
}

/// The block collection value below the key's line, not yet built:
/// `entry_to_parts` builds it in its own frame, so that a level of nesting
/// costs the stack of one frame and not two.
enum Below<'a> {
    Nothing,
    Mapping(&'a [(Node<Span>, Node<Span>)], CollectionStyle, Lead),
    Sequence(&'a [Node<Span>], CollectionStyle),
}

/// The `:` after a key whose value is a block collection, and the value's
/// properties after it, on the key's line where they fit and on the line
/// below, one level in, where they do not, as Prettier prints them.  The
/// comment at the end of the entry's line (`comment`) stays on the key's line
/// in both forms: below the properties this parser reads it as a comment of
/// the first entry of the value.
fn properties_after_colon(
    bare_colon: &str,
    value: &Node<Span>,
    comment: Option<&str>,
    print: Print<'_>,
) -> Doc {
    let Some(properties) = collection_properties(value, print) else {
        return concat(vec![text(bare_colon), trailing_comment_doc(comment)]);
    };
    concat(vec![
        text(bare_colon),
        group(concat(vec![
            trailing_comment_doc(comment),
            indent(concat(vec![line(), text(properties)])),
        ])),
    ])
}

/// What follows the key of an implicit entry: the `:`, the value and the
/// comment at the end of the entry's line.  After a flow collection key a
/// scalar value moves to the line below the key when it does not fit behind
/// it, as Prettier prints it.  The properties of a block collection value and
/// the header line of a block scalar move below the key, one level in, when
/// they do not fit behind it, as Prettier prints them (see
/// `properties_after_colon`).
fn implicit_entry_tail<'a>(
    key: &Node<Span>,
    value: &'a Node<Span>,
    header_comment: Option<&str>,
    line_end: Option<&str>,
    after_flow_key: bool,
    print: Print<'_>,
) -> Tail<'a> {
    let bare_colon = if key_needs_space_before_colon(key, print) {
        " :"
    } else {
        ":"
    };
    match value {
        // Block mappings: `key:\n  child: val` — hard_line inside indent.
        // With anchor: `key: &anchor\n  child: val`.
        // With tag: `key: !tag\n  child: val` (anchor before tag per formatter convention).
        Node::Mapping {
            entries,
            style,
            tag,
            ..
        } if is_block_collection(value, print.options.format_enforce_block_style) => Tail {
            on_the_key_line: properties_after_colon(bare_colon, value, line_end, print),
            below: Below::Mapping(entries, *style, Lead::of(value, print)),
        },
        // Block sequences: block items under key, indented or indentless.
        // With anchor: `key: &anchor\n  - item` (or `key: &anchor\n- item`).
        // With tag: `key: !tag\n  - item` (anchor before tag per formatter convention).
        Node::Sequence {
            items, style, tag, ..
        } if is_block_collection(value, print.options.format_enforce_block_style) => Tail {
            on_the_key_line: properties_after_colon(bare_colon, value, line_end, print),
            below: Below::Sequence(items, *style),
        },
        Node::Mapping { .. } | Node::Sequence { .. } => {
            let value_doc = value_to_doc(value, print, header_comment);
            Tail::on_the_key_line(concat(vec![
                text(bare_colon),
                placed_after_colon(value, value_doc, line_end.is_some(), print),
                trailing_comment_doc(line_end),
            ]))
        }
        // After a flow collection key, a value with text moves below the key
        // when it does not fit behind it.
        Node::Scalar { .. } | Node::Alias { .. }
            if after_flow_key && !renders_empty(value, print) && !prints_block_header(value) =>
        {
            let value_doc = value_to_doc(value, print, header_comment);
            Tail::on_the_key_line(concat(vec![
                text(bare_colon),
                group(indent(concat(vec![line(), value_doc]))),
                trailing_comment_doc(line_end),
            ]))
        }
        // Scalars and aliases stay on the key's line.
        Node::Scalar { .. } | Node::Alias { .. } => {
            // A block scalar's header line follows the `:`, or the line below
            // it where it does not fit; its content lines stay where they are.
            if let Some((header_line, body)) = block_scalar_parts(value, print, header_comment) {
                return Tail::on_the_key_line(concat(vec![
                    text(bare_colon),
                    group(indent(concat(vec![line(), header_line]))),
                    body,
                    trailing_comment_doc(line_end),
                ]));
            }
            let value_doc = value_to_doc(value, print, header_comment);
            // When the key's rendered form ends with a tag, a space before `:` is
            // required to prevent the colon from being parsed as part of the tag URI.
            // A value that prints nothing would leave the separator's space at
            // the end of the line, so it is left out.
            let sep = match (
                key_needs_space_before_colon(key, print),
                renders_empty(value, print),
            ) {
                (true, true) => text(" :"),
                (true, false) => text(" : "),
                (false, true) => text(":"),
                (false, false) => text(": "),
            };
            Tail::on_the_key_line(concat(vec![sep, value_doc, trailing_comment_doc(line_end)]))
        }
    }
}
