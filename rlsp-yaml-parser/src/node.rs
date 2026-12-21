// SPDX-License-Identifier: MIT

//! YAML AST node types.
//!
//! [`Node<Loc>`] is the core type — a YAML value parameterized by its
//! location type.  For most uses `Loc = Span`.  The loader produces
//! `Vec<Document<Span>>`.

use std::borrow::Cow;
use std::sync::Arc;

use crate::event::{CollectionStyle, ScalarStyle};
use crate::pos::{LineIndex, Span};
use crate::schema::Schema;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// A YAML document: a root node plus directive metadata.
///
/// Every comment of a loaded stream is stored in exactly one place.  The
/// document owns the comments that sit around its root; the four comment
/// fields below follow the order of the source:
///
/// 1. [`prefix_comments`](Self::prefix_comments) — before `---` or before the
///    content of an implicit document.
/// 2. [`comments`](Self::comments) — after `---`, before the root.
/// 3. [`end_comments`](Self::end_comments) — after the root, before `...`,
///    the next `---`, or the end of input.
/// 4. [`after_end_comments`](Self::after_end_comments) — after the last `...`.
///
/// All other comments belong to a node: see [`NodeMeta::leading_comments`]
/// and [`NodeMeta::trailing_comment`].  A stream that holds only comments
/// loads as zero documents, so its comments are not in the AST.
///
/// A document of the loader also knows where each of these comments stands,
/// those of its nodes included: see [`comment_spans`](Self::comment_spans).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Document<Loc = Span> {
    /// The root node of the document.
    pub root: Node<Loc>,
    /// YAML version declared by a `%YAML` directive, if present (e.g. `(1, 2)`).
    pub version: Option<(u8, u8)>,
    /// The schema that resolved the tags of the document's untagged nodes:
    /// the loader's, or the one the `%YAML` directive chose
    /// ([`LoaderOptions::schema_from_yaml_directive`](crate::loader::LoaderOptions::schema_from_yaml_directive)).
    pub schema: Schema,
    /// Tag handle/prefix pairs declared by `%TAG` directives (handle, prefix).
    pub tags: Vec<(String, String)>,
    /// Comments before the document's `---` marker, or before the content of
    /// an implicit document.  This includes the comments on `%YAML` and `%TAG`
    /// directive lines and the comments between a preceding document's `...`
    /// and this document.
    pub prefix_comments: Vec<String>,
    /// Comments after the `---` marker (on its line or below) and before the
    /// root node.
    pub comments: Vec<String>,
    /// Comments after the root node and before `...`, the next `---`, or the
    /// end of input.  This includes the comments that no node inherits: an
    /// own-line comment before the value of the last entry (`a:\n  # c\n  v`)
    /// or after the last entry of a nested collection.
    pub end_comments: Vec<String>,
    /// Comments after the last `...` marker, when no document follows.  Only
    /// the last document of a stream has any.
    pub after_end_comments: Vec<String>,
    /// Whether the document was introduced with an explicit `---` marker.
    pub explicit_start: bool,
    /// Whether the document was closed with an explicit `...` marker.
    pub explicit_end: bool,
    /// Line index for resolving byte offsets to `(line, column)` pairs.
    /// Shared via `Arc` across all documents in a multi-doc stream so that
    /// only one copy of the source string and newline table is kept in memory.
    /// Only populated when `Loc = Span` (i.e., when constructed by the loader).
    pub(crate) line_index: Option<Arc<LineIndex>>,
    /// The span of every comment this document owns, in source order.
    /// Only populated by the loader.
    pub(crate) comment_spans: Vec<Span>,
}

impl<Loc: PartialEq> PartialEq for Document<Loc> {
    fn eq(&self, other: &Self) -> bool {
        self.root == other.root
            && self.version == other.version
            && self.schema == other.schema
            && self.tags == other.tags
            && self.prefix_comments == other.prefix_comments
            && self.comments == other.comments
            && self.end_comments == other.end_comments
            && self.after_end_comments == other.after_end_comments
            && self.explicit_start == other.explicit_start
            && self.explicit_end == other.explicit_end
        // line_index and comment_spans are excluded: they are derived from
        // the source and do not represent document content.
    }
}

