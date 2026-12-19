// SPDX-License-Identifier: MIT

/// Intermediate representation node for the Wadler-Lindig pretty printer.
///
/// A `Doc` describes a document structure independent of rendering. The printer
/// decides whether to render `Group` nodes in flat mode (everything on one line)
/// or break mode (line breaks expanded) based on available width.
///
/// `Doc` is `#[non_exhaustive]`: a later version may add a kind of `Doc`
/// without a breaking release, so a `match` on it outside this crate
/// needs a wildcard arm.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Doc {
    /// Literal text content. Must not contain newlines.
    Text(String),
    /// Mandatory line break regardless of mode. Always breaks.
    HardLine,
    /// Soft break: space in flat mode, newline + current indent in break mode.
    Line,
    /// Increase indentation level for the child document.  A line that
    /// gets no text and no line suffix gets no indentation.
    Indent(Box<Self>),
    /// Flat/break decision boundary. The printer tries flat mode first; if the
    /// content, together with what follows it up to the next possible line
    /// break, does not fit within `print_width`, it switches to break mode.
    Group(Box<Self>),
    /// Sequential composition of multiple documents.
    Concat(Vec<Self>),
    /// Different content depending on mode: `flat` in flat mode, `break_` in
    /// break mode.
    FlatAlt {
        /// Document rendered when the enclosing group is in flat mode.
        flat: Box<Self>,
        /// Document rendered when the enclosing group is in break mode.
        break_: Box<Self>,
    },
    /// Text for the end of the current line. Must not contain newlines. The
    /// printer writes it just before the next line break it emits, or at the
    /// end of the output, after everything else on the line. It has no width:
    /// it does not count when the printer decides whether a group fits.
    LineSuffix(String),
    /// A head followed by one of two continuations, chosen by whether the head
    /// breaks.  The printer prints `head` flat, followed by `flat`, when the
    /// head together with `flat` and what follows up to the next possible line
    /// break fits within `print_width`; a flat head then holds no line break,
    /// since a `HardLine` never fits.  Otherwise it prints `head` in break
    /// mode, followed by `broken`.  Inside a group printed flat it is `head`
    /// followed by `flat`.
    HeadThen {
        /// The document whose fit decides the continuation.
        head: Box<Self>,
        /// The continuation after a head printed flat.
        flat: Box<Self>,
        /// The continuation after a head printed in break mode.
        broken: Box<Self>,
    },
}

/// Construct a `Doc::Text` node.
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{text, format, FormatOptions};
///
/// let doc = text("hello");
/// assert_eq!(format(&doc, &FormatOptions::default()), "hello");
/// ```
#[must_use]
pub fn text(s: impl Into<String>) -> Doc {
    Doc::Text(s.into())
}

/// Construct a `Doc::HardLine` node.
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{concat, hard_line, text, format, FormatOptions};
///
/// let doc = concat(vec![text("a"), hard_line(), text("b")]);
/// assert_eq!(format(&doc, &FormatOptions::default()), "a\nb");
/// ```
#[must_use]
pub const fn hard_line() -> Doc {
    Doc::HardLine
}

/// Construct a `Doc::Line` node (soft break).
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{concat, group, line, text, format, FormatOptions};
///
/// // In a group that fits, Line renders as a space.
/// let doc = group(concat(vec![text("a"), line(), text("b")]));
/// assert_eq!(format(&doc, &FormatOptions::default()), "a b");
/// ```
#[must_use]
pub const fn line() -> Doc {
    Doc::Line
}

/// Construct a `Doc::Indent` node.
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{concat, group, indent, line, text, format, FormatOptions};
///
/// let doc = group(concat(vec![
///     text("key:"),
///     indent(concat(vec![line(), text("value")])),
/// ]));
/// let opts = FormatOptions { print_width: 5, ..Default::default() };
/// assert_eq!(format(&doc, &opts), "key:\n  value");
/// ```
#[must_use]
pub fn indent(doc: Doc) -> Doc {
    Doc::Indent(Box::new(doc))
}

