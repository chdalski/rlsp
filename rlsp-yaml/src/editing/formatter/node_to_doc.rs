// SPDX-License-Identifier: MIT

use rlsp_fmt::{Doc, concat, text};
use rlsp_yaml_parser::CollectionStyle;
use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{ResolvedTag, ScalarStyle, Span};

use crate::server::YamlVersion;

use super::blank_lines::span_of;
use super::mapping_render::{self, Entry, Lead, with_comments_above};
use super::options::Print;
use super::properties::{collection_properties, empty_scalar_prints_tag, properties};
use super::scalar_render::{
    BlockScalar, FlowScalar, ScalarText, block_scalar, looks_like_number, plain_core_tag,
    repr_block_to_doc, scalar_text, yaml_1_1_reads_as_another_type,
};
use super::sequence_render;

/// Convert a `Node<Span>` to a `Doc` IR node.
///
/// A block scalar prints its own trailing comment on its header line.
pub(super) fn node_to_doc(node: &Node<Span>, print: Print<'_>) -> Doc {
    render_node(node, print, Context::Block, node.trailing_comment())
}

/// Convert the key of a block mapping entry that a `:` follows directly on
/// its line to a `Doc`.  A plain key that ends in `:` stays plain there
/// (`version:: 2`); everywhere else it prints quoted.
pub(super) fn block_key_to_doc(key: &Node<Span>, print: Print<'_>) -> Doc {
    render_node(key, print, Context::BlockKey, key.trailing_comment())
}

/// Convert the key of a flow mapping entry, or of a single pair in a flow
/// sequence, that a `:` follows directly to a `Doc` (see `block_key_to_doc`).
pub(super) fn flow_key_to_doc(key: &Node<Span>, print: Print<'_>) -> Doc {
    render_node(key, print, Context::FlowKey, None)
}

/// Whether `key`, a key of a flow collection that a `:` follows directly,
/// prints as a plain scalar or an alias, by the same decision that prints it.
/// A collection or a block scalar is no plain key; its `Doc` is not built.
pub(super) fn flow_key_prints_plain(key: &Node<Span>, print: Print<'_>) -> bool {
    match key {
        Node::Alias { .. } => true,
        Node::Scalar {
            value,
            style:
                style @ (ScalarStyle::Plain | ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted),
            ..
        } => flow_scalar_text(key, value, *style, print, Context::FlowKey).plain,
        Node::Scalar { .. } | Node::Mapping { .. } | Node::Sequence { .. } => false,
    }
}

/// Convert a mapping value to a `Doc`.  A block scalar value prints
/// `header_comment` on its header line, which is the slot the entry chose for
/// its comment (see `mapping_render::place_entry_comments`).
pub(super) fn value_to_doc(
    node: &Node<Span>,
    print: Print<'_>,
    header_comment: Option<&str>,
) -> Doc {
    render_node(node, print, Context::Block, header_comment)
}

/// The properties of a mapping value as they print, and the value without
/// them, for an entry that prints the two on different lines.  The value is no
/// block collection and prints text besides its properties.
pub(super) fn value_to_parts(node: &Node<Span>, print: Print<'_>) -> (Option<String>, Doc) {
    match node {
        Node::Scalar { value, style, .. } => {
            let site = Site {
                context: Context::Block,
                header_comment: None,
            };
            let (properties, doc) = scalar_to_parts(node, value, *style, print, site);
            (Some(properties).filter(|p| !p.is_empty()), doc)
        }
        Node::Mapping { entries, style, .. } => {
            let lead = Lead::of(node, print);
            let Entry { above, doc } =
                mapping_render::mapping_to_parts(entries, *style, print, lead);
            (
                collection_properties(node, print),
                with_comments_above(doc, above),
            )
        }
        Node::Sequence { items, style, .. } => {
            let Entry { above, doc } = sequence_render::sequence_to_parts(
                items,
                *style,
                sequence_render::Pairs::of(node, print),
                print,
            );
            (
                collection_properties(node, print),
                with_comments_above(doc, above),
            )
        }
        Node::Alias { .. } => (None, value_to_doc(node, print, None)),
    }
}

