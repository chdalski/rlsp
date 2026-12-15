// SPDX-License-Identifier: MIT
//
// A byte order mark belongs to the document prefix, not to the line it stands
// on (YAML 1.2.2 [202] `l-document-prefix`, [3] `c-byte-order-mark`), and the
// indentation of a line is its leading spaces ([63] `s-indent`).  So a line
// that starts with a BOM keeps the indentation it has without the BOM.
//
// `compare` states that as a test: the events, the error and the loaded tree of
// `prefix + BOM + x` are those of `prefix + x`, with every position at or after
// the BOM moved by its three bytes, and the column of an error on the BOM's
// line one higher, because an error's column counts the BOM.  The comparison
// has two exemptions, both
// compared for equality and not skipped: `StreamStart`, and an implicit
// `DocumentStart` at the start of the BOM's line, keep the span they have
// without the BOM, because they stand before the BOM.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use rlsp_yaml_parser::loader::LoadError;
use rlsp_yaml_parser::{Error, Event, Node, Pos, Span, load, parse_events};
use rstest::rstest;

use super::load_cases_from_file;
use super::position_support::position_at;

const BOM: char = '\u{FEFF}';
const BOM_LEN: usize = 3;

/// The events of `input` with their spans, then the error that ended them.
fn collect(input: &str) -> (Vec<(Event<'_>, Span)>, Option<Error>) {
    let mut events = Vec::new();
    for item in parse_events(input) {
        match item {
            Ok(event) => events.push(event),
            Err(error) => return (events, Some(error)),
        }
    }
    (events, None)
}

/// The event without the positions of its anchor and tag, and those positions.
fn without_locs<'a>(event: &Event<'a>) -> (Event<'a>, [Option<Span>; 2]) {
    let mut event = event.clone();
    let (Event::Scalar { meta, .. }
    | Event::SequenceStart { meta, .. }
    | Event::MappingStart { meta, .. }) = &mut event
    else {
        return (event, [None, None]);
    };
    let locs = meta
        .as_deref_mut()
        .map_or([None, None], |m| [m.anchor_loc.take(), m.tag_loc.take()]);
    (event, locs)
}

/// The loaded documents of `input` as text, without spans: root, comments and
/// the flags of every document.
fn render_load(input: &str) -> Result<String, LoadError> {
    fn node(out: &mut String, n: &Node<Span>) {
        match n {
            Node::Scalar {
                value, style, tag, ..
            } => {
                let _ = write!(out, "(scalar {value:?} {style:?} {tag:?}");
            }
            Node::Mapping {
                entries,
                style,
                tag,
                ..
            } => {
                let _ = write!(out, "(mapping {style:?} {tag:?}");
                for (key, value) in entries {
                    node(out, key);
                    node(out, value);
                }
            }
            Node::Sequence {
                items, style, tag, ..
            } => {
                let _ = write!(out, "(sequence {style:?} {tag:?}");
                for item in items {
                    node(out, item);
                }
            }
            Node::Alias {
                name,
                leading_comments,
                trailing_comment,
                ..
            } => {
                let _ = write!(
                    out,
                    "(alias {name} {leading_comments:?} {trailing_comment:?}"
                );
                out.push(')');
                return;
            }
        }
        let _ = write!(
            out,
            " anchor={:?} leading={:?} trailing={:?})",
            n.anchor(),
            n.leading_comments(),
            n.trailing_comment()
        );
    }
    let mut out = String::new();
    for doc in load(input)? {
        let _ = write!(
            out,
            "[doc {:?} {:?} {:?} {:?} {:?} {:?} {} {} ",
            doc.version,
            doc.tags,
            doc.prefix_comments,
            doc.comments,
            doc.end_comments,
            doc.after_end_comments,
            doc.explicit_start,
            doc.explicit_end
        );
        node(&mut out, &doc.root);
        out.push_str("]\n");
    }
    Ok(out)
}

