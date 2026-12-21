// SPDX-License-Identifier: MIT

use std::collections::HashSet;
use std::ptr;

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{DEFAULT_MAX_NESTING_DEPTH, Loader, Span};

use crate::editing::editor_config::LineEnding;
use crate::parser::ReadAs;
use crate::server::YamlVersion;

use super::mapping_render::CommentHolders;
use super::scalar_render::CORE_TAG_PREFIX;

/// YAML-specific formatting options.
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each bool is a distinct, well-named formatting option; a flags enum would add complexity for no benefit"
)]
// When adding or changing settings, check fixture coverage for setting
// interactions — see rlsp-yaml/tests/fixtures/AGENTS.md.
pub struct YamlFormatOptions {
    /// Maximum line width. Default: 80.
    pub print_width: usize,
    /// Spaces per indent level. Default: 2.
    pub tab_width: usize,
    /// The kind of quotes for a quoted scalar whose text allows both: single
    /// when `true`. Default: false (double quotes).
    pub single_quote: bool,
    /// Keep the kind of quotes each quoted scalar was written with. Default: false.
    pub preserve_quotes: bool,
    /// Print a quoted scalar plain where the plain scalar reads as the same
    /// string. Default: false.
    pub format_remove_unneeded_quotes: bool,
    /// Drop a written tag that says nothing: a Core schema tag the scalar
    /// resolves to anyway, and `!!map` and `!!seq` on a collection of that
    /// kind. Default: false (every written tag stays).
    pub format_remove_redundant_tags: bool,
    /// Add spaces inside flow braces: `{ a: 1 }` vs `{a: 1}`. Default: true.
    pub bracket_spacing: bool,
    /// The YAML version of the file: a document without a `%YAML` directive is
    /// read with it, and a choice that a reader of that version would read as
    /// another value follows it. For an open document the server sets the
    /// version its document store loaded the text with. Default: `V1_2`.
    pub yaml_version: YamlVersion,
    /// Override all collection styles to block. When `true`, flow sequences and
    /// flow mappings are emitted in block style regardless of the source style.
    /// Default: false.
    pub format_enforce_block_style: bool,
    /// Remove duplicate mapping keys before formatting, keeping the last
    /// occurrence (YAML spec: last value wins). Default: false.
    pub format_remove_duplicate_keys: bool,
    /// Indent block sequences that are values of mapping keys. Default: true.
    pub format_indent_sequences: bool,
    /// Line-ending style for output. Default: `LineEnding::Lf`.
    pub line_ending: LineEnding,
    /// Whether to append a trailing newline to the output. Default: `true`.
    pub insert_final_newline: bool,
    /// Deepest nesting of collections the formatter loads.  The loader and the
    /// renderers recurse once per level, so the limit protects the stack; a
    /// text nested deeper comes back unchanged.  The parser's own cap
    /// (`MAX_COLLECTION_DEPTH`) holds whatever this value: it lowers the limit
    /// and cannot raise that cap.  For an open document the server sets the
    /// limit its document store loaded the text with, so that the formatter
    /// loads its output as the store loaded the input.  Not a formatting style:
    /// it has no fixture key.  Default: `DEFAULT_MAX_NESTING_DEPTH`, the loader's
    /// default limit.
    pub max_nesting_depth: usize,
}

/// The least indentation that keeps a nested block collection under the first
/// entry of a compact one: `- ` and `? ` are two characters wide.
const MIN_INDENT_WIDTH: usize = 2;

impl YamlFormatOptions {
    /// The loader the formatter reads every text with: the server's loader
    /// ([`ReadAs::loader`]) with the limit and the version of the options.  The
    /// formatter loads its own output with it, and `format_yaml` the input;
    /// `format_loaded` gets the input's load from its caller, which for an
    /// open document is the server's document store.
    pub(super) fn loader(&self) -> Loader {
        self.read_as().loader()
    }

    /// How the options have a text loaded: their nesting limit, and
    /// `yaml_version` for a document without a `%YAML` directive.
    #[must_use]
    pub const fn read_as(&self) -> ReadAs {
        ReadAs {
            max_nesting_depth: self.max_nesting_depth,
            yaml_version: self.yaml_version,
        }
    }

    /// Spaces per indent level in the output.  `tab_width` below the width of
    /// `- ` would put the continuation lines of a compact collection left of its
    /// first entry, which reads as other data.
    pub(super) fn indent_width(&self) -> usize {
        self.tab_width.max(MIN_INDENT_WIDTH)
    }

    /// The marker (`-` or `?`) of a collection that starts on the marker's line,
    /// padded to one indent level: the first entry sits where the lines after it
    /// continue.
    pub(super) fn compact_marker(&self, marker: char) -> String {
        format!("{marker}{}", " ".repeat(self.indent_width() - 1))
    }
}

/// What the handle `!!` stands for in the text a tag is printed into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SecondaryHandle {
    /// The core schema prefix: `!!null` is the core tag `null`.
    Core,
    /// Another prefix, set by a `%TAG !!` directive that stands above the
    /// text: a core tag cannot be written with `!!` there.
    Redefined,
}

/// What the `%YAML` and `%TAG` lines of a document say for the text printed
/// below them: what `!!` stands for, and whether the document declares a YAML
/// version that reads plain scalars as YAML 1.1 does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Directives {
    secondary: SecondaryHandle,
    declares_yaml_1_1: bool,
}

impl Directives {
    /// The directives of a document that has none.
    pub const NONE: Self = Self {
        secondary: SecondaryHandle::Core,
        declares_yaml_1_1: false,
    };

