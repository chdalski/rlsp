// SPDX-License-Identifier: MIT
//
// Security and robustness stress tests — adversarial and pathological input
// that exercises security limits, panic safety, and completion guarantees.

#![expect(clippy::unwrap_used, missing_docs, reason = "test code")]

mod error_offset_support;
mod error_position_support;
mod position_support;
mod support;
mod tree_support;

use std::fmt::Write;
use std::time::{Duration, Instant};

use rstest::rstest;

use rlsp_yaml_parser::encoding::decode;
use rlsp_yaml_parser::loader::{LoadError, LoaderBuilder};
use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{ErrorKind, Event, LineIndex, Pos, Span};
use rlsp_yaml_parser::{load, parse_events};

// ===========================================================================
// Group A: Security limits — alias expansion
// ===========================================================================

#[test]
fn alias_bomb_triggers_expansion_limit() {
    // "Billion laughs" pattern with 3 levels of 10x fan-out.
    // Theoretical expansion: 10 * 10 * 10 = 1000 nodes.
    // Limit set to 500 so it triggers before full expansion.
    let input = "\
a: &a x
b: &b [*a, *a, *a, *a, *a, *a, *a, *a, *a, *a]
c: &c [*b, *b, *b, *b, *b, *b, *b, *b, *b, *b]
d: &d [*c, *c, *c, *c, *c, *c, *c, *c, *c, *c]
";
    let result = LoaderBuilder::new()
        .resolved()
        .max_expanded_nodes(500)
        .build()
        .load(input);
    assert!(
        matches!(
            result,
            Err(LoadError::AliasExpansionLimitExceeded { limit: 500, .. })
        ),
        "expected AliasExpansionLimitExceeded, got: {result:?}"
    );
}

#[test]
fn alias_bomb_lossless_mode_no_expansion() {
    // Same input as the alias bomb, but lossless mode never expands aliases.
    let input = "\
a: &a x
b: &b [*a, *a, *a, *a, *a, *a, *a, *a, *a, *a]
c: &c [*b, *b, *b, *b, *b, *b, *b, *b, *b, *b]
d: &d [*c, *c, *c, *c, *c, *c, *c, *c, *c, *c]
";
    let result = load(input);
    assert!(
        result.is_ok(),
        "lossless mode should not trigger expansion limit: {result:?}"
    );
}

/// The outcome of a load as one word: the documents' shape, or the name of
/// the error with the anchor name and byte offset it carries.
fn alias_outcome(result: Result<Vec<rlsp_yaml_parser::Document<Span>>, LoadError>) -> String {
    match result {
        Ok(docs) => docs
            .iter()
            .map(|doc| shape(&doc.root))
            .collect::<Vec<_>>()
            .join(" | "),
        Err(LoadError::CircularAlias { name, pos }) => {
            format!("CircularAlias({name}@{})", pos.byte_offset)
        }
        Err(LoadError::UndefinedAlias { name, pos }) => {
            format!("UndefinedAlias({name}@{})", pos.byte_offset)
        }
        Err(LoadError::AnchorCountLimitExceeded { limit, pos }) => {
            format!("AnchorCountLimitExceeded({limit}@{})", pos.byte_offset)
        }
        Err(LoadError::AliasExpansionLimitExceeded { limit, pos }) => {
            format!("AliasExpansionLimitExceeded({limit}@{})", pos.byte_offset)
        }
        Err(other) => format!("{other:?}"),
    }
}

/// A node as text: a scalar's value, `*name` for an alias node, `[..]` and
/// `{k: v}` for the collections.
fn shape(node: &Node<Span>) -> String {
    match node {
        Node::Scalar { value, .. } => value.clone(),
        Node::Alias { name, .. } => format!("*{name}"),
        Node::Sequence { items, .. } => {
            format!(
                "[{}]",
                items.iter().map(shape).collect::<Vec<_>>().join(", ")
            )
        }
        Node::Mapping { entries, .. } => format!(
            "{{{}}}",
            entries
                .iter()
                .map(|(key, value)| format!("{}: {}", shape(key), shape(value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// An alias inside the node its anchor names cannot be expanded: the tree
/// would hold the node inside itself.  Resolved mode reports the alias, with
/// its name and position (`docs/conformance/design-decisions.md`, the entry on
/// §3.2.1).
#[rstest]
#[case::in_a_sequence("&a [*a]\n", "CircularAlias(a@4)")]
#[case::in_a_mapping_value("&a {k: *a}\n", "CircularAlias(a@7)")]
#[case::in_a_mapping_key("&a {*a : v}\n", "CircularAlias(a@4)")]
#[case::in_a_block_mapping("a: &a\n  b: *a\n", "CircularAlias(a@11)")]
#[case::levels_below_the_anchor("&a [[[*a]]]\n", "CircularAlias(a@6)")]
#[case::below_a_node_with_another_anchor("&a [&b [*a]]\n", "CircularAlias(a@8)")]
#[case::after_an_earlier_node_of_the_name("- &a x\n- &a [*a]\n", "CircularAlias(a@13)")]
#[case::before_a_later_alias_of_the_name("- &a x\n- &a {k: *a}\n- *a\n", "CircularAlias(a@16)")]
#[case::in_the_second_of_two_nodes_that_name_each_other(
    "- &a x\n- &b\n  - *a\n  - *b\n",
    "CircularAlias(b@23)"
)]
fn an_alias_inside_its_own_node_is_a_circular_alias_in_resolved_mode(
    #[case] input: &str,
    #[case] expected: &str,
) {
    let result = LoaderBuilder::new().resolved().build().load(input);

    assert_eq!(alias_outcome(result), expected);
}

/// The cycle is found before anything is copied or counted, so no limit
/// answers in its place.
#[test]
fn a_circular_alias_is_reported_before_the_expansion_counts() {
    let result = LoaderBuilder::new()
        .resolved()
        .max_expanded_nodes(0)
        .build()
        .load("&a [*a]\n");

    assert_eq!(alias_outcome(result), "CircularAlias(a@4)");
}

/// YAML 1.2.2 §7.1 and §3.2.2.2: an alias refers to the node that has its
/// anchor and started most recently before it.
#[rstest]
#[case::a_node_inside_the_node_of_the_same_name("[&a [&a x], *a]\n", "[[x], x]")]
#[case::the_same_in_block_style("- &a [&a x]\n- *a\n", "[[x], x]")]
#[case::an_alias_after_the_inner_node_and_inside_the_outer("- &a [&a x, *a]\n", "[[x, x]]")]
#[case::a_scalar_that_takes_the_name_again("- &a 1\n- &a 2\n- *a\n", "[1, 2, 2]")]
#[case::a_collection_that_takes_the_name_again("- &a [x]\n- &a [y]\n- *a\n", "[[x], [y], [y]]")]
#[case::a_complete_node_inside_an_open_one("&a [&b [x], *b]\n", "[[x], [x]]")]
#[case::a_complete_collection("- &a [x]\n- *a\n", "[[x], [x]]")]
fn an_alias_expands_to_the_node_that_started_most_recently(
    #[case] input: &str,
    #[case] expected: &str,
) {
    let result = LoaderBuilder::new().resolved().build().load(input);

    assert_eq!(alias_outcome(result), expected);
}

/// An alias with no node of its name before it stays an undefined alias; a
/// name does not reach into the next document.
#[rstest]
#[case::no_anchor_at_all("*a\n", "UndefinedAlias(a@0)")]
#[case::the_anchor_comes_later("- *a\n- &a x\n", "UndefinedAlias(a@2)")]
#[case::the_anchor_starts_later_in_another_node(
    "a: &a\n  ref: *b\nb: &b\n  ref: *a\n",
    "UndefinedAlias(b@13)"
)]
#[case::the_anchor_stands_in_the_document_before("&a [x]\n---\n*a\n", "UndefinedAlias(a@11)")]
fn an_alias_without_a_node_before_it_is_undefined_in_resolved_mode(
    #[case] input: &str,
    #[case] expected: &str,
) {
    let result = LoaderBuilder::new().resolved().build().load(input);

    assert_eq!(alias_outcome(result), expected);
}

/// Lossless mode keeps every alias as a node, the one inside its own node
/// included.
#[rstest]
#[case::in_a_sequence("&a [*a]\n", "[*a]")]
#[case::in_a_mapping("&a {k: *a}\n", "{k: *a}")]
#[case::after_an_earlier_node_of_the_name("- &a x\n- &a [*a]\n", "[x, [*a]]")]
fn lossless_mode_keeps_an_alias_inside_its_own_node(#[case] input: &str, #[case] expected: &str) {
    assert_eq!(alias_outcome(load(input)), expected);
}

/// An anchor name counts toward `max_anchors` once, when the first node of it
/// completes: a collection counts like a scalar, and a name that is taken
/// again, also inside its own node, does not count twice.
#[rstest]
#[case::a_collection_counts("&a [ x ]\n", 0, "AnchorCountLimitExceeded(0@0)")]
#[case::a_second_name_after_a_collection("- &a [x]\n- &b y\n", 1, "AnchorCountLimitExceeded(1@11)")]
#[case::a_name_taken_again("- &a [x]\n- &a [y]\n- &a z\n", 1, "[[x], [y], z]")]
#[case::a_name_taken_again_inside_its_node("&a [&a x]\n", 1, "[x]")]
fn an_anchor_name_counts_once_at_its_first_complete_node(
    #[case] input: &str,
    #[case] anchors: usize,
    #[case] expected: &str,
    #[values(Mode::Lossless, Mode::Resolved)] mode: Mode,
) {
    let result = mode.builder().max_anchors(anchors).build().load(input);

    assert_eq!(alias_outcome(result), expected);
}

/// Names taken again inside open nodes do not hide an expansion from its
/// limit.
#[test]
fn an_alias_bomb_of_names_taken_again_inside_open_nodes_hits_the_expansion_limit() {
    let input = "- &a [&a [&a [x, x], *a, *a], *a, *a]\n- [*a, *a, *a, *a]\n";

    let result = LoaderBuilder::new()
        .resolved()
        .max_expanded_nodes(20)
        .build()
        .load(input);

    assert!(
        matches!(
            result,
            Err(LoadError::AliasExpansionLimitExceeded { limit: 20, .. })
        ),
        "{result:?}"
    );
}

// ===========================================================================
// Group B: Security limits — anchor count
// ===========================================================================

#[test]
fn anchor_count_limit_triggers_at_configured_threshold() {
    let mut input = String::new();
    for i in 0..11 {
        writeln!(input, "- &a{i} x").unwrap();
    }
    let result = LoaderBuilder::new().max_anchors(10).build().load(&input);
    assert!(
        matches!(
            result,
            Err(LoadError::AnchorCountLimitExceeded { limit: 10, .. })
        ),
        "expected AnchorCountLimitExceeded, got: {result:?}"
    );
}

#[test]
fn default_anchor_limit_allows_large_anchor_count() {
    let mut input = String::new();
    for i in 0..1000 {
        writeln!(input, "- &a{i} x").unwrap();
    }
    let result = load(&input);
    assert!(
        result.is_ok(),
        "1000 anchors should be well below default 10,000 limit: {result:?}"
    );
}

// ===========================================================================
// Group C: Security limits — nesting depth
// ===========================================================================

#[test]
fn nesting_depth_limit_triggers_at_configured_threshold() {
    // 6-level deep mapping with max_nesting_depth(5).
    let input = "a:\n  b:\n    c:\n      d:\n        e:\n          f: leaf\n";
    let result = LoaderBuilder::new()
        .max_nesting_depth(5)
        .build()
        .load(input);
    assert!(
        matches!(
            result,
            Err(LoadError::NestingDepthLimitExceeded { limit: 5, .. })
        ),
        "expected NestingDepthLimitExceeded, got: {result:?}"
    );
}

fn build_nested_mapping(depth: usize) -> String {
    // Build a depth-level nested mapping iteratively.
    // Each level adds "kN:\n" with increasing indentation, ending with "leaf\n".
    let mut input = String::new();
    for i in 0..depth {
        let indent = "  ".repeat(i);
        writeln!(input, "{indent}k{i}:").unwrap();
    }
    let indent = "  ".repeat(depth);
    writeln!(input, "{indent}leaf").unwrap();
    input
}

#[test]
fn nesting_depth_within_limit_succeeds() {
    // The check is `depth > limit`, so depth == limit should succeed.
    // Use a smaller limit to keep the test fast.
    let result = LoaderBuilder::new()
        .max_nesting_depth(100)
        .build()
        .load(&build_nested_mapping(100));
    assert!(
        result.is_ok(),
        "depth at limit (100) should succeed: {result:?}"
    );
}

#[test]
fn nesting_depth_one_over_limit_is_rejected() {
    // One over the configured limit.
    let result = LoaderBuilder::new()
        .max_nesting_depth(100)
        .build()
        .load(&build_nested_mapping(101));
    assert!(
        matches!(
            result,
            Err(LoadError::NestingDepthLimitExceeded { limit: 100, .. })
        ),
        "expected NestingDepthLimitExceeded, got: {result:?}"
    );
}

// The loader recurses once per level of nesting, so these tests run it on a
// thread with the 2 MiB stack of a test thread in a debug build, the build with
// the largest frames, at the deepest nesting the loader accepts.  An overflow
// aborts the whole test binary.

const TWO_MIB: usize = 2 * 1024 * 1024;
const SIXTEEN_MIB: usize = 16 * 1024 * 1024;

/// Runs `f` on a thread with a fixed stack size, so the stack budget does not
/// depend on the test runner's thread or `RUST_MIN_STACK`.
fn on_stack<T: Send + 'static>(bytes: usize, f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(bytes)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap()
}

#[derive(Debug, Clone, Copy)]
enum Mode {
    Lossless,
    Resolved,
}

impl Mode {
    fn builder(self) -> LoaderBuilder {
        match self {
            Self::Lossless => LoaderBuilder::new().lossless(),
            Self::Resolved => LoaderBuilder::new().resolved(),
        }
    }
}

/// Input that nests `levels` collections of one kind around the scalar `leaf`.
#[derive(Debug, Clone, Copy)]
enum Nesting {
    BlockMappings,
    BlockSequences,
    FlowMappings,
    FlowSequences,
}

impl Nesting {
    fn input(self, levels: usize) -> String {
        match self {
            Self::BlockMappings => build_nested_mapping(levels),
            Self::BlockSequences => format!("{}leaf\n", "- ".repeat(levels)),
            Self::FlowMappings => format!("{}leaf{}\n", "{a: ".repeat(levels), "}".repeat(levels)),
            Self::FlowSequences => format!("{}leaf{}\n", "[".repeat(levels), "]".repeat(levels)),
        }
    }

    /// Where the collection that nests one level deeper than the limit starts.
    fn start_of_level(self, level: usize) -> (usize, usize, usize) {
        let before = level - 1;
        match self {
            // (byte offset, line, column)
            Self::BlockMappings => {
                // Line `n` holds `2 * (n - 1)` spaces and `k<n - 1>:`.
                let offset: usize = (0..before).map(|i| 2 * i + format!("k{i}:\n").len()).sum();
                (offset + 2 * before, level, 2 * before)
            }
            Self::BlockSequences => (2 * before, 1, 2 * before),
            Self::FlowMappings => (4 * before, 1, 4 * before),
            Self::FlowSequences => (before, 1, before),
        }
    }
}

/// How many collections the first entry of each collection leads through, and
/// the text of the scalar at the bottom.  Follows values of mappings; neither
/// recursion nor a returned tree is involved, so a deep tree costs the test
/// no stack.
fn descent(root: &Node<Span>) -> (usize, String) {
    let mut node = root;
    let mut collections = 0;
    loop {
        match node {
            Node::Mapping { entries, .. } => node = &entries.first().unwrap().1,
            Node::Sequence { items, .. } => node = items.first().unwrap(),
            Node::Scalar { value, .. } => return (collections, value.clone()),
            Node::Alias { name, .. } => return (collections, format!("*{name}")),
        }
        collections += 1;
    }
}

/// One line per level, each indented two spaces deeper than the line before.
fn indented_lines(levels: usize, text: impl Fn(usize) -> String) -> String {
    let mut lines = String::new();
    for level in 0..levels {
        writeln!(lines, "{}{}", "  ".repeat(level), text(level)).unwrap();
    }
    lines
}

#[rstest]
fn nesting_of_256_and_512_levels_loads_on_a_two_mib_stack(
    #[values(256, 512)] levels: usize,
    #[values(
        Nesting::BlockMappings,
        Nesting::BlockSequences,
        Nesting::FlowMappings,
        Nesting::FlowSequences
    )]
    nesting: Nesting,
    #[values(Mode::Lossless, Mode::Resolved)] mode: Mode,
) {
    let input = nesting.input(levels);
    let (collections, leaf) = on_stack(TWO_MIB, move || {
        let docs = mode
            .builder()
            .max_nesting_depth(512)
            .build()
            .load(&input)
            .unwrap();
        assert_eq!(docs.len(), 1);
        descent(&docs[0].root)
    });
    assert_eq!((collections, leaf.as_str()), (levels, "leaf"));
}

