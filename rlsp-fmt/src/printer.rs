// SPDX-License-Identifier: MIT

use std::ops::Range;

use crate::FormatOptions;
use crate::ir::Doc;

/// Rendering mode for the printer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Flat,
    Break,
}

/// Work item: current indent level, mode, and document reference.
struct Work<'a> {
    indent: usize,
    mode: Mode,
    doc: &'a Doc,
}

/// Render a `Doc` to a `String` using the Wadler-Lindig algorithm.
///
/// The algorithm processes a work stack of `(indent, mode, doc)` triples.
/// `Group` nodes attempt flat mode by checking whether the line fits within
/// the remaining line width (`fits` lookahead): the group's content, and what
/// follows the group up to the next possible line break. If it doesn't fit,
/// the group switches to break mode. A `LineSuffix` is held back and written
/// before the next line break, or at the end of the output.
///
/// # Examples
///
/// ```
/// use rlsp_fmt::{concat, group, indent, line, text, format, FormatOptions};
///
/// let doc = group(concat(vec![
///     text("["),
///     indent(concat(vec![line(), text("a"), text(","), line(), text("b")])),
///     line(),
///     text("]"),
/// ]));
///
/// // Wide enough: rendered flat on one line.
/// let wide = format(&doc, &FormatOptions::default());
/// assert_eq!(wide, "[ a, b ]");
///
/// // Narrow: rendered across multiple lines.
/// let opts = FormatOptions { print_width: 5, ..Default::default() };
/// assert!(format(&doc, &opts).contains('\n'));
/// ```
#[must_use]
pub fn format(doc: &Doc, options: &FormatOptions) -> String {
    let mut output = String::new();
    let mut col: usize = 0; // current column position
    // The line suffixes of the current line, in the order they came.
    let mut suffixes: Vec<&str> = Vec::new();
    // Where the indentation written after the last line break starts and ends.
    // A line that gets nothing else loses it again (see `end_line`).
    let mut own_indent = 0..0;

    let mut stack: Vec<Work<'_>> = vec![Work {
        indent: 0,
        mode: Mode::Break,
        doc,
    }];

    while let Some(Work { indent, mode, doc }) = stack.pop() {
        match doc {
            Doc::Text(s) => {
                output.push_str(s);
                col += s.len();
            }
            Doc::LineSuffix(s) => suffixes.push(s),
            Doc::Line if mode == Mode::Flat => {
                output.push(' ');
                col += 1;
            }
            Doc::HardLine | Doc::Line => {
                for suffix in &suffixes {
                    output.push_str(suffix);
                }
                suffixes.clear();
                end_line(&mut output, &own_indent);
                output.push('\n');
                let start = output.len();
                push_indent(&mut output, indent, options);
                own_indent = start..output.len();
                col = indent_width(indent, options);
            }
            Doc::Indent(inner) => {
                stack.push(Work {
                    indent: indent + 1,
                    mode,
                    doc: inner,
                });
            }
            Doc::Concat(docs) => {
                // Push in reverse so the first element is processed first.
                for child in docs.iter().rev() {
                    stack.push(Work {
                        indent,
                        mode,
                        doc: child,
                    });
                }
            }
            Doc::Group(inner) => {
                // Try flat mode first; fall back to break if it doesn't fit.
                let effective_mode = if mode == Mode::Flat
                    || fits(inner, None, &stack, options.print_width.saturating_sub(col))
                {
                    Mode::Flat
                } else {
                    Mode::Break
                };
                stack.push(Work {
                    indent,
                    mode: effective_mode,
                    doc: inner,
                });
            }
            Doc::FlatAlt { flat, break_ } => {
                let chosen = match mode {
                    Mode::Flat => flat.as_ref(),
                    Mode::Break => break_.as_ref(),
                };
                stack.push(Work {
                    indent,
                    mode,
                    doc: chosen,
                });
            }
            Doc::HeadThen { head, flat, broken } => {
                let remaining = options.print_width.saturating_sub(col);
                let works = head_then_works(indent, mode, (head, flat, broken), &stack, remaining);
                stack.extend(works);
            }
        }
    }

    output.extend(suffixes);
    end_line(&mut output, &own_indent);
    output
}