    /// The directives of `document`, for text that stays below them.  A
    /// `%TAG !!` line with another prefix than the Core schema's redefines
    /// `!!`; a `%YAML` version below 1.2 is read as YAML 1.1.
    #[must_use]
    pub fn of(document: &Document<Span>) -> Self {
        let redefined = document
            .tags
            .iter()
            .any(|(handle, prefix)| handle == "!!" && prefix != CORE_TAG_PREFIX);
        Self {
            secondary: if redefined {
                SecondaryHandle::Redefined
            } else {
                SecondaryHandle::Core
            },
            declares_yaml_1_1: document.version.is_some_and(|version| version < (1, 2)),
        }
    }

    /// The YAML version a reader of the document's text may apply: 1.1 where
    /// the options say so for the file or the document declares it, else 1.2.
    ///
    /// Wider than the version the document was read with: a `%YAML 1.2`
    /// document in a file of version 1.1 is read as YAML 1.2, and a program
    /// that reads every file as YAML 1.1 still reads its text.  What the
    /// formatter writes has to keep its data for both.
    pub(super) const fn reader_version(self, options: &YamlFormatOptions) -> YamlVersion {
        if self.declares_yaml_1_1 {
            YamlVersion::V1_1
        } else {
            options.yaml_version
        }
    }
}

/// What the print functions of the formatter work from: the options, the
/// printed tree and its text, and what the document's directives say.  Every
/// level of a nested node gets a copy, so it holds references only.
#[derive(Debug, Clone, Copy)]
pub(super) struct Print<'a> {
    pub(super) options: &'a YamlFormatOptions,
    pub(super) tree: &'a Tree<'a>,
    pub(super) directives: Directives,
}

/// What the formatter knows of the tree it prints: the text of the document
/// its nodes were loaded from, the collections that hold a comment, and the
/// root whose properties stay in the text before it.  A
/// node that a caller changed after loading keeps the span of its old text,
/// so the text at a span is the node's written form only where the node is as
/// loaded.
#[derive(Debug)]
pub(super) struct Tree<'a> {
    pub(super) source: &'a str,
    pub(super) comment_holders: CommentHolders,
    /// The root, when the caller prints it without its properties and keeps
    /// them in the text before it.
    root_below_properties: Option<*const Node<Span>>,
    /// The nodes that can print at the start of a line, column 0: the root
    /// and, when it is a mapping, its keys.  The pointers are only compared.
    at_margin: HashSet<*const Node<Span>>,
}

impl<'a> Tree<'a> {
    /// The tree under `root`, loaded from `source`.
    pub(super) fn of(root: &Node<Span>, source: &'a str) -> Self {
        let keys = match root {
            Node::Mapping { entries, .. } => entries.as_slice(),
            Node::Scalar { .. } | Node::Sequence { .. } | Node::Alias { .. } => &[],
        };
        Self {
            source,
            comment_holders: CommentHolders::of(root),
            root_below_properties: None,
            at_margin: std::iter::once(root)
                .chain(keys.iter().map(|(key, _)| key))
                .map(ptr::from_ref)
                .collect(),
        }
    }

    /// The tree under `root`, whose properties the caller keeps in the text
    /// before the printed root.
    pub(super) fn below_properties(root: &Node<Span>, source: &'a str) -> Self {
        Self {
            root_below_properties: Some(ptr::from_ref(root)),
            ..Self::of(root, source)
        }
    }

    /// Whether properties stand in the text before `node`, which the printed
    /// node does not show.
    pub(super) fn stands_below_properties(&self, node: &Node<Span>) -> bool {
        self.root_below_properties == Some(ptr::from_ref(node))
    }

    /// Whether `node` can print at the start of a line, where a plain scalar
    /// that starts with `---` or `...` reads as a document marker: it is the
    /// printed root or a key of it.  The root of a subtree a code action prints
    /// counts too, wherever the action puts it.
    pub(super) fn may_start_a_line(&self, node: &Node<Span>) -> bool {
        self.at_margin.contains(&ptr::from_ref(node))
    }
}

impl Print<'_> {
    /// What `!!` stands for in the printed text.
    pub(super) const fn secondary(&self) -> SecondaryHandle {
        self.directives.secondary
    }

    /// The YAML version a reader of the printed text may apply: 1.1 where the
    /// options say so or the document declares it, else 1.2.  A choice that
    /// a YAML 1.1 reader would read as another value follows it.
    pub(super) const fn yaml_version(&self) -> YamlVersion {
        self.directives.reader_version(self.options)
    }
}

impl Default for YamlFormatOptions {
    fn default() -> Self {
        Self {
            print_width: 80,
            tab_width: 2,
            single_quote: false,
            preserve_quotes: false,
            format_remove_unneeded_quotes: false,
            format_remove_redundant_tags: false,
            bracket_spacing: true,
            yaml_version: YamlVersion::V1_2,
            format_enforce_block_style: false,
            format_remove_duplicate_keys: false,
            format_indent_sequences: true,
            line_ending: LineEnding::Lf,
            insert_final_newline: true,
            max_nesting_depth: DEFAULT_MAX_NESTING_DEPTH,
        }
    }
}

#[cfg(test)]
mod tests {
    use rlsp_yaml_parser::LoaderOptions;

    use super::*;

    // A1: format_enforce_block_style defaults to false.
    #[test]
    fn format_enforce_block_style_defaults_to_false() {
        assert!(!YamlFormatOptions::default().format_enforce_block_style);
    }

    #[test]
    fn default_max_nesting_depth_is_the_loader_default() {
        assert_eq!(
            YamlFormatOptions::default().max_nesting_depth,
            LoaderOptions::default().max_nesting_depth
        );
    }

    // A1: format_remove_duplicate_keys defaults to false.
    #[test]
    fn format_remove_duplicate_keys_defaults_to_false() {
        assert!(!YamlFormatOptions::default().format_remove_duplicate_keys);
    }
}