#[rstest]
#[case::flow_sequences_and_mappings_in_turn(
    format!("{}leaf{}\n", "{a: [".repeat(256), "]}".repeat(256)),
    512
)]
#[case::block_mappings_then_flow_sequences(
    indented_lines(99, |level| format!("k{level}:"))
        + &format!("{}k: {}leaf{}\n", "  ".repeat(99), "[".repeat(412), "]".repeat(412)),
    // 99 mappings with a key each, the mapping of the last line, 412 sequences
    99 + 1 + 412
)]
#[case::block_sequences_and_mappings_in_turn(
    indented_lines(255, |_| "- a:".to_owned()) + &format!("{}- a: leaf\n", "  ".repeat(255)),
    // 256 lines with a sequence and a mapping each
    256 * 2
)]
#[case::marker_line_flow_sequences(
    format!("--- {}leaf{}\n", "[".repeat(511), "]".repeat(511)),
    511
)]
fn mixed_nesting_of_511_and_512_levels_loads_on_a_two_mib_stack(
    #[case] input: String,
    #[case] expected_collections: usize,
) {
    let (collections, leaf) = on_stack(TWO_MIB, move || {
        let docs = LoaderBuilder::new()
            .max_nesting_depth(512)
            .build()
            .load(&input)
            .unwrap();
        assert_eq!(docs.len(), 1);
        descent(&docs[0].root)
    });
    assert_eq!((collections, leaf.as_str()), (expected_collections, "leaf"));
}

#[rstest]
#[case::mappings_as_keys("? ", 511)]
#[case::sequences_and_mappings_as_keys("? - ", 255)]
fn nested_collection_keys_load_on_a_two_mib_stack(
    #[case] opener: &'static str,
    #[case] repeats: usize,
    #[values(Mode::Lossless, Mode::Resolved)] mode: Mode,
) {
    let input = format!("{}leaf\n", opener.repeat(repeats));
    let (collections, leaf) = on_stack(TWO_MIB, move || {
        let docs = mode
            .builder()
            .max_nesting_depth(512)
            .build()
            .load(&input)
            .unwrap();
        let mut node = &docs[0].root;
        let mut collections = 0;
        loop {
            match node {
                Node::Mapping { entries, .. } => node = &entries[0].0,
                Node::Sequence { items, .. } => node = &items[0],
                Node::Scalar { value, .. } => break (collections, value.clone()),
                Node::Alias { .. } => unreachable!("the input has no alias"),
            }
            collections += 1;
        }
    });
    assert_eq!(leaf, "leaf");
    assert_eq!(collections, repeats * opener.matches(['?', '-']).count());
}

// Resolved mode expands an alias by recursing over the anchored tree, which this
// test keeps at the depth the server accepts.
#[test]
fn an_alias_of_a_deep_anchored_collection_expands_on_a_two_mib_stack() {
    let input = format!("x: &a {0}v{1}\ny: *a\n", "[".repeat(255), "]".repeat(255));
    let (anchored, expanded) = on_stack(TWO_MIB, move || {
        let docs = LoaderBuilder::new()
            .resolved()
            .max_nesting_depth(256)
            .build()
            .load(&input)
            .unwrap();
        let Node::Mapping { entries, .. } = &docs[0].root else {
            panic!("expected a mapping");
        };
        (descent(&entries[0].1), descent(&entries[1].1))
    });
    assert_eq!(anchored, (255, "v".to_owned()));
    assert_eq!(expanded, anchored);
}

/// What a chain's anchor `a0` is: a scalar, or a sequence of one level.
#[derive(Debug, Clone, Copy)]
enum ChainBase {
    Scalar,
    Sequence,
}

impl ChainBase {
    const fn levels(self) -> usize {
        match self {
            Self::Scalar => 0,
            Self::Sequence => 1,
        }
    }
}

/// How each link of an alias chain holds the alias of the one before.
#[derive(Debug, Clone, Copy)]
enum ChainLink {
    FlowSequence,
    FlowMapping,
    BlockSequence,
}