/// Where `prefix + BOM + x` differs from `prefix + x`, or `None`.
///
/// `prefix` is a valid document prefix ending in a line break (or empty), so
/// the BOM stands at the start of a line at byte `prefix.len()`.
fn compare(prefix: &str, x: &str) -> Option<String> {
    assert!(!x.starts_with(BOM), "x must not start with a BOM: {x:?}");
    let plain = format!("{prefix}{x}");
    let marked = format!("{prefix}{BOM}{x}");
    let bom_at = prefix.len();
    let moved = |plain_at: usize| {
        if plain_at < bom_at {
            plain_at
        } else {
            plain_at + BOM_LEN
        }
    };
    // Where an error at `at` without the BOM stands with it: its byte offset
    // moved, the same line, and one column more on the BOM's line.
    let (_, bom_line, _) = position_at(&plain, bom_at);
    let moved_pos = |at: Pos| {
        let on_the_bom_line = at.line == bom_line && at.byte_offset >= bom_at;
        (
            moved(at.byte_offset),
            at.line,
            at.column + usize::from(on_the_bom_line),
        )
    };
    let (plain_events, plain_error) = collect(&plain);
    let (marked_events, marked_error) = collect(&marked);

    if plain_events.len() != marked_events.len() {
        return Some(format!(
            "{} events without the BOM, {} with it",
            plain_events.len(),
            marked_events.len()
        ));
    }
    for (i, ((plain_event, plain_span), (marked_event, marked_span))) in
        plain_events.iter().zip(&marked_events).enumerate()
    {
        let (plain_bare, plain_locs) = without_locs(plain_event);
        let (marked_bare, marked_locs) = without_locs(marked_event);
        if plain_bare != marked_bare {
            return Some(format!(
                "event {i}: {plain_event:?} without the BOM, {marked_event:?} with it"
            ));
        }
        for (plain_loc, marked_loc) in plain_locs.iter().zip(&marked_locs) {
            let expected = plain_loc.map(|l| (moved(l.start as usize), moved(l.end as usize)));
            let got = marked_loc.map(|l| (l.start as usize, l.end as usize));
            if got != expected {
                return Some(format!(
                    "event {i} {plain_event:?}: anchor or tag at {got:?} with the BOM, {expected:?} expected"
                ));
            }
        }
        let (start, end) = (plain_span.start as usize, plain_span.end as usize);
        let stays = matches!(plain_event, Event::StreamStart)
            || matches!(
                plain_event,
                Event::DocumentStart {
                    explicit: false,
                    ..
                }
            ) && (start, end) == (bom_at, bom_at);
        let expected = if stays {
            (start, end)
        } else {
            (moved(start), moved(end))
        };
        let got = (marked_span.start as usize, marked_span.end as usize);
        if got != expected {
            return Some(format!(
                "event {i} {plain_event:?}: span {got:?} with the BOM, {expected:?} expected"
            ));
        }
    }
    match (&plain_error, &marked_error) {
        (None, None) => {}
        (Some(a), Some(b)) => {
            if (&a.message, &a.kind) != (&b.message, &b.kind)
                || (b.pos.byte_offset, b.pos.line, b.pos.column) != moved_pos(a.pos)
            {
                return Some(format!("error {a:?} without the BOM, {b:?} with it"));
            }
        }
        (a, b) => return Some(format!("error {a:?} without the BOM, {b:?} with it")),
    }

    let (plain_load, marked_load) = (render_load(&plain), render_load(&marked));
    match (&plain_load, &marked_load) {
        (Ok(a), Ok(b)) if a == b => None,
        (
            Err(LoadError::Parse {
                pos: a,
                message: am,
                kind: ak,
                ..
            }),
            Err(LoadError::Parse {
                pos: b,
                message: bm,
                kind: bk,
                ..
            }),
        ) if (am, ak) == (bm, bk) && (b.byte_offset, b.line, b.column) == moved_pos(*a) => None,
        (a, b) => Some(format!("load: {a:?} without the BOM, {b:?} with it")),
    }
}

// ---- The table --------------------------------------------------------------

