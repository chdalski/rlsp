// SPDX-License-Identifier: MIT
//
// A node keeps the properties written for it (YAML 1.2.2 production [96]
// `c-ns-properties`), with the position of each, and the node after it gets
// none of them.

#![expect(clippy::expect_used, clippy::panic, missing_docs, reason = "test code")]

use rlsp_yaml_parser::Span;
use rlsp_yaml_parser::loader::load;
use rlsp_yaml_parser::node::Node;
use rstest::rstest;

/// The anchor and the tag of a scalar, each with the byte range of its token.
type Properties<'a> = (Option<(&'a str, (u32, u32))>, Option<(&'a str, (u32, u32))>);

/// The anchor and the written tag of a scalar. A tag that the schema resolved
/// for an untagged scalar has no position and is no property.
fn properties(node: &Node<Span>) -> Properties<'_> {
    let Node::Scalar { tag, .. } = node else {
        panic!("expected a scalar, got: {node:?}");
    };
    let anchor_loc = node.anchor_loc().map(|loc| (loc.start, loc.end));
    let tag_loc = node.tag_loc().map(|loc| (loc.start, loc.end));
    assert_eq!(
        node.anchor().is_some(),
        anchor_loc.is_some(),
        "an anchor and its position come together: {node:?}"
    );
    (
        node.anchor().zip(anchor_loc),
        tag_loc.map(|loc| (tag.as_deref().expect("a written tag"), loc)),
    )
}

/// The values of the two entries of the root mapping of `input`.
fn two_values(input: &str) -> (Node<Span>, Node<Span>) {
    let docs = load(input).expect("the input loads");
    let Some(Node::Mapping { entries, .. }) = docs.first().map(|doc| &doc.root) else {
        panic!("expected a root mapping");
    };
    let [(_, first), (_, second)] = entries.as_slice() else {
        panic!("expected two entries, got: {entries:?}");
    };
    (first.clone(), second.clone())
}

const STR_TAG: &str = "tag:yaml.org,2002:str";

// In the last two rows a second property follows the first on the key's line
// and the value stands on the next line, so the first property waits in the
// slot of a collection that never opens before the scalar takes it.
#[rstest]
#[case::anchor("a: &x v\nb: w\n", Some(("x", (3, 5))), None)]
#[case::tag("a: !t v\nb: w\n", None, Some(("!t", (3, 5))))]
#[case::anchor_displaced_by_a_tag(
    "a: &x !!str\n  v\nb: w\n",
    Some(("x", (3, 5))),
    Some((STR_TAG, (6, 11)))
)]
#[case::tag_displaced_by_an_anchor(
    "a: !!str &x\n  v\nb: w\n",
    Some(("x", (9, 11))),
    Some((STR_TAG, (3, 8)))
)]
fn scalar_keeps_its_properties_and_the_next_node_gets_none(
    #[case] input: &str,
    #[case] anchor: Option<(&str, (u32, u32))>,
    #[case] tag: Option<(&str, (u32, u32))>,
) {
    let (first, second) = two_values(input);
    assert_eq!(properties(&first), (anchor, tag));
    assert_eq!(properties(&second), (None, None));
}