/// A mapping of `links + 1` entries: `a0` is the base, and entry `a<k>` is an
/// anchored collection that holds the alias `*a<k-1>`, so it is one level
/// deeper than the entry before.  Returns the input and the byte offset of the
/// alias on each line, by `k` (the offset of `k = 0` is unused).
fn alias_chain(links: usize, base: ChainBase, link: ChainLink) -> (String, Vec<usize>) {
    let mut input = match base {
        ChainBase::Scalar => "a0: &a0 v\n".to_owned(),
        ChainBase::Sequence => "a0: &a0 [v]\n".to_owned(),
    };
    let mut aliases = vec![0];
    for k in 1..=links {
        match link {
            ChainLink::FlowSequence => write!(input, "a{k}: &a{k} [").unwrap(),
            ChainLink::FlowMapping => write!(input, "a{k}: &a{k} {{x: ").unwrap(),
            ChainLink::BlockSequence => write!(input, "a{k}: &a{k}\n  - ").unwrap(),
        }
        aliases.push(input.len());
        write!(input, "*a{}", k - 1).unwrap();
        input.push_str(match link {
            ChainLink::FlowSequence => "]\n",
            ChainLink::FlowMapping => "}\n",
            ChainLink::BlockSequence => "\n",
        });
    }
    (input, aliases)
}

/// Loads `input` in resolved mode on a thread with `stack` bytes, and answers
/// the depth of the tree or the position the nesting error names.  Only
/// numbers cross the thread boundary.
#[expect(clippy::panic, reason = "test helper")]
fn load_chain(
    input: String,
    limit: Option<usize>,
    stack: usize,
) -> Result<usize, (usize, usize, usize)> {
    on_stack(stack, move || {
        let mut builder = LoaderBuilder::new().resolved();
        if let Some(limit) = limit {
            builder = builder.max_nesting_depth(limit);
        }
        match builder.build().load(&input) {
            Ok(docs) => {
                let [doc] = docs.as_slice() else {
                    panic!("expected 1 document, got {}", docs.len());
                };
                Ok(tree_support::tree_depth(&doc.root))
            }
            Err(LoadError::NestingDepthLimitExceeded {
                limit: reported,
                pos,
            }) => {
                assert_eq!(reported, limit.unwrap_or(256));
                Err((pos.byte_offset, pos.line, pos.column))
            }
            Err(other) => panic!("expected a depth or NestingDepthLimitExceeded, got {other:?}"),
        }
    })
}

// The mapping is the first level and each link adds one, so the last of `n`
// links reaches `n + 1` levels (one fewer with a scalar base than with a
// sequence base, which is a level itself).  The limit is the default, 256.
#[rstest]
fn a_chain_of_aliases_that_reaches_the_default_limit_loads_on_a_two_mib_stack(
    #[values(ChainBase::Scalar, ChainBase::Sequence)] base: ChainBase,
    #[values(
        ChainLink::FlowSequence,
        ChainLink::FlowMapping,
        ChainLink::BlockSequence
    )]
    link: ChainLink,
) {
    let (input, _) = alias_chain(255 - base.levels(), base, link);
    assert_eq!(load_chain(input, None, TWO_MIB), Ok(256));
}

#[rstest]
fn a_chain_of_aliases_that_passes_the_default_limit_is_an_error_at_its_last_alias(
    #[values(ChainBase::Scalar, ChainBase::Sequence)] base: ChainBase,
    #[values(
        ChainLink::FlowSequence,
        ChainLink::FlowMapping,
        ChainLink::BlockSequence
    )]
    link: ChainLink,
) {
    let (input, aliases) = alias_chain(256 - base.levels(), base, link);
    let last = position_support::position_at(&input, aliases[aliases.len() - 1]);
    assert_eq!(load_chain(input, None, TWO_MIB), Err(last));
}

// The expansion stops at the first alias that passes the limit: the one on the
// line that reaches level 257, not the last of the thousand.
#[rstest]
fn a_chain_of_a_thousand_aliases_is_an_error_at_the_alias_that_passes_the_limit_on_a_two_mib_stack(
    #[values(
        ChainLink::FlowSequence,
        ChainLink::FlowMapping,
        ChainLink::BlockSequence
    )]
    link: ChainLink,
) {
    let (input, aliases) = alias_chain(1000, ChainBase::Scalar, link);
    let first_over = position_support::position_at(&input, aliases[256]);
    assert!(input[aliases[256]..].starts_with("*a255"));
    assert_eq!(load_chain(input, None, TWO_MIB), Err(first_over));
}

// A raised limit needs a stack to match; the thread has 16 MiB.
#[rstest]
fn a_chain_of_aliases_holds_a_raised_limit_on_a_sixteen_mib_stack(
    #[values(ChainLink::FlowSequence, ChainLink::FlowMapping)] link: ChainLink,
) {
    let (input, _) = alias_chain(511, ChainBase::Scalar, link);
    assert_eq!(load_chain(input, Some(512), SIXTEEN_MIB), Ok(512));
    let (input, aliases) = alias_chain(512, ChainBase::Scalar, link);
    let last = position_support::position_at(&input, aliases[512]);
    assert_eq!(load_chain(input, Some(512), SIXTEEN_MIB), Err(last));
}

#[test]
fn an_alias_of_a_collection_in_a_collection_passes_the_limit_by_the_collections_around_it() {
    let input = format!("x: &a {0}v{1}\ny: [*a]\n", "[".repeat(255), "]".repeat(255));
    let at_alias = position_support::position_at(&input, input.find("*a").unwrap());
    assert_eq!(load_chain(input, Some(256), TWO_MIB), Err(at_alias));
}

#[test]
fn a_chain_of_aliases_is_not_expanded_in_lossless_mode() {
    let (input, _) = alias_chain(1000, ChainBase::Scalar, ChainLink::FlowSequence);
    let last_item = on_stack(TWO_MIB, move || {
        let docs = load(&input).unwrap();
        assert_eq!(docs.len(), 1);
        let Node::Mapping { entries, .. } = &docs[0].root else {
            panic!("expected a mapping");
        };
        let Node::Sequence { items, .. } = &entries.last().unwrap().1 else {
            panic!("expected a sequence");
        };
        match &items[0] {
            Node::Alias { name, .. } => name.clone(),
            other @ (Node::Mapping { .. } | Node::Sequence { .. } | Node::Scalar { .. }) => {
                panic!("expected an alias, got {other:?}")
            }
        }
    });
    assert_eq!(last_item, "a999");
}

#[test]
fn a_chain_of_aliases_leaves_the_event_stream_as_it_was() {
    let (input, _) = alias_chain(1000, ChainBase::Scalar, ChainLink::FlowSequence);
    let alias_events = parse_events(&input)
        .map(Result::unwrap)
        .filter(|(event, _)| matches!(event, Event::Alias { .. }))
        .count();
    assert_eq!(alias_events, 1000);
}

#[rstest]
fn the_default_limit_holds_on_a_two_mib_stack(
    #[values(
        Nesting::BlockMappings,
        Nesting::BlockSequences,
        Nesting::FlowMappings,
        Nesting::FlowSequences
    )]
    nesting: Nesting,
) {
    let (at_limit, over_limit) = on_stack(TWO_MIB, move || {
        (
            load(&nesting.input(256)).map(|docs| docs.len()),
            load(&nesting.input(257)),
        )
    });
    assert_eq!(at_limit.unwrap(), 1);
    let (byte_offset, line, column) = nesting.start_of_level(257);
    match over_limit {
        Err(LoadError::NestingDepthLimitExceeded { limit, pos }) => {
            assert_eq!(limit, 256);
            assert_eq!(
                (pos.byte_offset, pos.line, pos.column),
                (byte_offset, line, column)
            );
        }
        other => panic!("expected NestingDepthLimitExceeded, got {other:?}"),
    }
}

#[rstest]
fn nesting_deeper_than_the_parser_accepts_is_a_parse_error_on_a_two_mib_stack(
    #[values(
        Nesting::BlockMappings,
        Nesting::BlockSequences,
        Nesting::FlowMappings,
        Nesting::FlowSequences
    )]
    nesting: Nesting,
) {
    let result = on_stack(TWO_MIB, move || {
        LoaderBuilder::new()
            .max_nesting_depth(512)
            .build()
            .load(&nesting.input(600))
            .map(|docs| docs.len())
    });
    assert!(
        matches!(
            result,
            Err(LoadError::Parse {
                kind: ErrorKind::Syntax,
                ..
            })
        ),
        "{result:?}"
    );
}

/// An error raised while the loader is `levels` deep comes back unchanged
/// through all the levels, and no level swallows it.
#[rstest]
#[case::unterminated_flow_sequence_at_the_end_of_input(
    format!("{}1", "[".repeat(300)),
    (301, 1, 301),
    "unterminated flow collection: unexpected end of input",
)]
#[case::unterminated_scalar_below_block_mappings(
    indented_lines(300, |level| format!("k{level}:"))
        + &format!("{}\"unterminated\n", "  ".repeat(300)),
    (92_004, 302, 0),
    "unterminated double-quoted scalar",
)]
#[case::unterminated_scalar_after_a_deep_sibling(
    format!("a: {}1{}\nb: \"unterminated\n", "[".repeat(300), "]".repeat(300)),
    (622, 3, 0),
    "unterminated double-quoted scalar",
)]
fn a_parse_error_deep_in_the_tree_is_returned_unchanged(
    #[case] input: String,
    #[case] at: (usize, usize, usize),
    #[case] expected_message: &'static str,
) {
    let result = on_stack(TWO_MIB, move || {
        LoaderBuilder::new()
            .max_nesting_depth(512)
            .build()
            .load(&input)
            .map(|docs| docs.len())
    });
    match result {
        Err(LoadError::Parse {
            pos, message, kind, ..
        }) => {
            assert_eq!(kind, ErrorKind::Syntax);
            assert_eq!(message, expected_message);
            assert_eq!((pos.byte_offset, pos.line, pos.column), at);
        }
        other => panic!("expected a parse error, got {other:?}"),
    }
}

/// Every collection leaves its level when it is complete, so collections that
/// follow each other never add up to more than the limit.
#[rstest]
#[case::sibling_collections_at_the_limit(
    format!("- {0}1{1}\n- {0}2{1}\n- {0}3{1}\n", "[".repeat(19), "]".repeat(19)),
    1,
)]
#[case::a_collection_as_key_and_as_value_at_the_limit(
    format!("? {0}1{1}\n: {0}2{1}\n", "[".repeat(19), "]".repeat(19)),
    1,
)]
#[case::three_documents_at_the_limit(
    format!("--- {0}1{1}\n--- {0}2{1}\n--- {0}3{1}\n", "[".repeat(20), "]".repeat(20)),
    3,
)]
#[case::many_siblings_of_a_short_chain("- [a]\n".repeat(1000), 1)]
fn the_nesting_depth_returns_to_the_start_after_each_collection(
    #[case] input: String,
    #[case] documents: usize,
) {
    let result = LoaderBuilder::new()
        .max_nesting_depth(20)
        .build()
        .load(&input);
    assert_eq!(result.unwrap().len(), documents);
}