/// Construct a `Doc::Group` node.
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{concat, group, line, text, format, FormatOptions};
///
/// // Wide width: group stays flat.
/// let doc = group(concat(vec![text("a"), line(), text("b")]));
/// assert_eq!(format(&doc, &FormatOptions::default()), "a b");
///
/// // Narrow width: group breaks.
/// let opts = FormatOptions { print_width: 1, ..Default::default() };
/// assert_eq!(format(&doc, &opts), "a\nb");
/// ```
#[must_use]
pub fn group(doc: Doc) -> Doc {
    Doc::Group(Box::new(doc))
}

/// Construct a `Doc::Concat` node from a vector of documents.
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{concat, text, format, FormatOptions};
///
/// let doc = concat(vec![text("foo"), text("bar")]);
/// assert_eq!(format(&doc, &FormatOptions::default()), "foobar");
/// ```
#[must_use]
pub const fn concat(docs: Vec<Doc>) -> Doc {
    Doc::Concat(docs)
}

/// Construct a `Doc::FlatAlt` node.
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{flat_alt, group, text, format, FormatOptions};
///
/// // In a group that fits, the flat variant is used.
/// let doc = group(flat_alt(text("flat"), text("break")));
/// assert_eq!(format(&doc, &FormatOptions::default()), "flat");
/// ```
#[must_use]
pub fn flat_alt(flat: Doc, break_: Doc) -> Doc {
    Doc::FlatAlt {
        flat: Box::new(flat),
        break_: Box::new(break_),
    }
}

/// Construct a `Doc::LineSuffix` node: text for the end of the current line,
/// left out of the width.
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{concat, group, hard_line, line, line_suffix, text, format, FormatOptions};
///
/// // The suffix goes to the end of its line, after the text that follows it.
/// let doc = concat(vec![text("a"), line_suffix(" // note"), text(";"), hard_line(), text("b")]);
/// assert_eq!(format(&doc, &FormatOptions::default()), "a; // note\nb");
///
/// // It does not count toward the width: the group stays flat.
/// let doc = group(concat(vec![text("a"), line(), text("b"), line_suffix(" // a long note")]));
/// let opts = FormatOptions { print_width: 3, ..Default::default() };
/// assert_eq!(format(&doc, &opts), "a b // a long note");
/// ```
#[must_use]
pub fn line_suffix(s: impl Into<String>) -> Doc {
    Doc::LineSuffix(s.into())
}

/// Construct a `Doc::HeadThen` node: `head`, then `flat` when the head fits
/// flat and `broken` when it breaks.
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{concat, flat_alt, hard_line, head_then, indent, line, text, format, FormatOptions};
///
/// // A head that breaks gets a marker before it and its tail on a line of its own.
/// let head = concat(vec![
///     flat_alt(text(""), text("> ")),
///     text("("),
///     indent(concat(vec![line(), text("alpha"), line(), text("beta")])),
///     line(),
///     text(")"),
/// ]);
/// let doc = head_then(head, text(" = x"), concat(vec![hard_line(), text("= x")]));
///
/// assert_eq!(format(&doc, &FormatOptions::default()), "( alpha beta ) = x");
/// let narrow = FormatOptions { print_width: 10, ..Default::default() };
/// assert_eq!(format(&doc, &narrow), "> (\n  alpha\n  beta\n)\n= x");
/// ```
#[must_use]
pub fn head_then(head: Doc, flat: Doc, broken: Doc) -> Doc {
    Doc::HeadThen {
        head: Box::new(head),
        flat: Box::new(flat),
        broken: Box::new(broken),
    }
}

/// Intersperse `separator` between each element of `docs`.
///
/// Returns `Doc::Concat([])` if `docs` is empty.
///
/// # Panics
///
/// Does not panic — the `expect` is unreachable after the empty-list guard.
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{join, text, format, FormatOptions};
///
/// let sep = text(", ");
/// let items = vec![text("a"), text("b"), text("c")];
/// let doc = join(&sep, items);
/// assert_eq!(format(&doc, &FormatOptions::default()), "a, b, c");
/// ```
#[must_use]
pub fn join(separator: &Doc, docs: Vec<Doc>) -> Doc {
    if docs.is_empty() {
        return Doc::Concat(vec![]);
    }
    let mut iter = docs.into_iter();
    let Some(first) = iter.next() else {
        return Doc::Concat(vec![]);
    };
    let mut result = vec![first];
    for doc in iter {
        result.push(separator.clone());
        result.push(doc);
    }
    Doc::Concat(result)
}