/// The work items of a `HeadThen` met at `indent` in `mode`, in the order to
/// push them: the continuation, then the head, which prints first.  The head
/// is flat in a flat line, and when it fits with its flat continuation as the
/// next document and `stack` after it, in `remaining` columns; otherwise it
/// breaks and the broken continuation follows it.
fn head_then_works<'a>(
    indent: usize,
    mode: Mode,
    (head, flat, broken): (&'a Doc, &'a Doc, &'a Doc),
    stack: &[Work<'a>],
    remaining: usize,
) -> [Work<'a>; 2] {
    let after_flat_head = Work {
        indent,
        mode,
        doc: flat,
    };
    let head_mode = if mode == Mode::Flat || fits(head, Some(&after_flat_head), stack, remaining) {
        Mode::Flat
    } else {
        Mode::Break
    };
    let continuation = match head_mode {
        Mode::Flat => after_flat_head,
        Mode::Break => Work {
            indent,
            mode,
            doc: broken,
        },
    };
    [
        continuation,
        Work {
            indent,
            mode: head_mode,
            doc: head,
        },
    ]
}

/// End the current line of `out`: a line that holds nothing but the indentation
/// the printer wrote itself, at `own_indent`, becomes empty.  Text of spaces is
/// text and stays.
fn end_line(out: &mut String, own_indent: &Range<usize>) {
    if out.len() == own_indent.end {
        out.truncate(own_indent.start);
    }
}

/// Returns `true` if `doc`, rendered flat, and what follows it on its line fit
/// within `remaining` columns.
///
/// `next`, when given, is the document that directly follows `doc`, in the
/// mode it will be printed in; `rest` is the work stack: the documents that
/// follow after it, the next one last, each in the mode it will be printed in.
/// The lookahead reads them without changing the stack, up to the first place
/// where the line can end: a `HardLine`, or a `Line` in break mode.  It returns
/// `false` as soon as the content would exceed `remaining`, or when `doc`
/// itself holds a `HardLine` (which forces a break regardless of mode).  A
/// `LineSuffix` has no width.
fn fits(doc: &Doc, next: Option<&Work<'_>>, rest: &[Work<'_>], remaining: usize) -> bool {
    let mut remaining = remaining;
    let mut rest = next.into_iter().chain(rest.iter().rev());
    // The documents still to measure, the next one last.  `doc` is measured
    // first; each document of `rest` joins once those before it are measured.
    let mut pending: Vec<(Mode, &Doc)> = vec![(Mode::Flat, doc)];
    let mut in_rest = false;

    loop {
        let Some((mode, doc)) = pending.pop() else {
            let Some(next) = rest.next() else {
                return true;
            };
            in_rest = true;
            pending.push((next.mode, next.doc));
            continue;
        };
        let width = match doc {
            Doc::Text(s) => s.len(),
            Doc::LineSuffix(_) => 0,
            // The line can end here: what was measured is all of it.
            Doc::HardLine if in_rest => return true,
            Doc::Line if mode == Mode::Break => return true,
            // A hard line inside the group itself forces the break.
            Doc::HardLine => return false,
            // In flat mode, Line renders as a single space.
            Doc::Line => 1,
            Doc::Indent(inner) | Doc::Group(inner) => {
                pending.push((mode, inner));
                0
            }
            Doc::Concat(docs) => {
                pending.extend(docs.iter().rev().map(|child| (mode, child)));
                0
            }
            Doc::FlatAlt { flat, break_ } => {
                let chosen = match mode {
                    Mode::Flat => flat,
                    Mode::Break => break_,
                };
                pending.push((mode, chosen));
                0
            }
            // The head and the continuation that follows a flat head, each in
            // the mode of the measurement.
            Doc::HeadThen { head, flat, .. } => {
                pending.push((mode, flat));
                pending.push((mode, head));
                0
            }
        };
        let Some(left) = remaining.checked_sub(width) else {
            return false;
        };
        remaining = left;
    }
}