/// Whether the formatter prints `node` as a block scalar, so that its header
/// line is a slot for a comment.
pub(super) const fn prints_block_header(node: &Node<Span>) -> bool {
    matches!(
        node,
        Node::Scalar {
            style: ScalarStyle::Literal(_) | ScalarStyle::Folded(_),
            ..
        }
    )
}

/// The block scalar `node` in two parts: the line of its properties and its
/// header, with `header_comment` at its end, and its content lines below it
/// (see `BlockScalar`).  `None` for any other node.
pub(super) fn block_scalar_parts(
    node: &Node<Span>,
    print: Print<'_>,
    header_comment: Option<&str>,
) -> Option<(Doc, Doc)> {
    let Node::Scalar {
        value,
        style: style @ (ScalarStyle::Literal(_) | ScalarStyle::Folded(_)),
        ..
    } = node
    else {
        return None;
    };
    let BlockScalar { header, body } =
        block_scalar(value, *style, print.options.indent_width(), header_comment);
    // A block scalar reads back as a string, as in `scalar_to_parts`.
    let header_line = match properties(node, print, || ResolvedTag::Str.as_str()) {
        Some(properties) => concat(vec![text(format!("{properties} ")), header]),
        None => header,
    };
    Some((header_line, body))
}

/// Whether the formatter prints nothing for `node` itself: an empty plain scalar
/// with no anchor and no tag that is printed.  A comment may still follow it.
pub(super) fn renders_empty(node: &Node<Span>, print: Print<'_>) -> bool {
    let Node::Scalar {
        value,
        style: ScalarStyle::Plain,
        ..
    } = node
    else {
        return false;
    };
    value.is_empty() && !empty_scalar_prints_tag(node, print) && node.anchor().is_none()
}

/// The style `node`, a collection, prints in: a collection without entries
/// prints as `{}` or `[]`.
const fn printed_style(node: &Node<Span>, print: Print<'_>) -> CollectionStyle {
    if mapping_render::is_block_collection(node, print.options.format_enforce_block_style) {
        CollectionStyle::Block
    } else {
        CollectionStyle::Flow
    }
}

/// Whether the formatter prints no text for a scalar apart from its properties:
/// an empty plain scalar, or an empty scalar of any style whose tag is printed
/// in its place.  An anchor or tag may still be printed.
pub(super) fn prints_no_text(node: &Node<Span>, print: Print<'_>) -> bool {
    let Node::Scalar { value, style, .. } = node else {
        return false;
    };
    value.is_empty()
        && (matches!(style, ScalarStyle::Plain) || empty_scalar_prints_tag(node, print))
}

/// Where a node is printed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    /// Outside a flow collection.
    Block,
    /// In a flow collection: a key, or the value of a flow mapping.
    Flow,
    /// An item of a flow sequence.
    FlowSeqItem,
    /// The key of a block mapping entry that a `:` follows directly.
    BlockKey,
    /// The key of a flow mapping entry that a `:` follows directly.
    FlowKey,
}

/// A printed scalar and how it reads back: a plain scalar takes its tag from
/// the Core schema, any quoted or block scalar is a string.
enum Printed {
    Plain(Doc),
    Quoted(Doc),
}