#[test]
fn a_sibling_one_level_over_the_limit_is_rejected_after_one_at_the_limit() {
    let input = format!(
        "- {}1{}\n- {}2{}\n",
        "[".repeat(19),
        "]".repeat(19),
        "[".repeat(20),
        "]".repeat(20)
    );
    let result = LoaderBuilder::new()
        .max_nesting_depth(20)
        .build()
        .load(&input);
    assert!(
        matches!(
            result,
            Err(LoadError::NestingDepthLimitExceeded { limit: 20, .. })
        ),
        "{result:?}"
    );
}

/// A node is complete when its children are: only then are its schema applied
/// and its anchor registered.  The first step that fails decides the error.
#[rstest]
#[case::the_schema_of_a_scalar_comes_before_its_anchor(
    "- &a abc\n",
    Mode::Lossless,
    512,
    0,
    "UnresolvedScalar"
)]
#[case::the_schema_of_a_child_comes_before_the_anchor_of_the_collection(
    "&a [ abc ]\n",
    Mode::Lossless,
    512,
    0,
    "UnresolvedScalar"
)]
#[case::the_anchors_of_the_children_come_before_the_one_of_the_collection(
    "&a [ &b 1 ]\n",
    Mode::Lossless,
    512,
    1,
    "AnchorCountLimitExceeded"
)]
#[case::the_nesting_limit_comes_before_the_anchor(
    "&a [ [ x ] ]\n",
    Mode::Lossless,
    1,
    512,
    "NestingDepthLimitExceeded"
)]
#[case::an_alias_in_the_sequence_of_its_anchor_is_circular(
    "&a [ *a ]\n",
    Mode::Resolved,
    512,
    512,
    "CircularAlias"
)]
#[case::an_alias_in_the_mapping_of_its_anchor_is_circular(
    "&a {1: *a}\n",
    Mode::Resolved,
    512,
    512,
    "CircularAlias"
)]
#[case::a_redefined_anchor_counts_once("- &a 1\n- &a 2\n- *a\n", Mode::Resolved, 512, 1, "ok(1)")]
fn the_steps_that_complete_a_node_fail_in_their_order(
    #[case] input: &str,
    #[case] mode: Mode,
    #[case] depth: usize,
    #[case] anchors: usize,
    #[case] expected: &str,
) {
    let result = mode
        .builder()
        .schema(rlsp_yaml_parser::Schema::Json)
        .max_nesting_depth(depth)
        .max_anchors(anchors)
        .build()
        .load(input);
    let outcome = match result {
        Ok(docs) => format!("ok({})", docs.len()),
        Err(error) => format!("{error:?}")
            .split([' ', '{'])
            .next()
            .unwrap()
            .to_owned(),
    };
    assert_eq!(outcome, expected);
}

// ===========================================================================
// Group D: Large inputs — no panic, reasonable completion
// ===========================================================================

#[test]
fn very_long_scalar_does_not_panic() {
    // 1MB scalar — reduced from 10MB to avoid debug-build slowness.
    let input = "x".repeat(1024 * 1024);
    let start = Instant::now();
    let _result = load(&input);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
}

#[test]
fn very_long_line_does_not_panic() {
    let input = "key: ".to_string() + &"x".repeat(100_000) + "\n";
    let start = Instant::now();
    let _result = load(&input);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
}

// The check for a block collection on the line of a `:` reads the value text:
// long values with many properties, brackets or quotes end without a panic.
#[rstest]
#[case::unclosed_brackets(format!("a: {}\n", "[".repeat(200_000)))]
#[case::many_anchors(format!("a: {}\n", "&x ".repeat(100_000)))]
#[case::many_tags(format!("a: {}\n", "!t ".repeat(100_000)))]
#[case::many_anchors_then_a_key(format!("a: {}q: v\n", "&x ".repeat(100_000)))]
#[case::unclosed_double_quote(format!("a: \"{}\n", "x".repeat(200_000)))]
#[case::escapes_in_a_double_quote(format!("a: \"{}\n", "\\\\".repeat(100_000)))]
#[case::doubled_single_quotes(format!("a: '{}\n", "''".repeat(100_000)))]
#[case::many_flow_sequences(format!("a: {}\n", "[x] ".repeat(100_000)))]
#[case::flow_sequence_key(format!("a: [{}x] : 2\n", "x, ".repeat(100_000)))]
#[case::long_alias_name(format!("a: *{}\n", "x".repeat(200_000)))]
#[case::many_lines("a: [x]\n".repeat(50_000))]
#[case::flow_key_then_unclosed_brackets(format!("[x]: {}\n", "[".repeat(200_000)))]
#[case::flow_key_then_an_unclosed_flow_sequence(format!("[x]: {}\n", "[x, ".repeat(50_000)))]
#[case::flow_key_then_a_long_plain_value(format!("[x]: {}\n", "x".repeat(1_000_000)))]
#[case::alias_key_then_many_anchors(format!("*a : {}\n", "&x ".repeat(100_000)))]
#[case::alias_key_then_many_anchors_and_a_key(format!("*a : {}q: v\n", "&x ".repeat(100_000)))]
#[case::alias_keys_in_a_row(format!("{}\n", "*a : ".repeat(100_000)))]
#[case::many_flow_keys_with_a_value("[x]: 1\n".repeat(50_000))]
fn a_long_value_after_a_colon_is_read_in_bounded_time(#[case] input: String) {
    let start = Instant::now();
    let _result = load(&input);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
}

/// Resolve `calls` offsets that lie at the end of the single-line `text`,
/// going down one byte per call, and return how long that took. Offsets inside
/// a multi-byte character answer column 0; the timing is what matters here.
fn time_line_column_calls_at_the_end(text: &str, calls: u32) -> Duration {
    let start = Instant::now();
    let index = LineIndex::new(text);
    let end = u32::try_from(text.len()).unwrap();
    for back in 0..calls {
        let (line, _) = std::hint::black_box(index.line_column(end - back));
        assert_eq!(line, 1);
    }
    start.elapsed()
}

#[rstest]
#[case::ascii_line("x".repeat(1024 * 1024))]
#[case::ascii_line_after_a_two_byte_character(format!("\u{e9}{}", "x".repeat(1024 * 1024 - 2)))]
#[case::two_byte_characters("\u{e9}".repeat(512 * 1024))]
#[case::four_byte_characters("\u{1f600}".repeat(256 * 1024))]
fn line_column_at_the_end_of_a_one_mib_line_does_not_stall(#[case] text: String) {
    let elapsed = time_line_column_calls_at_the_end(&text, 400_000);
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
}

#[rstest]
#[case::ascii_line("x".repeat(1024 * 1024))]
#[case::ascii_line_after_a_two_byte_character(format!("\u{e9}{}", "x".repeat(1024 * 1024 - 2)))]
#[case::two_byte_characters("\u{e9}".repeat(512 * 1024))]
#[case::four_byte_characters("\u{1f600}".repeat(256 * 1024))]
fn line_column_at_the_end_of_a_one_mib_line_counts_its_characters(#[case] text: String) {
    let end = u32::try_from(text.len()).unwrap();
    let characters = u32::try_from(text.chars().count()).unwrap();
    let index = LineIndex::new(&text);
    assert_eq!(index.line_column(end), (1, characters));
}

#[test]
fn line_column_over_many_short_lines_does_not_stall() {
    let text = "a\u{e9}\r\n".repeat(256 * 1024);
    let index = LineIndex::new(&text);
    let start = Instant::now();
    let end = u32::try_from(text.len()).unwrap();
    for offset in (0..end).step_by(3) {
        let (_, column) = index.line_column(offset);
        assert!(column <= 3, "column {column} at {offset}");
    }
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
}

#[test]
fn many_documents_does_not_hang() {
    let mut input = String::new();
    for i in 0..10_000 {
        writeln!(input, "---\n{i}").unwrap();
    }
    let start = Instant::now();
    let result = load(&input);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
    let docs = result.unwrap();
    assert_eq!(docs.len(), 10_000);
}

#[test]
fn many_mapping_entries_does_not_hang() {
    // 10,000 entries — reduced from 100,000 to avoid debug-build slowness.
    let mut input = String::new();
    for i in 0..10_000 {
        writeln!(input, "k{i}: v{i}").unwrap();
    }
    let start = Instant::now();
    let result = load(&input);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
    assert!(result.is_ok(), "expected Ok, got: {result:?}");
}

#[test]
fn pathological_deeply_repeated_scalar_completes_quickly() {
    // 50,000 plain scalars on one line — tests tokenizer linear scan.
    let mut input = String::new();
    for _ in 0..50_000 {
        input.push_str("x ");
    }
    input.push('\n');
    let start = Instant::now();
    let _count = parse_events(&input).count();
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
}

/// A line of `k: "` plus `escapes` times `\x41` plus `"`.
fn escape_heavy_double_quoted_line(escapes: usize) -> String {
    format!("k: \"{}\"\n", "\\x41".repeat(escapes))
}

#[test]
fn many_escapes_in_a_double_quoted_line_are_linear_for_parse_events() {
    let escapes = 400_000;
    let input = escape_heavy_double_quoted_line(escapes);
    let start = Instant::now();
    let values = scalar_values_of(&input);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
    assert_eq!(values, ["k".to_owned(), "A".repeat(escapes)]);
}

#[test]
fn many_escapes_in_a_double_quoted_line_are_linear_for_load() {
    let escapes = 400_000;
    let input = escape_heavy_double_quoted_line(escapes);
    let start = Instant::now();
    let docs = load(&input).unwrap();
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("expected a mapping, got {:?}", docs[0].root);
    };
    let Node::Scalar { value, .. } = &entries[0].1 else {
        panic!("expected a scalar value, got {:?}", entries[0].1);
    };
    assert_eq!(*value, "A".repeat(escapes));
}

#[test]
fn an_invalid_escape_after_many_escapes_is_reported_in_linear_time() {
    // The error is at the backslash of `\q`: after `k: "` and the escapes.
    let escapes = 400_000;
    let input = format!("k: \"{}\\q\"\n", "\\x41".repeat(escapes));
    let start = Instant::now();
    let error = parse_events(&input).find_map(Result::err).unwrap();
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
    assert_eq!(error.kind, ErrorKind::Syntax);
    assert_eq!(
        error.pos,
        Pos {
            byte_offset: 4 + 4 * escapes,
            line: 1,
            column: 4 + 4 * escapes,
        }
    );
}