impl<Loc> Document<Loc> {
    /// Construct a document with the given root node and all metadata set to
    /// their default values.
    ///
    /// This constructor is intended for unit tests that synthesise AST nodes
    /// without going through the loader.  The `line_index` is set to `None`;
    /// calling `line_index()` on the resulting document will panic.  The
    /// document has no comment spans, and its schema is [`Schema::Core`].
    pub const fn with_root(root: Node<Loc>) -> Self {
        Self {
            root,
            version: None,
            schema: Schema::Core,
            tags: Vec::new(),
            prefix_comments: Vec::new(),
            comments: Vec::new(),
            end_comments: Vec::new(),
            after_end_comments: Vec::new(),
            explicit_start: false,
            explicit_end: false,
            line_index: None,
            comment_spans: Vec::new(),
        }
    }
}

impl Document<Span> {
    /// The span of every comment this document owns, in source order: from
    /// the `#` to the end of the line's content (YAML 1.2.2 production [75]).
    ///
    /// A document owns the comments of its four comment fields and of its
    /// nodes, so every comment of a stream that has a document is in exactly
    /// one document.  A document that the loader did not build has no spans.
    ///
    /// ```
    /// let docs = rlsp_yaml_parser::load("a: 1 # one\n---\n# two\nb: 2\n").unwrap();
    /// let spans: Vec<_> = docs
    ///     .iter()
    ///     .map(|doc| doc.comment_spans().iter().map(|span| (span.start, span.end)).collect::<Vec<_>>())
    ///     .collect();
    /// assert_eq!(spans, [vec![(5, 10)], vec![(15, 20)]]);
    /// ```
    #[must_use]
    pub fn comment_spans(&self) -> &[Span] {
        &self.comment_spans
    }

    /// Return the `LineIndex` for this document, used to resolve byte offsets
    /// from `Span` values to `(line, column)` pairs.
    ///
    /// # Panics
    ///
    /// Panics if the document was not created by the loader (i.e., `line_index`
    /// is `None`). All documents returned by `load()` or `Loader::load()` have a
    /// `LineIndex` set.
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "documents from load() always have line_index set; None only for manually constructed test documents"
    )]
    pub fn line_index(&self) -> &LineIndex {
        self.line_index
            .as_deref()
            .expect("Document<Span> must have a LineIndex from the loader")
    }
}

/// Rare per-node fields that are absent on most nodes in typical documents.
///
/// Bundled behind `Option<Box<NodeMeta>>` on `Node::Scalar`, `Node::Mapping`,
/// and `Node::Sequence` so that the common case (no anchor, no user-authored
/// tag location, no comments) pays only one 8-byte pointer instead of ~200
/// bytes of inline storage.  When `meta` is `None` all five fields read as
/// their zero/empty defaults via the `Node` accessor methods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeMeta<Loc = Span> {
    /// Anchor name defined on this node (e.g. `&anchor`), if any.
    pub anchor: Option<String>,
    /// Source span of the `&name` anchor token — from `&` through the last byte of the
    /// name.  `Some` when `anchor` is `Some`; `None` otherwise.
    pub anchor_loc: Option<Loc>,
    /// Source span of the tag token — from `!` through the last byte of the tag.
    /// `Some` when a user-authored tag is present; `None` for resolver-injected tags.
    pub tag_loc: Option<Loc>,
    /// Comment lines that appear before this node (e.g. `# note`): the
    /// own-line comments above a mapping key or sequence item, the comment
    /// after the `-` or `?` indicator of an item or key (`- # note`), and
    /// the own-line comments between a key and its value, which go to the
    /// first entry of a nested collection or to the next entry.  Comments
    /// around the document root are on [`Document`] instead.
    pub leading_comments: Option<Vec<String>>,
    /// The comment on the line this node's text ends on (e.g. `a: 1 # note`).
    /// A mapping key owns the comment that follows it on its own line
    /// (`k: # note`, `a: &x # note`, `a: !t # note`), and a block scalar owns
    /// the comment on its header line (`| # note`).  A block collection has
    /// none for the comment on the next item's line (`- # note`), which is a
    /// leading comment of that item.  An empty scalar has no text of its own;
    /// as the value of a mapping entry it owns the comment after the `:` of an
    /// explicit entry or after its anchor or tag (`? k` above `: # note`, `k:`
    /// above `  !t # note`), when that comment comes first between the key and
    /// the value.
    pub trailing_comment: Option<String>,
}