/// Inputs without a BOM that start with an indented line, or a line a BOM
/// could change.
const TABLE: &[&str] = &[
    "  a: 1\n  b: 2\n",
    "  - a: 1\n    b: 2\n",
    "  - a\n  - b\n",
    "  - \"k\": v\n  c: d\n",
    "  - \"k\": v\n    c: d\n",
    "  \"k\": v\n  c: d\n",
    "  a:\n  b: 1\n",
    "  a: 1\nb: 2\n",
    "  a: |\n  x\n",
    "  a: |\n   x\n  b: 1\n",
    "  a: >\n   x\n   y\n  b: 1\n",
    "  a: [x,\n  y]\n",
    "  ? a\n  : b\n",
    "  ? |\n   x\n  : v\n",
    "  # c\n  a: 1\n",
    " \ta: 1\n",
    "\t  a: 1\n",
    "a: 1\n",
    "  a: 1\r\n  b: 2\r\n",
    "  a: 1\r  b: 2\r",
    "  a: \"x\n  y\"\n",
    "  a: 'x\n  y'\n",
    "  a: x\n  y\n",
    "  [a,\n   b]\n",
    "  {a: 1,\n   b: 2}\n",
    "  &x a: 1\n  b: *x\n",
    "  !!str a: 1\n  b: 2\n",
    "  - - a\n    - b\n  - c\n",
    "  é: 1\n  ü: 2\n",
    "  a: @x\n",
    "  - a: b: c\n",
    "  a: 1\n...\n  b: 2\n",
    "  a: 1\n   b: 2\n",
    "  \n  a: 1\n  b: 2\n",
    "\n  a: 1\n  b: 2\n",
    "  \n",
    "  ",
    "%YAML 1.2\n---\n  a: 1\n  b: 2\n",
    "---\n  a: 1\n  b: 2\n",
    "--- a\n",
    "---\n",
];

/// Document prefixes the table inputs follow: none, and a finished document
/// with the blank, comment and BOM-only lines [211] allows between documents.
const PREFIXES: &[&str] = &[
    "",
    "a\n...\n",
    "a\n...\n# c\n",
    "a\n...\n\n",
    "a\n...\n\u{FEFF}\n",
    "a\n...\n  \n",
];

#[test]
fn a_bom_before_a_line_leaves_events_error_and_values_as_without_it() {
    let mut differing = Vec::new();
    for prefix in PREFIXES {
        for x in TABLE {
            if let Some(why) = compare(prefix, x) {
                differing.push(format!("{prefix:?} + {x:?}: {why}"));
            }
        }
    }
    assert!(differing.is_empty(), "{}", differing.join("\n"));
}

#[test]
fn a_bom_in_each_of_two_documents_leaves_both_as_without_it() {
    for (plain, marked) in [
        (
            "  a: 1\n  b: 2\n...\n  c: 3\n  d: 4\n",
            "\u{FEFF}  a: 1\n  b: 2\n...\n\u{FEFF}  c: 3\n  d: 4\n",
        ),
        (
            "  - x\n  - y\n...\n  - z\n  - w\n",
            "\u{FEFF}  - x\n  - y\n...\n\u{FEFF}  - z\n  - w\n",
        ),
    ] {
        assert_eq!(
            render_load(plain).unwrap(),
            render_load(marked).unwrap(),
            "{marked:?}"
        );
    }
}

// ---- The suite --------------------------------------------------------------

#[rstest]
#[timeout(Duration::from_secs(60))]
pub fn a_bom_before_a_suite_input_leaves_it_as_without_the_bom(
    #[files("../tests/yaml-test-suite/src/*.yaml")] path: PathBuf,
) {
    let mut differing = Vec::new();
    for case in load_cases_from_file(&path)
        .iter()
        .filter(|case| !case.yaml.starts_with(BOM))
    {
        for prefix in ["", "a\n...\n"] {
            if let Some(why) = compare(prefix, &case.yaml) {
                differing.push(format!(
                    "{}[{}] {} {prefix:?}: {:?}: {why}",
                    case.file, case.index, case.name, case.yaml
                ));
            }
        }
    }
    assert!(differing.is_empty(), "{}", differing.join("\n"));
}