#[test]
fn an_invalid_escape_after_a_multibyte_character_is_reported_at_its_backslash() {
    let input = "k: \"é\\x41\\q\"\n";
    let expected = Pos {
        byte_offset: 10,
        line: 1,
        column: 9,
    };
    let error = parse_events(input).find_map(Result::err).unwrap();
    assert_eq!(error.kind, ErrorKind::Syntax);
    assert_eq!(error.pos, expected);
    match load(input) {
        Err(LoadError::Parse { pos, kind, .. }) => {
            assert_eq!(kind, ErrorKind::Syntax);
            assert_eq!(pos, expected);
        }
        other => panic!("expected a parse error, got {other:?}"),
    }
}

// ===========================================================================
// Group E: Boundary inputs — empty and whitespace
// ===========================================================================

#[test]
fn empty_input_succeeds_with_no_documents() {
    assert_eq!(load("").unwrap().len(), 0);
}

#[test]
fn whitespace_only_input_produces_no_error() {
    let result = load("   \n\t\n  \n");
    assert!(
        result.is_ok(),
        "whitespace-only input should not error: {result:?}"
    );
}

#[test]
fn comment_only_input_produces_no_error() {
    let result = load("# just a comment\n# another comment\n");
    assert!(
        result.is_ok(),
        "comment-only input should not error: {result:?}"
    );
}

#[test]
fn single_newline_input_produces_no_error() {
    let result = load("\n");
    assert!(
        result.is_ok(),
        "single newline should not error: {result:?}"
    );
}

// ===========================================================================
// Group F: Byte-level invalid input — no panic
// ===========================================================================

#[test]
fn binary_garbage_does_not_panic() {
    // Deterministic pseudo-random bytes via simple LCG.
    let mut v = Vec::with_capacity(1000);
    let mut x: u8 = 42;
    for _ in 0..1000 {
        x = x.wrapping_mul(6).wrapping_add(1);
        v.push(x);
    }
    // The test passing without panic is the assertion.
    let _result = decode(&v);
}

#[test]
fn all_byte_values_zero_to_255_do_not_panic() {
    let bytes: Vec<u8> = (0u8..=255).collect();
    // The test passing without panic is the assertion.
    let _result = decode(&bytes);
}

#[test]
fn all_byte_values_fed_to_parse_events_do_not_panic() {
    // ASCII range (0x00–0x7F) is valid UTF-8; feed through parse_events.
    let s: String = String::from_utf8_lossy(&(0u8..=127).collect::<Vec<u8>>()).into_owned();
    // Consume the full iterator — the test passing without panic is the assertion.
    let _events: Vec<_> = parse_events(&s).collect();
}

// ===========================================================================
// Group G: Maximum indentation depth
// ===========================================================================

#[test]
fn maximum_indentation_on_valid_yaml_parses_correctly() {
    let input = " ".repeat(255) + "value\n";
    let events: Vec<_> = parse_events(&input).collect();
    assert!(
        events.iter().any(Result::is_ok),
        "expected at least one Ok event"
    );
}

#[test]
fn extreme_indentation_variation_does_not_panic() {
    // Alternate between deep and shallow indentation.
    let mut input = String::new();
    for i in 0..50 {
        writeln!(input, "key{i}:").unwrap();
        let indent = " ".repeat(100);
        writeln!(input, "{indent}value{i}").unwrap();
    }
    let start = Instant::now();
    let _result = load(&input);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "took {elapsed:?}, expected < 30s"
    );
}

// ===========================================================================
// Group H: A plain scalar on the `---` line
// ===========================================================================

/// Events of `input`, up to a fixed budget so that a parser that stops
/// advancing fails the test instead of hanging it.
fn bounded_events(input: &str) -> Vec<Result<(), ()>> {
    parse_events(input)
        .take(10_000)
        .map(|item| item.map(|_| ()).map_err(|_| ()))
        .collect()
}

#[test]
fn marker_line_scalar_inputs_terminate_within_the_event_budget() {
    for input in [
        "--- x\n%y",
        "--- x\n---",
        "--- x\n...",
        "--- x\n... y",
        "--- x\n--- y",
        "--- x\n---y",
        "--- x",
        "--- x\n",
        "--- x\n\n\n",
        "--- x\n\t",
        "--- x\n  \t y",
        "--- x\n\u{FEFF}",
        "--- x\n\0",
        "--- x # \u{1}",
        "--- x\n  y # \u{7f}",
        "--- #c",
        "--- #c\n  x",
        "---\t#c",
        "--- x\r",
    ] {
        let events = bounded_events(input);
        assert!(events.len() < 10_000, "no end in sight for {input:?}");
        if let Some(position) = events.iter().position(Result::is_err) {
            assert_eq!(
                position + 1,
                events.len(),
                "events after an error: {input:?}"
            );
        }
    }
}

/// `--- ` followed by up to 23 symbols of an alphabet of marker-line
/// characters, drawn by a small deterministic generator that keeps the tests
/// reproducible.
fn marker_alphabet_strings() -> Vec<String> {
    const ALPHABET: [&str; 14] = [
        "-", " ", "\t", "x", "日", "\r", "\n", "#", ":", "%", ".", "\"", "\0", "\u{FEFF}",
    ];
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    (0..20_000)
        .map(|_| {
            let length = usize::try_from(next() % 24).unwrap();
            let mut input = String::from("--- ");
            for _ in 0..length {
                let pick = usize::try_from(next() % 14).unwrap();
                input.push_str(ALPHABET.get(pick).unwrap());
            }
            input
        })
        .collect()
}

/// The alphabet of the document prefix: byte order marks and white space.
const PREFIX_BLANKS: [&str; 4] = ["\u{FEFF}", "\n", " ", "\t"];

/// The alphabet of what stands between documents.
const BETWEEN_DOCUMENTS: [&str; 8] = ["\u{FEFF}", "\n", " ", "#", "-", ".", "%", "a"];

/// The alphabet of explicit keys and what stands around them.
const EXPLICIT_KEY_TOKENS: [&str; 12] = [
    "?", ":", "-", "a", " ", "\n", "&a", "!t", "*x", "[a]", "---", "...",
];

// The line and the column of an error are the ones of its byte offset, for
// every input of the generated sets of this file that ends in an error.
#[test]
fn an_error_of_a_generated_input_has_the_line_and_column_of_its_byte_offset() {
    let inputs = marker_alphabet_strings()
        .into_iter()
        .chain(strings_over(&PREFIX_BLANKS, 7))
        .chain(strings_over(&BETWEEN_DOCUMENTS, 6))
        .chain(strings_over(&EXPLICIT_KEY_TOKENS, 5));
    let off: Vec<String> = inputs
        .filter_map(|input| {
            error_offset_support::error_off_its_byte_offset(&input)
                .map(|why| format!("{input:?}: {why}"))
        })
        .take(20)
        .collect();
    assert!(off.is_empty(), "{}", off.join("\n"));
}

#[test]
fn marker_line_scalar_never_panics_on_marker_alphabet_strings() {
    for input in marker_alphabet_strings() {
        let events = bounded_events(&input);
        assert!(events.len() < 10_000, "no end in sight for {input:?}");
        for item in parse_events(&input).take(10_000).flatten() {
            let (_, span) = item;
            assert!(span.start <= span.end, "inverted span in {input:?}");
            assert!(
                span.end as usize <= input.len(),
                "span past the end in {input:?}"
            );
            assert!(input.is_char_boundary(span.start as usize), "{input:?}");
            assert!(input.is_char_boundary(span.end as usize), "{input:?}");
        }
        let _ = load(&input);
    }
}

/// Every string of at most `max_len` symbols over `alphabet`, shortest first.
fn strings_over(alphabet: &[&str], max_len: usize) -> Vec<String> {
    let mut layer = vec![String::new()];
    let mut all = layer.clone();
    for _ in 0..max_len {
        layer = layer
            .iter()
            .flat_map(|prefix| {
                alphabet
                    .iter()
                    .map(move |symbol| format!("{prefix}{symbol}"))
            })
            .collect();
        all.extend(layer.iter().cloned());
    }
    all
}

#[test]
fn bom_and_blank_lines_between_documents_never_panic_or_emit_an_empty_document() {
    // The alphabet reaches the document prefix directly; the alphabet test
    // above always starts with a marker line and never does.  When every BOM
    // starts its line, the input is a document prefix and nothing else, so it
    // must parse without an error and without a document.  A BOM after a
    // blank or another BOM on the same line is outside that claim: one is
    // content, the other an error.
    for input in strings_over(&PREFIX_BLANKS, 7) {
        let events = bounded_events(&input);
        assert!(events.len() < 10_000, "no end in sight for {input:?}");
        let load_result = load(&input);
        let every_bom_starts_its_line = input.split('\n').all(|line| {
            line.char_indices()
                .all(|(index, character)| character != '\u{FEFF}' || index == 0)
        });
        if !every_bom_starts_its_line {
            continue;
        }
        assert!(!events.contains(&Err(())), "an error for {input:?}");
        let documents = parse_events(&input)
            .flatten()
            .filter(|(event, _)| matches!(event, rlsp_yaml_parser::Event::DocumentStart { .. }))
            .count();
        assert_eq!(documents, 0, "a document for {input:?}");
        assert!(load_result.unwrap().is_empty(), "documents for {input:?}");
    }
}

#[test]
fn bom_between_documents_never_panics_on_prefix_alphabet_strings() {
    for input in strings_over(&BETWEEN_DOCUMENTS, 6) {
        let events = bounded_events(&input);
        assert!(events.len() < 10_000, "no end in sight for {input:?}");
        if let Some(position) = events.iter().position(Result::is_err) {
            assert_eq!(
                position + 1,
                events.len(),
                "events after an error: {input:?}"
            );
        }
        for (_, span) in parse_events(&input).take(10_000).flatten() {
            assert!(span.start <= span.end, "inverted span in {input:?}");
            assert!(
                span.end as usize <= input.len(),
                "span past the end in {input:?}"
            );
            assert!(input.is_char_boundary(span.start as usize), "{input:?}");
            assert!(input.is_char_boundary(span.end as usize), "{input:?}");
        }
    }
}

#[test]
fn marker_line_scalar_with_many_continuation_lines_is_linear() {
    let input = format!("--- x\n{}", "  y\n".repeat(200_000));
    let start = Instant::now();
    let docs = load(&input).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(docs.len(), 1);
    assert!(elapsed < Duration::from_secs(30), "took {elapsed:?}");
}