impl<Loc> NodeMeta<Loc> {
    /// Return `true` if all fields are `None` / empty — used to decide whether
    /// to store `None` or `Some(Box::new(self))`.
    #[inline]
    pub(crate) const fn is_all_none(&self) -> bool {
        self.anchor.is_none()
            && self.anchor_loc.is_none()
            && self.tag_loc.is_none()
            && self.leading_comments.is_none()
            && self.trailing_comment.is_none()
    }

    /// Wrap into `Option<Box<NodeMeta>>`, returning `None` when all fields are absent.
    #[inline]
    pub fn into_option(self) -> Option<Box<Self>> {
        if self.is_all_none() {
            None
        } else {
            Some(Box::new(self))
        }
    }
}

/// A YAML node parameterized by its location type.
#[derive(Debug, Clone, PartialEq)]
pub enum Node<Loc = Span> {
    /// A scalar value.
    Scalar {
        /// The scalar content as a UTF-8 string (after block/flow unfolding).
        value: String,
        /// The presentation style used in the source (plain, single-quoted, etc.).
        style: ScalarStyle,
        /// Tag applied to this node (e.g. `!!str`), if any.
        tag: Option<Cow<'static, str>>,
        /// Source span covering this scalar in the input.
        loc: Loc,
        /// Rare fields: `anchor`, `anchor_loc`, `tag_loc`, `leading_comments`, `trailing_comment`.
        /// `None` for the common case where none of these are set.
        meta: Option<Box<NodeMeta<Loc>>>,
    },
    /// A mapping (sequence of key–value pairs preserving declaration order).
    Mapping {
        /// Key–value pairs in declaration order.
        entries: Vec<(Self, Self)>,
        /// The presentation style used in the source (block or flow).
        style: CollectionStyle,
        /// Tag applied to this mapping (e.g. `!!map`), if any.
        tag: Option<Cow<'static, str>>,
        /// Source span of the mapping.  A block mapping spans from its first
        /// key to its last entry.  A flow mapping `{...}` spans from its `{` to
        /// its `}`, the `}` not included.  A single pair in a flow sequence
        /// (`a: 1` in `[a: 1, b]`) spans from its key, or from its `?`, to
        /// the `,` or `]` that ends it, the `,` or `]` not included.
        loc: Loc,
        /// Rare fields: `anchor`, `anchor_loc`, `tag_loc`, `leading_comments`, `trailing_comment`.
        /// `None` for the common case where none of these are set.
        meta: Option<Box<NodeMeta<Loc>>>,
    },
    /// A sequence (ordered list of nodes).
    Sequence {
        /// Ordered list of child nodes.
        items: Vec<Self>,
        /// The presentation style used in the source (block or flow).
        style: CollectionStyle,
        /// Tag applied to this sequence (e.g. `!!seq`), if any.
        tag: Option<Cow<'static, str>>,
        /// Source span of the sequence.  A block sequence spans from its first
        /// `-` to its last item.  A flow sequence `[...]` spans from its `[` to
        /// its `]`, the `]` not included.
        loc: Loc,
        /// Rare fields: `anchor`, `anchor_loc`, `tag_loc`, `leading_comments`, `trailing_comment`.
        /// `None` for the common case where none of these are set.
        meta: Option<Box<NodeMeta<Loc>>>,
    },
    /// An alias reference (lossless mode only — resolved mode expands these).
    Alias {
        /// The anchor name this alias refers to (without the `*` sigil).
        name: String,
        /// Source span covering the `*name` alias token.
        loc: Loc,
        /// Comment lines that appear before this node.
        leading_comments: Option<Vec<String>>,
        /// Inline comment on the same line as this node.
        trailing_comment: Option<String>,
    },
}

impl<Loc> Node<Loc> {
    /// Returns the anchor name if this node defines one.
    #[inline]
    pub fn anchor(&self) -> Option<&str> {
        match self {
            Self::Scalar { meta, .. }
            | Self::Mapping { meta, .. }
            | Self::Sequence { meta, .. } => meta.as_ref().and_then(|m| m.anchor.as_deref()),
            Self::Alias { .. } => None,
        }
    }