impl Printed {
    /// The tag the printed scalar resolves to without a tag of its own, or
    /// no tag (`""`) where readers do not agree on it: a plain scalar that a
    /// YAML 1.1 reader takes for another type than the Core schema does
    /// (`yes`, `012`) under `yaml_version` 1.1; in every version `<<`, which
    /// many readers take for a merge key, `=`, the value key of YAML 1.1, and
    /// a string that looks like a number (`012`, `1e3`), which the parser reads
    /// as a string where the Core schema of YAML 1.2.2 reads a number.  The
    /// quote decision keeps the quotes of the same strings.
    fn resolved_tag(&self, value: &str, version: YamlVersion) -> &'static str {
        match self {
            Self::Plain(_) if matches!(value, "<<" | "=") => None,
            Self::Plain(_)
                if plain_core_tag(value) == Some(ResolvedTag::Str) && looks_like_number(value) =>
            {
                None
            }
            Self::Plain(_)
                if version == YamlVersion::V1_1 && yaml_1_1_reads_as_another_type(value) =>
            {
                None
            }
            Self::Plain(_) => plain_core_tag(value),
            Self::Quoted(_) => Some(ResolvedTag::Str),
        }
        .map_or("", ResolvedTag::as_str)
    }

    fn into_doc(self) -> Doc {
        match self {
            Self::Plain(doc) | Self::Quoted(doc) => doc,
        }
    }
}

/// Render `node`; `context` tells where it sits.  In a flow collection `,` `[`
/// `]` `{` `}` end a plain scalar (`ns-plain-char(c)` [130] admits only
/// `ns-plain-safe(c)` [127], which is `ns-plain-safe-in` [129] = `ns-char -
/// c-flow-indicator` in flow context), so a scalar holding one of them is
/// emitted quoted.
fn render_node(
    node: &Node<Span>,
    print: Print<'_>,
    context: Context,
    header_comment: Option<&str>,
) -> Doc {
    match node {
        Node::Scalar { value, style, .. } => {
            let site = Site {
                context,
                header_comment,
            };
            scalar_to_doc(node, value, *style, print, site)
        }

        Node::Mapping { entries, style, .. } => {
            let lead = Lead::of(node, print);
            let Entry { above, doc } =
                mapping_render::mapping_to_parts(entries, *style, print, lead);
            // An empty mapping prints `{}` on the line of its properties.
            let effective_style = printed_style(node, print);
            with_comments_above(
                mapping_render::prepend_collection_properties(doc, node, print, effective_style),
                above,
            )
        }

        Node::Sequence { items, style, .. } => {
            let Entry { above, doc } = sequence_render::sequence_to_parts(
                items,
                *style,
                sequence_render::Pairs::of(node, print),
                print,
            );
            // An empty sequence prints `[]` on the line of its properties.
            let effective_style = printed_style(node, print);
            with_comments_above(
                mapping_render::prepend_collection_properties(doc, node, print, effective_style),
                above,
            )
        }

        Node::Alias { name, .. } => text(format!("*{name}")),
    }
}

/// Where a scalar is printed and what its line holds.
#[derive(Clone, Copy)]
struct Site<'a> {
    context: Context,
    header_comment: Option<&'a str>,
}

/// Render the scalar `node`, which has `value` and `style`.  It is a
/// function of its own, apart from `render_node`: its many temporaries would
/// otherwise grow the frame that every level of nesting in a collection pays
/// for, and a debug build of the formatter would overflow a 2 MiB stack at a
/// depth the loader accepts.
fn scalar_to_doc(
    node: &Node<Span>,
    value: &str,
    style: ScalarStyle,
    print: Print<'_>,
    site: Site<'_>,
) -> Doc {
    let (properties, doc) = scalar_to_parts(node, value, style, print, site);
    if properties.is_empty() {
        doc
    } else {
        concat(vec![text(properties), doc])
    }
}