// A bare dash looks past the comment and blank lines below it to the first
// line that is neither; every run is walked once, so the input stays linear.
#[rstest]
#[case::comments_until_end(format!("-\n{}", "# c\n".repeat(200_000)), 1)]
#[case::comments_before_value(format!("-\n{}  b\n", "# c\n".repeat(200_000)), 1)]
#[case::comments_before_next_item(format!("-\n{}- x\n", "# c\n".repeat(200_000)), 2)]
#[case::blank_lines_before_value(format!("-\n{}  b\n", "\n".repeat(200_000)), 1)]
#[case::space_lines_before_value(format!("-\n{}  b\n", "  \n".repeat(200_000)), 1)]
#[case::one_very_long_blank_line(format!("-\n{}\n  b\n", " \t".repeat(100_000)), 1)]
#[case::many_dashes_with_a_comment_each("-\n  # c\n".repeat(100_000), 100_000)]
#[case::many_dashes_with_blank_lines_each("-\n\n".repeat(200_000), 200_000)]
#[case::many_bare_dashes("-\n".repeat(300_000), 300_000)]
#[case::tag_line_comments_before_value(format!("- !!str\n{}  b\n", "# c\n".repeat(200_000)), 1)]
fn bare_dash_with_long_comment_or_blank_runs_is_linear(
    #[case] input: String,
    #[case] items: usize,
) {
    let start = Instant::now();
    let docs = load(&input).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(docs.len(), 1);
    assert!(
        matches!(&docs[0].root, Node::Sequence { items: found, .. } if found.len() == items),
        "expected {items} items"
    );
    assert!(elapsed < Duration::from_secs(30), "took {elapsed:?}");
}

#[test]
fn many_marker_line_scalar_documents_do_not_hang() {
    let input = "--- x\n".repeat(200_000);
    let start = Instant::now();
    let docs = load(&input).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(docs.len(), 200_000);
    assert!(elapsed < Duration::from_secs(30), "took {elapsed:?}");
}

#[test]
fn long_marker_line_scalar_does_not_hang() {
    let input = format!("--- {}\n", "a ".repeat(2_500_000));
    let start = Instant::now();
    let docs = load(&input).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(docs.len(), 1);
    assert!(elapsed < Duration::from_secs(30), "took {elapsed:?}");
}

#[test]
fn many_blank_lines_after_a_marker_line_scalar_do_not_hang() {
    let input = format!("--- x\n{}y\n", "\n".repeat(100_000));
    let start = Instant::now();
    let docs = load(&input).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(docs.len(), 1);
    assert!(elapsed < Duration::from_secs(30), "took {elapsed:?}");
}

// ===========================================================================
// Group I: A `:` line after a key with an empty value
// ===========================================================================

#[test]
fn many_colon_lines_after_empty_values_are_linear() {
    let input = "a:\n: c\n".repeat(50_000);
    let start = Instant::now();
    let events = bounded_events(&input);
    let elapsed = start.elapsed();
    assert!(events.iter().all(Result::is_ok));
    assert!(elapsed < Duration::from_secs(30), "took {elapsed:?}");
    assert!(load(&input).is_ok());
}

/// The scalar values of `input`; the test fails on the first parse error.
fn scalar_values_of(input: &str) -> Vec<String> {
    parse_events(input)
        .filter_map(|item| {
            let (event, _) = item.unwrap();
            if let rlsp_yaml_parser::Event::Scalar { value, .. } = event {
                Some(value.into_owned())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn many_flow_plain_continuation_lines_are_linear() {
    let input = format!("[a{}]\n", "\n\n b".repeat(50_000));
    let start = Instant::now();
    let values = scalar_values_of(&input);
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_secs(30), "took {elapsed:?}");
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].len(), 1 + 50_000 * 2);
}

#[test]
fn many_blank_lines_in_a_flow_plain_scalar_fold_to_as_many_line_feeds() {
    // The first line break ends the line of `a`; the rest are blank lines.
    let input = format!("[a{} b]\n", "\n".repeat(200_001));
    let values = scalar_values_of(&input);
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].len(), 1 + 200_000 + 1);
    assert!(values[0].starts_with("a\n\n"));
    assert!(values[0].ends_with("\n\nb"));
}

#[test]
fn many_colon_lines_after_a_flow_key_terminate_within_the_event_budget() {
    let input = format!("[x]:\n{}", ":\n".repeat(2_000));
    let events = bounded_events(&input);
    assert!(events.len() < 10_000, "no end in sight");
    assert!(events.iter().all(Result::is_ok));
}

#[test]
fn nested_colon_lines_beyond_the_depth_limit_end_in_one_error() {
    let mut input = String::new();
    for level in 0..600 {
        writeln!(input, "{}:", " ".repeat(level)).unwrap();
    }
    let events = bounded_events(&input);
    assert!(events.len() < 10_000, "no end in sight");
    let position = events
        .iter()
        .position(Result::is_err)
        .expect("depth limit must be reported");
    assert_eq!(position + 1, events.len(), "events after the error");
}

#[test]
fn colon_lines_at_the_end_of_input_leave_no_collection_open() {
    for input in [
        "a:\n:",
        "a:\n:\n",
        "[x]:\n:",
        "*a :\n:\n",
        "a:\n---\n: c",
        "a:\n...\n: c\n",
    ] {
        let events = bounded_events(input);
        assert!(events.iter().all(Result::is_ok), "{input:?}");
        assert!(load(input).is_ok(), "{input:?}");
    }
}

// ===========================================================================
// Group J: Explicit keys (`?`) keep their state in their own mapping
// ===========================================================================

/// Whether every collection of `input` closes where it opened and every
/// mapping holds an even number of nodes; `None` when `input` has an error.
fn is_well_formed(input: &str) -> Option<bool> {
    let events: Result<Vec<_>, _> = parse_events(input)
        .take(10_000)
        .map(|item| item.map(|(event, _)| event))
        .collect();
    Some(support::check_well_formed(events.ok()?).is_ok())
}

#[test]
fn explicit_key_alphabet_strings_end_balanced_or_in_one_error() {
    // Every string of up to five tokens.
    for input in &strings_over(&EXPLICIT_KEY_TOKENS, 5) {
        let events = bounded_events(input);
        assert!(events.len() < 10_000, "no end in sight for {input:?}");
        if let Some(position) = events.iter().position(Result::is_err) {
            assert_eq!(
                position + 1,
                events.len(),
                "events after an error: {input:?}"
            );
        }
        assert_ne!(
            is_well_formed(input),
            Some(false),
            "unbalanced collections or a key without a value: {input:?}"
        );
        let _ = load(input);
    }
}

/// `depth` nested explicit keys, each on a line of its own and indented past
/// the one before (`over_lines`), or all on one line.
fn nested_explicit_keys(depth: usize, over_lines: bool) -> String {
    if over_lines {
        let mut input = String::new();
        for level in 0..depth {
            writeln!(input, "{}?", " ".repeat(level)).unwrap();
        }
        writeln!(input, "{}a", " ".repeat(depth)).unwrap();
        input
    } else {
        format!("{}a\n", "? ".repeat(depth))
    }
}

#[rstest]
#[case::inline(false)]
#[case::over_lines(true)]
fn nested_explicit_keys_beyond_the_depth_limit_end_in_one_error(#[case] over_lines: bool) {
    for depth in [100, 511, 512, 513, 10_000] {
        let input = nested_explicit_keys(depth, over_lines);
        let events = bounded_events(&input);
        assert!(events.len() < 10_000, "no end in sight at depth {depth}");
        if let Some(position) = events.iter().position(Result::is_err) {
            assert_eq!(position + 1, events.len(), "events after the error");
        } else {
            assert_eq!(is_well_formed(&input), Some(true), "depth {depth}");
        }
        if depth == 10_000 {
            assert!(events.iter().any(Result::is_err), "depth {depth}");
        }
    }
}

#[test]
fn many_nested_explicit_keys_are_linear() {
    for entry in ["? a\n", "?\n  ? a\n: v\n", "- ?\n    ? a\n  : v\n"] {
        let input = entry.repeat(20_000);
        let start = Instant::now();
        let events = bounded_events(&input);
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_secs(30), "took {elapsed:?}");
        // The budget ends the walk; the parse runs to the end on `load`.
        assert!(events.iter().all(Result::is_ok), "{entry:?}");
        assert!(load(&input).is_ok(), "{entry:?}");
    }
}

#[test]
fn nested_explicit_key_state_does_not_reach_the_next_document() {
    for (input, second_document_keys) in [
        ("?\n  ? a\n---\nb: 1\n", ["b"]),
        ("? ? a\n...\n---\nb: 1\n", ["b"]),
        ("?\n  ? a\n  : c\n---\nb: 1\n", ["b"]),
    ] {
        let documents = load(input).unwrap();
        assert_eq!(documents.len(), 2, "{input:?}");
        let Node::Mapping { entries, .. } = &documents[1].root else {
            panic!("second document is no mapping: {input:?}");
        };
        let keys: Vec<&str> = entries
            .iter()
            .map(|(key, _)| match key {
                Node::Scalar { value, .. } => value.as_str(),
                other @ (Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. }) => {
                    panic!("key is no scalar: {other:?}")
                }
            })
            .collect();
        assert_eq!(keys, second_document_keys, "{input:?}");
    }
}

/// Guard, not a test of the fix: a dedent that closes hundreds of collections,
/// followed by an error on the line it ends at: every end event comes before the error, which is the last
/// item, and a load on a small stack returns it as a parse error.
#[test]
fn many_end_events_before_an_error_come_before_it() {
    let depth = 200;
    let input = format!("{}a\nk: # \x07\n", "- ".repeat(depth));
    let (ends, last_is_error, after_error, load_result) = on_stack(TWO_MIB, move || {
        let mut iter = parse_events(&input);
        let mut ends = 0;
        let mut last_is_error = false;
        for item in iter.by_ref() {
            match item {
                Ok((Event::SequenceEnd, _)) => ends += 1,
                Ok(_) => {}
                Err(_) => {
                    last_is_error = true;
                    break;
                }
            }
        }
        let after_error = iter.next().is_some();
        (
            ends,
            last_is_error,
            after_error,
            load(&input).map(|docs| docs.len()),
        )
    });
    // The key at column 0 closes the sequences indented past it; the first
    // sequence starts at column 0 and stays open.
    assert_eq!(ends, depth - 1);
    assert!(last_is_error);
    assert!(!after_error, "nothing follows the error");
    assert!(
        matches!(load_result, Err(LoadError::Parse { .. })),
        "{load_result:?}"
    );
}

/// Guard, not a test of the fix: an alias bomb followed by a parse error: `load` ends with an error and
/// does not expand more than its limit.
#[test]
fn alias_expansion_limit_still_holds_before_a_later_parse_error() {
    let input = "\
a: &a x
b: &b [*a, *a, *a, *a, *a, *a, *a, *a, *a, *a]
c: &c [*b, *b, *b, *b, *b, *b, *b, *b, *b, *b]
d: &d [*c, *c, *c, *c, *c, *c, *c, *c, *c, *c]
e: # \x07
";
    let result = LoaderBuilder::new()
        .resolved()
        .max_expanded_nodes(500)
        .build()
        .load(input);
    assert!(
        matches!(result, Err(LoadError::AliasExpansionLimitExceeded { .. })),
        "{result:?}"
    );
}