    /// Returns the source span of the `&name` anchor token, if any.
    ///
    /// `Some(span)` when `anchor()` is `Some`; `None` otherwise.
    /// Always `None` for [`Node::Alias`] — the alias span is in `loc`.
    #[inline]
    pub fn anchor_loc(&self) -> Option<Loc>
    where
        Loc: Copy,
    {
        match self {
            Self::Scalar { meta, .. }
            | Self::Mapping { meta, .. }
            | Self::Sequence { meta, .. } => meta.as_ref().and_then(|m| m.anchor_loc),
            Self::Alias { .. } => None,
        }
    }

    /// Returns the source span of the tag token, if any.
    ///
    /// `Some(span)` when a user-authored tag is present; `None` for resolver-injected tags.
    /// Always `None` for [`Node::Alias`].
    #[inline]
    pub fn tag_loc(&self) -> Option<Loc>
    where
        Loc: Copy,
    {
        match self {
            Self::Scalar { meta, .. }
            | Self::Mapping { meta, .. }
            | Self::Sequence { meta, .. } => meta.as_ref().and_then(|m| m.tag_loc),
            Self::Alias { .. } => None,
        }
    }

    /// Returns the leading comments for this node.
    #[inline]
    pub fn leading_comments(&self) -> &[String] {
        match self {
            Self::Scalar { meta, .. }
            | Self::Mapping { meta, .. }
            | Self::Sequence { meta, .. } => meta
                .as_ref()
                .and_then(|m| m.leading_comments.as_deref())
                .unwrap_or(&[]),
            Self::Alias {
                leading_comments, ..
            } => leading_comments.as_deref().unwrap_or(&[]),
        }
    }

    /// Returns the trailing comment for this node, if any.
    #[inline]
    pub fn trailing_comment(&self) -> Option<&str> {
        match self {
            Self::Scalar { meta, .. }
            | Self::Mapping { meta, .. }
            | Self::Sequence { meta, .. } => {
                meta.as_ref().and_then(|m| m.trailing_comment.as_deref())
            }
            Self::Alias {
                trailing_comment, ..
            } => trailing_comment.as_deref(),
        }
    }