/// The properties of the scalar `node` as they print before its text, ending in
/// a space where text follows them, and that text.
fn scalar_to_parts(
    node: &Node<Span>,
    value: &str,
    style: ScalarStyle,
    print: Print<'_>,
    site: Site<'_>,
) -> (String, Doc) {
    let Site {
        context,
        header_comment,
    } = site;
    let quote_empty = context == Context::FlowSeqItem;
    let scalar_doc = match style {
        ScalarStyle::Literal(_) | ScalarStyle::Folded(_) => Printed::Quoted(repr_block_to_doc(
            value,
            style,
            print.options.indent_width(),
            header_comment,
        )),
        ScalarStyle::Plain | ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted => {
            let printed = flow_scalar_text(node, value, style, print, context);
            if printed.plain {
                Printed::Plain(text(printed.text))
            } else {
                Printed::Quoted(text(printed.text))
            }
        }
    };

    // The output has no text for the value of an empty scalar, except in
    // a flow sequence, where it is `""`.
    // A block scalar keeps its header, which holds the comment of its line,
    // and a quoted one its quotes: a comment after properties alone reads
    // back as a comment above the node.
    let value_absent = value.is_empty() && !quote_empty && matches!(style, ScalarStyle::Plain);
    let printed = properties(node, print, || {
        scalar_doc.resolved_tag(value, print.yaml_version())
    });
    let scalar_doc = scalar_doc.into_doc();
    // Text after the properties needs a space.
    let properties = match printed {
        Some(properties) if value_absent => properties,
        Some(properties) => properties + " ",
        None => String::new(),
    };
    (properties, scalar_doc)
}

/// How the scalar `node`, which is no block scalar, prints in `context`.
fn flow_scalar_text(
    node: &Node<Span>,
    value: &str,
    style: ScalarStyle,
    print: Print<'_>,
    context: Context,
) -> ScalarText {
    let span = span_of(node);
    let scalar = FlowScalar {
        value,
        style,
        span_text: print
            .tree
            .source
            .get(span.start as usize..span.end as usize),
        in_flow: matches!(
            context,
            Context::Flow | Context::FlowSeqItem | Context::FlowKey
        ),
        flow_seq_item: context == Context::FlowSeqItem,
        colon_follows: matches!(context, Context::BlockKey | Context::FlowKey),
        // Only a scalar that starts like a document marker depends on it, so
        // the others skip the lookup.
        at_margin: value.starts_with(['-', '.'])
            && matches!(context, Context::Block | Context::BlockKey)
            && print.tree.may_start_a_line(node)
            && prints_no_properties_when_quoted(node, print),
    };
    scalar_text(scalar, print.options, print.yaml_version())
}

/// Whether the scalar `node` prints no anchor and no tag in its quoted form.
/// Properties before a scalar keep it off the start of its line.  The quote
/// decision uses this before it knows the form: a tag a quoted scalar prints
/// stays in the plain form too, since an option removes a scalar's tag only
/// where the scalar resolves to it untagged, and a quoted scalar resolves to
/// `!!str`, the most a plain scalar does.  Where the quoted form prints none,
/// the scalar prints quoted.
fn prints_no_properties_when_quoted(node: &Node<Span>, print: Print<'_>) -> bool {
    properties(node, print, || ResolvedTag::Str.as_str()).is_none()
}

/// Emit a node for use inside a flow collection (flow sequence or flow mapping).
///
/// A scalar that contains flow indicators is quoted whatever its source
/// style, so it is not misread as a separator or delimiter by a YAML parser.
pub(super) fn flow_item_to_doc(node: &Node<Span>, print: Print<'_>) -> Doc {
    render_node(node, print, Context::Flow, None)
}

/// Emit a node for use as an item of a flow sequence.  An item that has no text
/// of its own (an empty scalar) prints `""`: nothing may stand between two
/// commas (`[a, , b]` is an error), and properties without a node (`[&a ]`)
/// load as an empty scalar, so the explicit empty string keeps the item visible
/// and spells its null tag out (`[&a !!null ""]`).  The shorter `[&a]` would
/// load to the same data; the longer form is kept so that the output does not
/// depend on how a parser reads properties alone.
pub(super) fn flow_seq_item_to_doc(node: &Node<Span>, print: Print<'_>) -> Doc {
    render_node(node, print, Context::FlowSeqItem, None)
}