// ===========================================================================
// Group: a long flow line is tokenized with a running column
// ===========================================================================

/// A flow sequence on one line: `[`, `lead`, `q i0 q, q i1 q, …`, `suffix`,
/// `]`, with `q` the quote character.  Returns the text and the byte range of
/// every item.
fn quoted_items_line(
    quote: char,
    count: usize,
    lead: &str,
    suffix: &str,
) -> (String, Vec<std::ops::Range<usize>>) {
    let mut text = format!("[{lead}");
    let mut ranges = Vec::with_capacity(count);
    for n in 0..count {
        if n > 0 {
            text.push_str(", ");
        }
        let start = text.len();
        write!(text, "{quote}i{n}{quote}").unwrap();
        ranges.push(start..text.len());
    }
    text.push_str(suffix);
    text.push(']');
    (text, ranges)
}

/// Time budget of the tests below: far above their run time and far below
/// what the count from the line start took on the same inputs.
const FLOW_LINE_BUDGET: Duration = Duration::from_secs(30);

fn scalar_count_within_budget(input: &str) -> usize {
    let start = Instant::now();
    let mut scalars = 0;
    for item in parse_events(input) {
        if let (Event::Scalar { .. }, _) = item.unwrap() {
            scalars += 1;
        }
    }
    let elapsed = start.elapsed();
    assert!(elapsed < FLOW_LINE_BUDGET, "took {elapsed:?}");
    scalars
}

#[rstest]
#[case::double_quoted_items(quoted_items_line('"', 200_000, "", "").0, 200_000)]
#[case::single_quoted_items(quoted_items_line('\'', 200_000, "", "").0, 200_000)]
#[case::double_quoted_items_after_a_multi_byte_item(
    quoted_items_line('"', 200_000, "\"é\", ", "").0,
    200_001
)]
#[case::multi_byte_item_at_the_end_of_the_line(
    quoted_items_line('"', 200_000, "", ", \"é\"").0,
    200_001
)]
#[case::quoted_pairs_of_a_mapping(
    format!("{{{}}}", (0..100_000).map(|n| format!("\"k{n}\": \"v{n}\"")).collect::<Vec<_>>().join(", ")),
    200_000
)]
#[case::plain_pairs_of_a_mapping(
    format!("{{{}}}", (0..100_000).map(|n| format!("k{n}: v{n}")).collect::<Vec<_>>().join(", ")),
    200_000
)]
#[case::plain_items(plain_items_line(200_000, |n| format!("item{n}")), 200_000)]
#[case::plain_items_with_colons(plain_items_line(200_000, |n| format!("a:b{n}:c")), 200_000)]
#[case::plain_items_with_colons_before_multi_byte_chars(
    plain_items_line(200_000, |n| format!("a:é{n}:日")),
    200_000
)]
fn many_items_on_one_flow_line_are_linear(#[case] input: String, #[case] scalars: usize) {
    assert_eq!(scalar_count_within_budget(&input), scalars);
}

/// A long flow plain scalar of colons (and multi-byte characters after them)
/// that ends in a `:` before a character that is no `ns-char`: the scan decodes
/// one character per `:` and ends at the last one, so the time stays linear
/// and the error comes from the flow collection.
#[rstest]
#[case::colons(":")]
#[case::letters_and_colons("a:")]
#[case::multi_byte_chars_and_colons("é:")]
fn a_long_flow_plain_scalar_of_colons_ends_in_one_error(#[case] unit: &str) {
    let input = format!("[a{}:{}]", unit.repeat(100_000), '\u{FEFF}');
    let start = Instant::now();
    let error = parse_events(&input).find_map(Result::err);
    let elapsed = start.elapsed();
    assert!(elapsed < FLOW_LINE_BUDGET, "took {elapsed:?}");
    let error = error.expect("parse error");
    assert_eq!(
        error.message,
        "invalid character ':' inside flow collection"
    );
}

/// The content events of `input` in a compact form: `[`, `]`, `{`, `}`,
/// `'value'` for a scalar, `#text` for a comment; `None` on a parse error.
fn compact_events(input: &str) -> Option<String> {
    let mut parts = Vec::new();
    for item in parse_events(input) {
        match item.ok()?.0 {
            Event::SequenceStart { .. } => parts.push("[".to_owned()),
            Event::SequenceEnd => parts.push("]".to_owned()),
            Event::MappingStart { .. } => parts.push("{".to_owned()),
            Event::MappingEnd => parts.push("}".to_owned()),
            Event::Scalar { value, .. } => parts.push(format!("'{value}'")),
            Event::Comment { text } => parts.push(format!("#{text}")),
            Event::StreamStart
            | Event::StreamEnd
            | Event::Alias { .. }
            | Event::DocumentStart { .. }
            | Event::DocumentEnd { .. } => {}
        }
    }
    Some(parts.join(" "))
}

#[rstest]
#[case::colon_before_a_safe_char_is_content("[a:b, c]", "[ 'a:b' 'c' ]")]
#[case::colon_space_ends_a_key("[a: b, c]", "[ { 'a' 'b' } 'c' ]")]
#[case::comment_after_a_space_ends_the_scalar("[a #c\n]", "[ 'a' #c ]")]
#[case::comment_after_a_tab_ends_the_scalar("[a\t#c\n]", "[ 'a' #c ]")]
#[case::hash_without_a_space_is_content("[a#b, c]", "[ 'a#b' 'c' ]")]
#[case::colon_in_a_value_is_content("{a: b:c}", "{ 'a' 'b:c' }")]
#[case::url_is_one_scalar("[http://x.y, z]", "[ 'http://x.y' 'z' ]")]
#[case::colon_after_a_space_is_content("[a :b]", "[ 'a :b' ]")]
#[case::colon_before_a_comma_ends_a_key("[a:, b]", "[ { 'a' '' } 'b' ]")]
#[case::colon_before_the_close_ends_a_key("[a:b:]", "[ { 'a:b' '' } ]")]
#[case::double_colon_is_content("[a::b]", "[ 'a::b' ]")]
#[case::hash_after_a_colon_is_content("[a:#b]", "[ 'a:#b' ]")]
#[case::colon_tab_ends_a_key("[a:\tb]", "[ { 'a' 'b' } ]")]
#[case::colon_after_a_multi_byte_char_is_content("[é:b, c]", "[ 'é:b' 'c' ]")]
#[case::comment_after_a_value_in_a_mapping("{a: b #c\n}", "{ 'a' 'b' #c }")]
#[case::continuation_line_with_a_colon_is_content("[a\n b:c, d]", "[ 'a b:c' 'd' ]")]
#[case::continuation_line_with_a_hash_is_content("[a\n b#c]", "[ 'a b#c' ]")]
#[case::continuation_line_starting_with_a_colon_is_content("[a\n :b]", "[ 'a :b' ]")]
#[case::continuation_line_with_a_colon_space_ends_a_key("[a\n b: c]", "[ { 'a b' 'c' } ]")]
fn a_plain_scalar_in_a_flow_collection_ends_where_the_specification_says(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_eq!(compact_events(input).as_deref(), Some(expected));
}

#[test]
fn a_comment_line_ends_a_multi_line_flow_plain_scalar() {
    assert_eq!(compact_events("[a\n #c\n b]"), None);
}

/// A flow sequence of `count` plain items made by `item`, on one line.
fn plain_items_line(count: usize, item: impl Fn(usize) -> String) -> String {
    format!("[{}]", (0..count).map(item).collect::<Vec<_>>().join(", "))
}

#[test]
fn many_plain_items_on_one_flow_line_are_linear_for_the_loader() {
    let input = plain_items_line(200_000, |n| format!("item{n}"));
    let start = Instant::now();
    let documents = load(&input).unwrap();
    let elapsed = start.elapsed();
    assert!(elapsed < FLOW_LINE_BUDGET, "took {elapsed:?}");
    let [document] = documents.as_slice() else {
        panic!("expected one document, got {}", documents.len());
    };
    let Node::Sequence { items, .. } = &document.root else {
        panic!("expected a sequence, got {:?}", document.root);
    };
    assert_eq!(items.len(), 200_000);
}

#[test]
fn many_empty_collections_on_one_flow_line_are_linear() {
    let input = format!("[{}[]]", "[], ".repeat(299_999));
    let start = Instant::now();
    let sequences = parse_events(&input)
        .filter(|item| matches!(item, Ok((Event::SequenceStart { .. }, _))))
        .count();
    let elapsed = start.elapsed();
    assert_eq!(sequences, 300_001);
    assert!(elapsed < FLOW_LINE_BUDGET, "took {elapsed:?}");
}

#[rstest]
#[case::double_quoted_ascii('"', "")]
#[case::double_quoted_after_a_multi_byte_item('"', "\"é\", ")]
#[case::single_quoted_ascii('\'', "")]
#[case::single_quoted_after_a_multi_byte_item('\'', "'é', ")]
fn the_spans_of_the_items_on_a_long_flow_line_match_their_text_offsets(
    #[case] quote: char,
    #[case] lead: &str,
) {
    let (input, ranges) = quoted_items_line(quote, 200_000, lead, "");
    let spans: Vec<Span> = parse_events(&input)
        .filter_map(|item| match item.unwrap() {
            (Event::Scalar { .. }, span) => Some(span),
            _ => None,
        })
        .collect();
    let skipped = usize::from(!lead.is_empty());
    assert_eq!(spans.len(), ranges.len() + skipped);
    for (n, range) in ranges.iter().enumerate().step_by(1_000) {
        let span = spans[n + skipped];
        assert_eq!(
            (span.start as usize, span.end as usize),
            (range.start, range.end),
            "item {n}"
        );
    }
}

#[rstest]
#[case::ascii("")]
#[case::after_a_multi_byte_item("\"é\", ")]
fn the_loaded_spans_of_the_items_on_a_flow_line_match_their_text_offsets(#[case] lead: &str) {
    let (input, ranges) = quoted_items_line('"', 5_000, lead, "");
    let docs = load(&input).unwrap();
    let Node::Sequence { items, .. } = &docs[0].root else {
        panic!("not a sequence: {:?}", docs[0].root);
    };
    let skipped = usize::from(!lead.is_empty());
    assert_eq!(items.len(), ranges.len() + skipped);
    for (n, range) in ranges.iter().enumerate().step_by(100) {
        let Node::Scalar { loc, .. } = &items[n + skipped] else {
            panic!("not a scalar: {:?}", items[n + skipped]);
        };
        assert_eq!(
            (loc.start as usize, loc.end as usize),
            (range.start, range.end),
            "item {n}"
        );
    }
}

/// An error at `needle`, the last one in `input`.
fn assert_error_at_last(input: &str, needle: &str) {
    error_position_support::assert_first_error_at(input, input.rfind(needle).unwrap());
}