/// Write the indentation string for a given indent level to `out`.
fn push_indent(out: &mut String, indent: usize, options: &FormatOptions) {
    if options.use_tabs {
        for _ in 0..indent {
            out.push('\t');
        }
    } else {
        let spaces = indent * options.tab_width;
        for _ in 0..spaces {
            out.push(' ');
        }
    }
}

/// Return the column width of an indentation level.
const fn indent_width(indent: usize, options: &FormatOptions) -> usize {
    if options.use_tabs {
        // Tabs are visually ambiguous; count as 1 column each for fit checks.
        indent
    } else {
        indent * options.tab_width
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FormatOptions;
    use crate::ir::{
        concat, flat_alt, group, hard_line, head_then, indent, join, line, line_suffix, text,
    };

    fn opts(print_width: usize) -> FormatOptions {
        FormatOptions {
            print_width,
            ..Default::default()
        }
    }

    // Simple text renders as-is.
    #[test]
    fn simple_text() {
        let doc = text("hello");
        assert_eq!(format(&doc, &opts(80)), "hello");
    }

    // Group that fits on one line → flat mode (single line).
    #[test]
    fn group_fits_flat() {
        let doc = group(concat(vec![
            text("["),
            indent(concat(vec![
                line(),
                text("a"),
                text(","),
                line(),
                text("b"),
            ])),
            line(),
            text("]"),
        ]));
        let result = format(&doc, &opts(80));
        // In flat mode, Line → space
        assert_eq!(result, "[ a, b ]");
    }

    // Group that doesn't fit → break mode (multi-line).
    #[test]
    fn group_breaks_when_too_wide() {
        let doc = group(concat(vec![
            text("["),
            indent(concat(vec![
                line(),
                text("long_item_a"),
                text(","),
                line(),
                text("long_item_b"),
            ])),
            line(),
            text("]"),
        ]));
        let result = format(&doc, &opts(10));
        // In break mode, Line → newline + indent
        assert!(
            result.contains('\n'),
            "expected newline in result: {result:?}"
        );
    }

    // Nested groups: inner group that fits stays flat even when outer breaks.
    #[test]
    fn nested_groups_independent() {
        // The inner group ("a b" = 3 chars when flat) is placed on a new
        // indented line when the outer breaks. At width 5 the outer cannot fit
        // on one line ("prefix: a b" = 12 chars), so it breaks. The inner
        // group starts fresh at col=2 (indent), where 3 chars fit → flat.
        let inner = group(concat(vec![text("a"), line(), text("b")]));
        let outer = group(concat(vec![
            text("prefix:"),
            indent(concat(vec![line(), inner])),
        ]));
        // Wide: everything fits on one line.
        assert_eq!(format(&outer, &opts(80)), "prefix: a b");
        // Narrow: outer breaks, inner stays flat on the indented line.
        let result = format(&outer, &opts(5));
        assert!(result.contains('\n'), "expected outer to break: {result:?}");
        assert!(
            result.contains("a b"),
            "expected inner to stay flat: {result:?}"
        );
    }

    // Indent increases indentation in break mode.
    #[test]
    fn indent_increases_indentation() {
        let doc = group(concat(vec![
            text("key:"),
            indent(concat(vec![line(), text("value")])),
        ]));
        let result = format(&doc, &opts(5));
        // Should break and indent "value" by tab_width (default 2)
        assert_eq!(result, "key:\n  value");
    }

    // HardLine forces break even inside a flat group.
    #[test]
    fn hard_line_forces_break_in_flat() {
        let doc = group(concat(vec![text("a"), hard_line(), text("b")]));
        let result = format(&doc, &opts(80));
        assert_eq!(result, "a\nb");
    }

    // FlatAlt uses flat variant in flat mode and break variant in break mode.
    #[test]
    fn flat_alt_modes() {
        let doc_flat = group(flat_alt(text("flat"), text("break")));
        assert_eq!(format(&doc_flat, &opts(80)), "flat");

        // Force break by making the group too wide.
        let doc_break = group(concat(vec![
            text("very_long_prefix_that_will_not_fit_on_one_line"),
            flat_alt(text("_flat"), text("_break")),
        ]));
        let result = format(&doc_break, &opts(10));
        assert!(result.ends_with("_break"), "result: {result:?}");
    }

    // join() intersperse separator between items.
    #[test]
    fn join_intersperse() {
        let sep = text(", ");
        let items = vec![text("a"), text("b"), text("c")];
        let doc = join(&sep, items);
        assert_eq!(format(&doc, &opts(80)), "a, b, c");
    }

    // join() with empty list returns empty.
    #[test]
    fn join_empty() {
        let sep = text(", ");
        let doc = join(&sep, vec![]);
        assert_eq!(format(&doc, &opts(80)), "");
    }

    // use_tabs produces tab characters.
    #[test]
    fn use_tabs() {
        let doc = group(concat(vec![
            text("key:"),
            indent(concat(vec![line(), text("value")])),
        ]));
        let options = FormatOptions {
            print_width: 5,
            use_tabs: true,
            tab_width: 4,
        };
        let result = format(&doc, &options);
        assert_eq!(result, "key:\n\tvalue");
    }

    // Various print_width settings.
    #[test]
    fn print_width_controls_breaks() {
        let items = vec![text("item_one"), text("item_two"), text("item_three")];
        let sep = concat(vec![text(","), line()]);
        let doc = group(concat(vec![
            text("["),
            indent(concat(vec![line(), join(&sep, items)])),
            line(),
            text("]"),
        ]));

        // Wide enough to fit on one line.
        let wide = format(&doc, &opts(80));
        assert!(!wide.contains('\n'));

        // Narrow: must break.
        let narrow = format(&doc, &opts(10));
        assert!(narrow.contains('\n'));
    }

    // GAP-F1: Group(FlatAlt { flat: short_doc, expanded: long_doc }) where short_doc
    // fits — printer must choose flat mode and render the flat variant.
    #[test]
    fn group_flat_alt_short_fits_uses_flat_variant() {
        // "ok" (2 chars) fits in any reasonable width; long_doc is long enough to
        // guarantee break mode if the printer were to mis-choose.
        let short_doc = text("ok");
        let long_doc = text("this_is_a_very_long_expanded_form_that_would_not_fit");
        let doc = Doc::Group(Box::new(Doc::FlatAlt {
            flat: Box::new(short_doc),
            break_: Box::new(long_doc),
        }));
        let result = format(&doc, &opts(80));
        // Flat mode selected because "ok" fits; flat variant ("ok") must be rendered.
        assert_eq!(result, "ok");
    }

    // GAP-F2: indent_width with use_tabs=true returns the indent level itself (1 per
    // tab, not 1 * tab_width), because tabs are counted as 1 column for fit checks.
    #[test]
    fn indent_width_use_tabs_counts_tabs_as_one_column_each() {
        // With use_tabs=true, indent_width(3, options) must return 3 (not 3 * tab_width).
        // This prevents over-estimating available width when computing fits() with tabs.
        let options = FormatOptions {
            print_width: 80,
            tab_width: 4, // tab_stop is 4, but must NOT be multiplied
            use_tabs: true,
        };
        // indent_width(3, ...) → 3 (each tab = 1 column for width accounting)
        assert_eq!(indent_width(3, &options), 3);
    }

    // GAP-F3: format(Doc::Concat(vec![]), ...) returns an empty string.
    #[test]
    fn concat_empty_vec_renders_empty_string() {
        let doc = Doc::Concat(vec![]);
        let result = format(&doc, &opts(80));
        assert_eq!(result, "");
    }

    // ---- Line suffix ----

    #[test]
    fn line_suffix_prints_before_a_hard_line() {
        let doc = concat(vec![text("a"), line_suffix(" # c"), hard_line(), text("b")]);
        assert_eq!(format(&doc, &opts(80)), "a # c\nb");
    }

    #[test]
    fn line_suffix_prints_before_a_line_in_break_mode() {
        let doc = group(concat(vec![
            text("aaaa"),
            line_suffix(" # c"),
            line(),
            text("bbbb"),
        ]));
        assert_eq!(format(&doc, &opts(5)), "aaaa # c\nbbbb");
    }

    #[test]
    fn line_suffix_goes_behind_the_text_that_follows_on_its_line() {
        let doc = group(concat(vec![
            text("a"),
            line_suffix(" # c"),
            line(),
            text("b"),
            hard_line(),
            text("d"),
        ]));
        // The hard line breaks the group; the line in it then breaks too.
        assert_eq!(format(&doc, &opts(80)), "a # c\nb\nd");
        let flat = concat(vec![
            group(concat(vec![
                text("a"),
                line_suffix(" # c"),
                line(),
                text("b"),
            ])),
            text(","),
            hard_line(),
            text("d"),
        ]);
        assert_eq!(format(&flat, &opts(80)), "a b, # c\nd");
    }

    #[test]
    fn line_suffixes_of_one_line_keep_their_order() {
        let doc = concat(vec![
            line_suffix(" # 1"),
            text("a"),
            line_suffix(" # 2"),
            hard_line(),
            text("b"),
        ]);
        assert_eq!(format(&doc, &opts(80)), "a # 1 # 2\nb");
    }

    #[test]
    fn line_suffix_at_the_end_of_the_output_prints_once() {
        let doc = concat(vec![text("a"), line_suffix(" # c")]);
        assert_eq!(format(&doc, &opts(80)), "a # c");
    }

    #[test]
    fn line_suffix_prints_once_when_several_lines_follow() {
        let doc = concat(vec![
            text("a"),
            line_suffix(" # c"),
            hard_line(),
            text("b"),
            hard_line(),
            text("d"),
        ]);
        assert_eq!(format(&doc, &opts(80)), "a # c\nb\nd");
    }

    #[test]
    fn empty_line_keeps_no_indentation() {
        let doc = indent(concat(vec![
            hard_line(),
            text("a"),
            hard_line(),
            hard_line(),
            text("b"),
        ]));
        assert_eq!(format(&doc, &opts(80)), "\n  a\n\n  b");
    }

    #[test]
    fn text_of_spaces_alone_on_an_indented_line_stays() {
        let doc = indent(concat(vec![
            hard_line(),
            text("  "),
            hard_line(),
            text("b"),
        ]));
        assert_eq!(format(&doc, &opts(80)), "\n    \n  b");
    }

    #[test]
    fn spaces_at_the_end_of_a_text_stay() {
        let doc = indent(concat(vec![
            hard_line(),
            text("x  "),
            hard_line(),
            text("b"),
        ]));
        assert_eq!(format(&doc, &opts(80)), "\n  x  \n  b");
    }

    #[test]
    fn indented_line_with_only_a_line_suffix_keeps_its_indentation() {
        let doc = indent(concat(vec![
            hard_line(),
            line_suffix("# c"),
            hard_line(),
            text("b"),
        ]));
        assert_eq!(format(&doc, &opts(80)), "\n  # c\n  b");
    }

    #[test]
    fn last_line_with_only_a_line_suffix_keeps_its_indentation() {
        let doc = indent(concat(vec![hard_line(), line_suffix("# c")]));
        assert_eq!(format(&doc, &opts(80)), "\n  # c");
    }

    #[test]
    fn indentation_at_the_end_of_the_output_is_removed() {
        let doc = indent(concat(vec![hard_line(), text("a"), hard_line()]));
        assert_eq!(format(&doc, &opts(80)), "\n  a\n");
    }

    #[test]
    fn empty_line_keeps_no_tab_indentation() {
        let options = FormatOptions {
            use_tabs: true,
            ..opts(80)
        };
        let doc = indent(concat(vec![
            hard_line(),
            text("a"),
            hard_line(),
            hard_line(),
            text("b"),
        ]));
        assert_eq!(format(&doc, &options), "\n\ta\n\n\tb");
    }

    #[test]
    fn empty_text_on_an_indented_line_leaves_it_empty() {
        let doc = indent(concat(vec![hard_line(), text(""), hard_line(), text("b")]));
        assert_eq!(format(&doc, &opts(80)), "\n\n  b");
    }

    #[test]
    fn flat_line_keeps_its_space_before_a_line_break() {
        let doc = concat(vec![
            group(concat(vec![text("a"), line()])),
            hard_line(),
            text("b"),
        ]);
        assert_eq!(format(&doc, &opts(80)), "a \nb");
    }

    #[test]
    fn empty_line_suffix_changes_nothing() {
        let doc = concat(vec![text("a"), line_suffix(""), hard_line(), text("b")]);
        assert_eq!(format(&doc, &opts(80)), "a\nb");
    }

    #[test]
    fn line_suffix_does_not_count_toward_the_width() {
        let doc = concat(vec![
            group(concat(vec![text("aa"), line(), text("bb")])),
            line_suffix(" # a comment longer than the width"),
            hard_line(),
            text("d"),
        ]);
        assert_eq!(
            format(&doc, &opts(5)),
            "aa bb # a comment longer than the width\nd"
        );
    }

    // ---- The rest of the line counts ----

    /// `[` group `]` with the text `tail` behind the group, then a hard line.
    fn group_then(tail: &str) -> Doc {
        concat(vec![
            group(concat(vec![text("aa"), line(), text("bb")])),
            text(tail),
            hard_line(),
            text("d"),
        ])
    }

    #[test]
    fn group_stays_flat_when_the_text_behind_it_ends_at_the_width() {
        // `aa bb,` is 6 columns.
        assert_eq!(format(&group_then(","), &opts(6)), "aa bb,\nd");
    }

    #[test]
    fn group_breaks_when_the_text_behind_it_passes_the_width() {
        // The group alone fits 5 columns; the comma is the sixth.
        assert_eq!(format(&group_then(","), &opts(5)), "aa\nbb,\nd");
    }

    #[test]
    fn rest_of_the_line_ends_at_a_line_in_break_mode() {
        // The outer group is broken, so the line after the inner group can
        // end the line: what follows it does not count.
        let doc = group(concat(vec![
            group(concat(vec![text("aa"), line(), text("bb")])),
            line(),
            text("a text longer than the width"),
        ]));
        assert_eq!(
            format(&doc, &opts(5)),
            "aa bb\na text longer than the width"
        );
    }

    #[test]
    fn rest_of_the_line_ends_at_a_hard_line() {
        let doc = concat(vec![
            group(concat(vec![text("aa"), line(), text("bb")])),
            hard_line(),
            text("a text longer than the width"),
        ]);
        assert_eq!(
            format(&doc, &opts(5)),
            "aa bb\na text longer than the width"
        );
    }

    #[test]
    fn flat_alt_behind_a_group_counts_in_the_mode_it_prints_in() {
        // The rest is in break mode, so its `break_` side is measured.
        let behind = |break_: &str| {
            concat(vec![
                group(concat(vec![text("aa"), line(), text("bb")])),
                flat_alt(text("a flat side longer than the width"), text(break_)),
                hard_line(),
                text("d"),
            ])
        };
        assert_eq!(format(&behind(","), &opts(6)), "aa bb,\nd");
        assert_eq!(format(&behind(",,"), &opts(6)), "aa\nbb,,\nd");
    }

    #[test]
    fn group_behind_a_group_can_break_at_its_line() {
        // The second group is measured in break mode, the mode of the rest: its
        // line can end the line of the first group.
        let doc = concat(vec![
            group(concat(vec![text("aa"), line(), text("bb")])),
            group(concat(vec![
                text(","),
                line(),
                text("a text longer than the width"),
            ])),
        ]);
        assert_eq!(
            format(&doc, &opts(6)),
            "aa bb,\na text longer than the width"
        );
    }

    #[test]
    fn widest_print_width_keeps_every_group_flat() {
        let doc = concat(vec![
            group(concat(vec![text("aa"), line(), text("bb")])),
            text(","),
            group(concat(vec![line(), text("cc")])),
        ]);
        assert_eq!(format(&doc, &opts(usize::MAX)), "aa bb, cc");
    }

    /// `(a b)` with a `> ` before it when it breaks, followed by ` = x` after a
    /// flat head and by `= x` on a line of its own after a broken one.
    fn marked_head_then(tail: Doc) -> Doc {
        let head = concat(vec![
            flat_alt(text(""), text("> ")),
            text("("),
            indent(concat(vec![line(), text("a"), line(), text("b")])),
            line(),
            text(")"),
        ]);
        head_then(head, tail, concat(vec![hard_line(), text("= x")]))
    }

    #[test]
    fn head_that_fits_with_its_flat_continuation_prints_flat() {
        let doc = marked_head_then(text(" = x"));
        assert_eq!(format(&doc, &opts(11)), "( a b ) = x");
    }

    #[test]
    fn head_that_does_not_fit_breaks_and_takes_the_broken_continuation() {
        let doc = marked_head_then(text(" = x"));
        assert_eq!(format(&doc, &opts(10)), "> (\n  a\n  b\n)\n= x");
    }

    #[test]
    fn flat_continuation_counts_up_to_its_first_possible_line_end() {
        // ` = x` counts, the text after the line break of the continuation
        // does not.
        let tail = concat(vec![
            text(" = x"),
            indent(concat(vec![line(), text("a text longer than the width")])),
        ]);
        assert_eq!(
            format(&marked_head_then(tail.clone()), &opts(11)),
            "( a b ) = x\n  a text longer than the width"
        );
        assert_eq!(
            format(&marked_head_then(tail), &opts(10)),
            "> (\n  a\n  b\n)\n= x"
        );
    }

    #[test]
    fn head_with_a_hard_line_breaks_at_any_width() {
        let doc = head_then(
            concat(vec![text("a"), hard_line(), text("b")]),
            text(" flat"),
            text(" broken"),
        );
        assert_eq!(format(&doc, &opts(usize::MAX)), "a\nb broken");
    }

    #[test]
    fn head_then_inside_a_flat_group_prints_its_head_and_flat_continuation() {
        let doc = group(concat(vec![
            text("["),
            marked_head_then(text(" = x")),
            text("]"),
        ]));
        assert_eq!(format(&doc, &opts(80)), "[( a b ) = x]");
    }

    #[test]
    fn head_then_after_a_group_counts_toward_the_groups_line() {
        // The group before it is measured with the head, in the mode of the
        // rest: the head's lines can end the line, so `a ,` and `> (` fit in
        // six columns and not in five.
        let doc = concat(vec![
            group(concat(vec![text("a"), line(), text(",")])),
            marked_head_then(text(" = x")),
        ]);
        assert_eq!(format(&doc, &opts(6)), "a ,> (\n  a\n  b\n)\n= x");
        assert_eq!(format(&doc, &opts(5)), "a\n,> (\n  a\n  b\n)\n= x");
        // In the widest line the group and the head both stay flat.
        assert_eq!(format(&doc, &opts(80)), "a ,( a b ) = x");
    }

    #[test]
    fn head_then_past_the_width_breaks() {
        let doc = concat(vec![text("0123456789"), marked_head_then(text(" = x"))]);
        assert_eq!(format(&doc, &opts(5)), "0123456789> (\n  a\n  b\n)\n= x");
    }

    #[test]
    fn documents_after_a_head_then_print_once_and_in_order() {
        let doc = concat(vec![
            marked_head_then(text(" = x")),
            text(";"),
            hard_line(),
            text("next"),
        ]);
        assert_eq!(format(&doc, &opts(12)), "( a b ) = x;\nnext");
        assert_eq!(format(&doc, &opts(11)), "> (\n  a\n  b\n)\n= x;\nnext");
    }
}