    /// Clear the anchor and `anchor_loc` on this node, leaving its other fields
    /// untouched.  No-op on `Node::Alias`.
    pub fn clear_anchor(&mut self) {
        match self {
            Self::Scalar { meta, .. }
            | Self::Mapping { meta, .. }
            | Self::Sequence { meta, .. } => {
                if let Some(m) = meta.as_mut() {
                    m.anchor = None;
                    m.anchor_loc = None;
                    // Collapse box to None if no other fields remain set.
                    if m.is_all_none() {
                        *meta = None;
                    }
                }
            }
            Self::Alias { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use rstest::rstest;

    use super::*;
    use crate::event::{CollectionStyle, ScalarStyle};
    use crate::pos::Span;

    fn zero_span() -> Span {
        Span { start: 0, end: 0 }
    }

    fn plain_scalar(value: &str) -> Node<Span> {
        Node::Scalar {
            value: value.to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: None,
        }
    }

    // -----------------------------------------------------------------------
    // META-*: NodeMeta None/Some gating
    // -----------------------------------------------------------------------

    // META-1: scalar_all_none_meta_fields_produces_meta_none
    #[test]
    fn scalar_all_none_meta_fields_produces_meta_none() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert!(
            matches!(node, Node::Scalar { meta: None, .. }),
            "all-None meta fields must produce meta: None"
        );
    }

    // META-2: scalar_with_anchor_only_produces_meta_some
    #[test]
    fn scalar_with_anchor_only_produces_meta_some() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: Some("a".to_owned()),
                anchor_loc: None,
                tag_loc: None,
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert!(
            matches!(node, Node::Scalar { meta: Some(_), .. }),
            "anchor-only meta must produce meta: Some"
        );
    }

    // META-3: scalar_with_leading_comment_only_produces_meta_some
    #[test]
    fn scalar_with_leading_comment_only_produces_meta_some() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: Some(vec!["# x".to_owned()]),
                trailing_comment: None,
            }
            .into_option(),
        };
        assert!(
            matches!(node, Node::Scalar { meta: Some(_), .. }),
            "leading-comment-only meta must produce meta: Some"
        );
    }

    // META-4: scalar_with_trailing_comment_only_produces_meta_some
    #[test]
    fn scalar_with_trailing_comment_only_produces_meta_some() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: None,
                trailing_comment: Some("# y".to_owned()),
            }
            .into_option(),
        };
        assert!(
            matches!(node, Node::Scalar { meta: Some(_), .. }),
            "trailing-comment-only meta must produce meta: Some"
        );
    }

    // META-5: scalar_with_tag_loc_only_produces_meta_some
    #[test]
    fn scalar_with_tag_loc_only_produces_meta_some() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: Some(zero_span()),
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert!(
            matches!(node, Node::Scalar { meta: Some(_), .. }),
            "tag-loc-only meta must produce meta: Some"
        );
    }

    // META-6: mapping_all_none_meta_fields_produces_meta_none
    #[test]
    fn mapping_all_none_meta_fields_produces_meta_none() {
        let node = Node::Mapping {
            entries: vec![],
            style: CollectionStyle::Block,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert!(
            matches!(node, Node::Mapping { meta: None, .. }),
            "all-None mapping meta must produce meta: None"
        );
    }

    // META-7: sequence_all_none_meta_fields_produces_meta_none
    #[test]
    fn sequence_all_none_meta_fields_produces_meta_none() {
        let node = Node::Sequence {
            items: vec![],
            style: CollectionStyle::Block,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert!(
            matches!(node, Node::Sequence { meta: None, .. }),
            "all-None sequence meta must produce meta: None"
        );
    }

    // -----------------------------------------------------------------------
    // ACC-*: accessor behavior
    // -----------------------------------------------------------------------

    // ACC-1: accessor_anchor_returns_none_when_meta_is_none
    #[test]
    fn accessor_anchor_returns_none_when_meta_is_none() {
        let node = plain_scalar("v");
        assert_eq!(node.anchor(), None);
    }

    // ACC-2: accessor_anchor_returns_some_when_meta_is_some
    #[test]
    fn accessor_anchor_returns_some_when_meta_is_some() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: Some("a".to_owned()),
                anchor_loc: None,
                tag_loc: None,
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_eq!(node.anchor(), Some("a"));
    }

    // ACC-3: accessor_anchor_loc_returns_none_when_meta_is_none
    #[test]
    fn accessor_anchor_loc_returns_none_when_meta_is_none() {
        let node = plain_scalar("v");
        assert_eq!(node.anchor_loc(), None);
    }

    // ACC-4: accessor_anchor_loc_returns_some_when_set
    #[test]
    fn accessor_anchor_loc_returns_some_when_set() {
        let span = zero_span();
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: Some("a".to_owned()),
                anchor_loc: Some(span),
                tag_loc: None,
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_eq!(node.anchor_loc(), Some(span));
    }

    // ACC-5: accessor_tag_loc_returns_none_when_meta_is_none
    #[test]
    fn accessor_tag_loc_returns_none_when_meta_is_none() {
        let node = plain_scalar("v");
        assert_eq!(node.tag_loc(), None);
    }

    // ACC-6: accessor_tag_loc_returns_some_when_set
    #[test]
    fn accessor_tag_loc_returns_some_when_set() {
        let span = zero_span();
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: Some(span),
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_eq!(node.tag_loc(), Some(span));
    }

    // ACC-7: accessor_leading_comments_returns_empty_slice_when_meta_is_none
    #[test]
    fn accessor_leading_comments_returns_empty_slice_when_meta_is_none() {
        let node = plain_scalar("v");
        assert_eq!(node.leading_comments(), &[] as &[String]);
    }

    // ACC-8: accessor_leading_comments_returns_slice_when_set
    #[test]
    fn accessor_leading_comments_returns_slice_when_set() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: Some(vec!["# x".to_owned()]),
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_eq!(node.leading_comments(), &["# x"]);
    }

    // ACC-9: accessor_trailing_comment_returns_none_when_meta_is_none
    #[test]
    fn accessor_trailing_comment_returns_none_when_meta_is_none() {
        let node = plain_scalar("v");
        assert_eq!(node.trailing_comment(), None);
    }

    // ACC-10: accessor_trailing_comment_returns_some_when_set
    #[test]
    fn accessor_trailing_comment_returns_some_when_set() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: None,
                trailing_comment: Some("# y".to_owned()),
            }
            .into_option(),
        };
        assert_eq!(node.trailing_comment(), Some("# y"));
    }

    // ACC-ALIAS-1: alias_anchor_returns_none
    #[test]
    fn alias_anchor_returns_none() {
        let node = Node::Alias {
            name: "x".to_owned(),
            loc: zero_span(),
            leading_comments: None,
            trailing_comment: None,
        };
        assert_eq!(node.anchor(), None);
        assert_eq!(node.anchor_loc(), None);
        assert_eq!(node.tag_loc(), None);
    }

    // SIZE-1: node_span_size_fits_target
    const _: () = assert!(
        std::mem::size_of::<Node<Span>>() <= 120,
        "Node<Span> must be <= 120 bytes"
    );
    #[test]
    fn node_span_size_fits_target() {
        let size = std::mem::size_of::<Node<Span>>();
        assert!(
            size <= 120,
            "Node<Span> size {size} exceeds 120-byte target"
        );
    }

    // CROSS-1: clear_anchor_sets_anchor_and_anchor_loc_to_none
    #[test]
    fn clear_anchor_sets_anchor_and_anchor_loc_to_none() {
        let mut node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: Some("a".to_owned()),
                anchor_loc: Some(zero_span()),
                tag_loc: None,
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        node.clear_anchor();
        assert_eq!(
            node.anchor(),
            None,
            "anchor must be None after clear_anchor"
        );
        assert_eq!(
            node.anchor_loc(),
            None,
            "anchor_loc must be None after clear_anchor"
        );
        // Only anchor was set, so meta should collapse to None.
        assert!(
            matches!(node, Node::Scalar { meta: None, .. }),
            "meta must collapse to None when all fields become None"
        );
    }

    // NF-1: node_debug_includes_leading_comments
    #[test]
    fn node_debug_includes_leading_comments() {
        let node = Node::Scalar {
            value: "val".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: Some(vec!["# note".to_owned()]),
                trailing_comment: None,
            }
            .into_option(),
        };
        let debug = format!("{node:?}");
        assert!(debug.contains("# note"), "debug output: {debug}");
    }

    // NF-2: node_partial_eq_considers_leading_comments
    #[test]
    fn node_partial_eq_considers_leading_comments() {
        let a = Node::Scalar {
            value: "val".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: Some(vec!["# a".to_owned()]),
                trailing_comment: None,
            }
            .into_option(),
        };
        let b = Node::Scalar {
            value: "val".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: Some(vec!["# b".to_owned()]),
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_ne!(a, b);
    }

    // NF-3: node_clone_preserves_comments
    #[test]
    fn node_clone_preserves_comments() {
        let node = Node::Scalar {
            value: "val".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: None,
                leading_comments: Some(vec!["# x".to_owned()]),
                trailing_comment: Some("# y".to_owned()),
            }
            .into_option(),
        };
        let cloned = node.clone();
        assert_eq!(node, cloned);
        assert_eq!(cloned.leading_comments(), &["# x"]);
        assert_eq!(cloned.trailing_comment(), Some("# y"));
    }

    // Sanity: plain_scalar helper produces empty comment fields.
    #[test]
    fn plain_scalar_has_empty_comments() {
        let n = plain_scalar("hello");
        assert!(n.leading_comments().is_empty());
        assert!(n.trailing_comment().is_none());
    }

    fn bare_document(explicit_start: bool, explicit_end: bool) -> Document<Span> {
        Document {
            root: plain_scalar("val"),
            version: None,
            schema: Schema::Core,
            tags: Vec::new(),
            prefix_comments: Vec::new(),
            comments: Vec::new(),
            end_comments: Vec::new(),
            after_end_comments: Vec::new(),
            explicit_start,
            explicit_end,
            line_index: None,
            comment_spans: Vec::new(),
        }
    }

    // NF-DOC-1: explicit_start and explicit_end default to false
    #[test]
    fn document_explicit_flags_in_equality() {
        let a = bare_document(false, false);
        let b = bare_document(false, false);
        assert_eq!(a, b);
    }

    #[test]
    fn documents_that_differ_only_in_comment_spans_are_equal() {
        let a = bare_document(false, false);
        let mut b = bare_document(false, false);
        b.comment_spans.push(Span { start: 3, end: 7 });
        assert_eq!(a, b);
    }

    #[test]
    fn document_built_from_a_root_has_no_comment_spans() {
        let doc = Document::with_root(plain_scalar("val"));
        assert!(doc.comment_spans().is_empty());
    }

    // NF-DOC-2: PartialEq distinguishes differing explicit_start
    #[test]
    fn document_partial_eq_distinguishes_explicit_start() {
        let a = bare_document(true, false);
        let b = bare_document(false, false);
        assert_ne!(a, b);
    }

    // NF-DOC-3: PartialEq distinguishes differing explicit_end
    #[test]
    fn document_partial_eq_distinguishes_explicit_end() {
        let a = bare_document(false, true);
        let b = bare_document(false, false);
        assert_ne!(a, b);
    }

    // NF-DOC-4: Clone preserves both flags
    #[test]
    fn document_clone_preserves_explicit_flags() {
        let doc = bare_document(true, true);
        let cloned = doc.clone();
        assert_eq!(doc, cloned);
        assert!(cloned.explicit_start);
        assert!(cloned.explicit_end);
    }

    // Each of the four document comment fields takes part in equality.
    #[rstest]
    #[case::prefix_comments(|doc: &mut Document<Span>| doc.prefix_comments.push("# c".to_owned()))]
    #[case::comments(|doc: &mut Document<Span>| doc.comments.push("# c".to_owned()))]
    #[case::end_comments(|doc: &mut Document<Span>| doc.end_comments.push("# c".to_owned()))]
    #[case::after_end_comments(
        |doc: &mut Document<Span>| doc.after_end_comments.push("# c".to_owned())
    )]
    fn document_partial_eq_distinguishes_each_comment_field(
        #[case] set_comment: fn(&mut Document<Span>),
    ) {
        let a = bare_document(false, false);
        let mut b = bare_document(false, false);
        set_comment(&mut b);
        assert_ne!(a, b);
    }

    #[test]
    fn document_with_root_has_no_comments() {
        let doc = Document::with_root(plain_scalar("v"));
        assert!(doc.prefix_comments.is_empty());
        assert!(doc.comments.is_empty());
        assert!(doc.end_comments.is_empty());
        assert!(doc.after_end_comments.is_empty());
    }

    // -----------------------------------------------------------------------
    // AL-NODE: anchor_loc() accessor
    // -----------------------------------------------------------------------

    // AL-NODE-1: anchor_loc_accessor_returns_some_for_anchored_scalar
    #[test]
    fn anchor_loc_accessor_returns_some_for_anchored_scalar() {
        let span = zero_span();
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: Some("a".to_owned()),
                anchor_loc: Some(span),
                tag_loc: None,
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_eq!(node.anchor_loc(), Some(span));
    }

    // AL-NODE-2: anchor_loc_accessor_returns_none_for_unanchored_scalar
    #[test]
    fn anchor_loc_accessor_returns_none_for_unanchored_scalar() {
        let node = plain_scalar("v");
        assert_eq!(node.anchor_loc(), None);
    }

    // AL-NODE-3: anchor_loc_accessor_returns_none_for_alias
    #[test]
    fn anchor_loc_accessor_returns_none_for_alias() {
        let node = Node::Alias {
            name: "x".to_owned(),
            loc: zero_span(),
            leading_comments: None,
            trailing_comment: None,
        };
        assert_eq!(node.anchor_loc(), None);
    }

    // AL-NODE-4: anchor_loc_accessor_returns_some_for_anchored_mapping
    #[test]
    fn anchor_loc_accessor_returns_some_for_anchored_mapping() {
        let span = zero_span();
        let node = Node::Mapping {
            entries: vec![],
            style: CollectionStyle::Block,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: Some("m".to_owned()),
                anchor_loc: Some(span),
                tag_loc: None,
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_eq!(node.anchor_loc(), Some(span));
    }

    // AL-NODE-5: anchor_loc_accessor_returns_some_for_anchored_sequence
    #[test]
    fn anchor_loc_accessor_returns_some_for_anchored_sequence() {
        let span = zero_span();
        let node = Node::Sequence {
            items: vec![],
            style: CollectionStyle::Block,
            tag: None,
            loc: zero_span(),
            meta: NodeMeta {
                anchor: Some("s".to_owned()),
                anchor_loc: Some(span),
                tag_loc: None,
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_eq!(node.anchor_loc(), Some(span));
    }

    // -----------------------------------------------------------------------
    // TL-NODE: tag_loc() accessor
    // -----------------------------------------------------------------------

    // TL-NODE-1: tag_loc_accessor_returns_some_for_tagged_scalar
    #[test]
    fn tag_loc_accessor_returns_some_for_tagged_scalar() {
        let span = zero_span();
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: Some(Cow::Owned("!t".to_owned())),
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: Some(span),
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_eq!(node.tag_loc(), Some(span));
    }

    // TL-NODE-2: tag_loc_accessor_returns_none_for_untagged_scalar
    #[test]
    fn tag_loc_accessor_returns_none_for_untagged_scalar() {
        let node = plain_scalar("v");
        assert_eq!(node.tag_loc(), None);
    }

    // TL-NODE-3: tag_loc_accessor_returns_none_for_alias
    #[test]
    fn tag_loc_accessor_returns_none_for_alias() {
        let node = Node::Alias {
            name: "x".to_owned(),
            loc: zero_span(),
            leading_comments: None,
            trailing_comment: None,
        };
        assert_eq!(node.tag_loc(), None);
    }

    // TL-NODE-4: tag_loc_accessor_returns_some_for_tagged_mapping
    #[test]
    fn tag_loc_accessor_returns_some_for_tagged_mapping() {
        let span = zero_span();
        let node = Node::Mapping {
            entries: vec![],
            style: CollectionStyle::Block,
            tag: Some(Cow::Owned("!!map".to_owned())),
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: Some(span),
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_eq!(node.tag_loc(), Some(span));
    }

    // TL-NODE-5: tag_loc_accessor_returns_some_for_tagged_sequence
    #[test]
    fn tag_loc_accessor_returns_some_for_tagged_sequence() {
        let span = zero_span();
        let node = Node::Sequence {
            items: vec![],
            style: CollectionStyle::Block,
            tag: Some(Cow::Owned("!!seq".to_owned())),
            loc: zero_span(),
            meta: NodeMeta {
                anchor: None,
                anchor_loc: None,
                tag_loc: Some(span),
                leading_comments: None,
                trailing_comment: None,
            }
            .into_option(),
        };
        assert_eq!(node.tag_loc(), Some(span));
    }

    // -----------------------------------------------------------------------
    // COW-NODE: Cow variant construction, equality, and clone
    // -----------------------------------------------------------------------

    // COW-NODE-1: node construction with Cow::Borrowed tag compiles and round-trips
    #[test]
    fn node_construction_with_borrowed_tag() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: Some(Cow::Borrowed("tag:yaml.org,2002:str")),
            loc: zero_span(),
            meta: None,
        };
        assert_eq!(node.tag_loc(), None);
        if let Node::Scalar { tag, .. } = &node {
            assert!(matches!(tag, Some(Cow::Borrowed(_))));
        }
    }

    // COW-NODE-2: node construction with Cow::Owned tag compiles and round-trips
    #[test]
    fn node_construction_with_owned_tag() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: Some(Cow::Owned("!custom".to_owned())),
            loc: zero_span(),
            meta: None,
        };
        assert_eq!(node.tag_loc(), None);
        if let Node::Scalar { tag, .. } = &node {
            assert_eq!(tag.as_deref(), Some("!custom"));
        }
    }

    // COW-NODE-3: Borrowed and Owned with the same content compare equal
    #[test]
    fn node_partial_eq_borrowed_vs_owned_same_content() {
        let borrowed = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: Some(Cow::Borrowed("tag:yaml.org,2002:str")),
            loc: zero_span(),
            meta: None,
        };
        let owned = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: Some(Cow::Owned("tag:yaml.org,2002:str".to_owned())),
            loc: zero_span(),
            meta: None,
        };
        assert_eq!(borrowed, owned);
    }

    // COW-NODE-4: clone of Cow::Borrowed tag stays Borrowed
    #[test]
    fn node_clone_preserves_cow_variant() {
        let node = Node::Scalar {
            value: "v".to_owned(),
            style: ScalarStyle::Plain,
            tag: Some(Cow::Borrowed("tag:yaml.org,2002:str")),
            loc: zero_span(),
            meta: None,
        };
        let cloned_tag = if let Node::Scalar { tag, .. } = &node {
            tag.clone()
        } else {
            unreachable!()
        };
        assert!(
            matches!(cloned_tag, Some(Cow::Borrowed(_))),
            "cloned Borrowed tag must remain Borrowed"
        );
    }
}