#[rstest]
#[case::quote_after_a_quoted_item("\"x\" \"y\"]", "\"y")]
#[case::plain_after_a_quoted_item("\"x\" y]", "y]")]
#[case::collection_after_a_collection("a, [b] [c]]", "[c")]
#[case::second_comma("a,, b]", ", b")]
#[case::block_sequence_indicator("a, - b]", "- b")]
#[case::block_scalar_indicator("a, | b]", "| b")]
#[case::directive_indicator("a, %b]", "%b")]
#[case::content_after_the_collection("a] x", "x")]
#[case::comment_without_space("a]#c", "#c")]
#[case::content_after_a_quoted_item_and_the_collection("\"é\"]  x", "x")]
fn an_error_after_a_long_flow_line_is_at_the_column_of_its_text(
    #[case] tail: &str,
    #[case] needle: &str,
    #[values("", "é, ", "日本, ", "\t")] lead: &str,
    #[values(0, 2_000)] before: usize,
    #[values("a, ", "\"é\", ")] item: &str,
) {
    let input = format!("[{lead}{}{tail}", item.repeat(before));
    assert_error_at_last(&input, needle);
}

#[rstest]
#[case::quote_after_a_quoted_value("{é: 1, \"a\": \"b\" \"c\"}", "\"c")]
#[case::quoted_keys("{\"é\": 1, \"a\": \"b\" \"c\"}", "\"c")]
fn an_error_in_a_flow_mapping_is_at_the_column_of_its_text(
    #[case] input: &str,
    #[case] needle: &str,
) {
    assert_error_at_last(input, needle);
}

#[rstest]
#[case::second_line("[a,\n é, \"c\" \"e\"]", "\"e", Pos { byte_offset: 13, line: 2, column: 8 })]
#[case::inline_property("&a [é, \"x\" \"y\"]", "\"y", Pos { byte_offset: 12, line: 1, column: 11 })]
#[case::inline_property_plain("&a [é, \"x\" y]", "y]", Pos { byte_offset: 12, line: 1, column: 11 })]
#[case::tag_in_a_block_mapping("key: !!seq [é, \"x\" \"y\"]", "\"y", Pos { byte_offset: 20, line: 1, column: 19 })]
#[case::tab_before_the_collection("\t[é, \"x\" \"y\"]", "\"y", Pos { byte_offset: 10, line: 1, column: 9 })]
#[case::content_after_the_collection("[é, a]   x", "x", Pos { byte_offset: 10, line: 1, column: 9 })]
#[case::content_after_a_quoted_item("[\"é\", a]  x", "x", Pos { byte_offset: 11, line: 1, column: 10 })]
#[case::crlf_line("[a,\r\n é, \"c\" \"e\"]", "\"e", Pos { byte_offset: 14, line: 2, column: 8 })]
#[case::bare_cr_line("[a,\r é, \"c\" \"e\"]", "\"e", Pos { byte_offset: 13, line: 2, column: 8 })]
#[case::blank_lines("[a,\n\n\n  é, \"c\" \"e\"]", "\"e", Pos { byte_offset: 16, line: 4, column: 9 })]
#[case::identical_lines("[\n a,\n a,\n a,\n a,,\n]", ",\n]", Pos { byte_offset: 17, line: 5, column: 3 })]
fn a_computed_error_position_is_the_one_of_the_text(
    #[case] input: &str,
    #[case] needle: &str,
    #[case] expected: Pos,
) {
    let error = parse_events(input).find_map(Result::err).unwrap();
    let at = input.rfind(needle).unwrap();
    assert_eq!(
        (expected.byte_offset, expected.line, expected.column),
        position_support::position_at(input, at),
        "the expectation of the case is computed from the text"
    );
    assert_eq!(error.pos, expected, "{error}");
}

#[rstest]
#[case::multi_byte("[é\n ü\n ö]", "é ü ö", 1, 11)]
#[case::crlf("[é\r\n ü]", "é ü", 1, 8)]
#[case::bare_cr("[é\r ü]", "é ü", 1, 7)]
fn the_span_of_a_plain_scalar_over_lines_ends_at_its_last_character(
    #[case] input: &str,
    #[case] value: &str,
    #[case] start: u32,
    #[case] end: u32,
) {
    let spans: Vec<(String, Span)> = parse_events(input)
        .filter_map(|item| match item.unwrap() {
            (Event::Scalar { value, .. }, span) => Some((value.into_owned(), span)),
            _ => None,
        })
        .collect();
    assert_eq!(spans, vec![(value.to_owned(), Span { start, end })]);
}

#[rstest]
#[case::one_character_over_the_limit("é", 1_025, false)]
#[case::at_the_limit("é", 1_024, true)]
#[case::ascii_over_the_limit("k", 1_025, false)]
#[case::ascii_at_the_limit("k", 1_024, true)]
fn an_implicit_key_after_a_long_prefix_is_judged_and_placed_by_its_own_text(
    #[case] key_char: &str,
    #[case] key_len: usize,
    #[case] accepted: bool,
    #[values("x, ", "é, ")] item: &str,
) {
    let input = format!("[{}{}: v]", item.repeat(1_000), key_char.repeat(key_len));
    let error = parse_events(&input).find_map(Result::err);
    if accepted {
        assert!(error.is_none(), "{error:?}");
    } else {
        let error = error.unwrap();
        let at = item.len() * 1_000 + "[".len();
        assert_eq!(
            (error.pos.byte_offset, error.pos.line, error.pos.column),
            position_support::position_at(&input, at),
            "{error}"
        );
    }
}

#[rstest]
#[case::without_a_final_line_break("")]
#[case::with_a_final_line_break("\n")]
fn a_comment_after_a_long_flow_line_is_at_its_text(
    #[case] ending: &str,
    #[values('"', '\'')] quote: char,
) {
    let (line, _) = quoted_items_line(quote, 50_000, "", "");
    let input = format!("{line} # c{ending}");
    let events: Vec<(Event<'_>, Span)> = parse_events(&input).map(Result::unwrap).collect();
    let comment_at = input.rfind('#').unwrap();
    let text_end = input.trim_end_matches('\n').len();
    let comment = events
        .iter()
        .find(|(event, _)| matches!(event, Event::Comment { .. }))
        .unwrap();
    assert_eq!(
        (comment.1.start as usize, comment.1.end as usize),
        (comment_at, text_end)
    );
}

#[rstest]
fn the_end_of_the_stream_after_a_long_flow_line_without_a_final_line_break_is_the_end_of_the_input(
    #[values('"', '\'')] quote: char,
) {
    let (line, _) = quoted_items_line(quote, 50_000, "", "");
    let input = format!("{line} # c");
    let (stream_end, span) = parse_events(&input).map(Result::unwrap).last().unwrap();
    assert!(matches!(stream_end, Event::StreamEnd));
    assert_eq!(
        (span.start as usize, span.end as usize),
        (input.len(), input.len())
    );
}

mod generated_flow_sequences {
    use super::*;
    use proptest::prelude::*;

    fn token() -> impl Strategy<Value = String> {
        prop_oneof![
            (0u32..1000).prop_map(|n| format!("p{n}")),
            (0u32..1000).prop_map(|n| format!("\u{e9}{n}")),
            (0u32..1000).prop_map(|n| format!("\u{65e5}\u{672c}{n}")),
            (0u32..1000).prop_map(|n| format!("\"q{n}\"")),
            (0u32..1000).prop_map(|n| format!("\"\u{e9}{n}\"")),
            (0u32..1000).prop_map(|n| format!("'s{n}'")),
        ]
    }

    fn separator() -> impl Strategy<Value = &'static str> {
        prop_oneof![
            Just(","),
            Just(", "),
            Just(",  "),
            Just(",\t"),
            Just(",\n "),
            Just(",\r\n  "),
            Just(",\r "),
            Just(", # c\n "),
        ]
    }

    proptest! {
        #[test]
        fn every_scalar_is_reported_at_its_source_text(
            entries in proptest::collection::vec((token(), separator()), 1..30),
            lead in prop_oneof![Just(""), Just("\u{e9}, "), Just("\"\u{65e5}\", ")],
        ) {
            let mut input = format!("[{lead}");
            let mut expected: Vec<(usize, &str)> = Vec::new();
            if !lead.is_empty() {
                expected.push((1, lead.trim_end_matches(", ")));
            }
            let last = entries.len() - 1;
            for (n, (token, separator)) in entries.iter().enumerate() {
                expected.push((input.len(), token));
                input.push_str(token);
                if n < last {
                    input.push_str(separator);
                }
            }
            input.push(']');
            let mut spans: Vec<Span> = Vec::new();
            for item in parse_events(&input) {
                if let (Event::Scalar { .. }, span) = item.unwrap() {
                    spans.push(span);
                }
            }
            prop_assert_eq!(spans.len(), expected.len());
            for (span, (start, token)) in spans.iter().zip(&expected) {
                prop_assert_eq!(span.start as usize, *start);
                prop_assert_eq!(&input[span.start as usize..span.end as usize], *token);
            }
        }
    }
}

mod generated_node_properties {
    use super::*;
    use proptest::prelude::*;

    /// The characters around node properties: their indicators, flow
    /// indicators, quotes, white space, line breaks, a control character, a
    /// letter outside ASCII and the byte order mark.
    fn character() -> impl Strategy<Value = char> {
        proptest::sample::select(vec![
            '&', '!', '<', '>', 'a', 'x', '[', ']', '{', '}', ',', '"', '\'', '|', ':', ' ', '\t',
            '\n', '\r', '\x01', '\u{e9}', '\u{feff}',
        ])
    }

    proptest! {
        // A property glued to anything ends in an error, never in a panic or
        // an endless stream: the event stream ends at its first error or at
        // the end of the stream.
        #[test]
        fn text_around_node_properties_ends_without_a_panic(
            characters in proptest::collection::vec(character(), 0..24),
        ) {
            let input: String = characters.into_iter().collect();
            let items: Vec<_> = parse_events(&input).take(1000).collect();
            prop_assert!(items.len() < 1000, "{:?}", input);
            let first_error = items.iter().position(Result::is_err);
            prop_assert!(
                first_error.is_none_or(|index| index == items.len() - 1),
                "{:?}",
                input
            );
            let _ = load(&input);
        }

        // The line and the column of an error are the ones of its byte offset.
        #[test]
        fn an_error_around_node_properties_has_the_line_and_column_of_its_byte_offset(
            characters in proptest::collection::vec(character(), 0..24),
        ) {
            let input: String = characters.into_iter().collect();
            let off = error_offset_support::error_off_its_byte_offset(&input);
            prop_assert!(off.is_none(), "{:?}: {:?}", input, off);
        }
    }
}
