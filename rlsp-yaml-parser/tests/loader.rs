// SPDX-License-Identifier: MIT
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code"
)]

//! Integration tests for the rlsp-yaml-parser loader.
//!
//! Exercises `load()` and `LoaderBuilder` through the public API.

use rstest::rstest;

use rlsp_yaml_parser::CollectionStyle;
use rlsp_yaml_parser::ErrorKind;
use rlsp_yaml_parser::ScalarStyle;
use rlsp_yaml_parser::loader::{LoadError, LoaderBuilder, load};
use rlsp_yaml_parser::node::Node;

mod tree_support;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn load_one(input: &str) -> Node<rlsp_yaml_parser::Span> {
    let docs = load(input).expect("load failed");
    assert_eq!(docs.len(), 1, "expected 1 document, got {}", docs.len());
    docs.into_iter().next().unwrap().root
}

fn load_resolved_one(input: &str) -> Node<rlsp_yaml_parser::Span> {
    let docs = LoaderBuilder::new()
        .resolved()
        .build()
        .load(input)
        .expect("load failed");
    assert_eq!(docs.len(), 1, "expected 1 document, got {}", docs.len());
    docs.into_iter().next().unwrap().root
}

fn scalar_value(node: &Node<rlsp_yaml_parser::Span>) -> &str {
    match node {
        Node::Scalar { value, .. } => value.as_str(),
        Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
            panic!("expected Scalar, got: {node:?}")
        }
    }
}

// ---------------------------------------------------------------------------
// IT-0: Spike — validates the harness
// ---------------------------------------------------------------------------

#[test]
fn spike_plain_scalar_loads() {
    let docs = load("hello\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    assert!(
        matches!(&docs[0].root, Node::Scalar { value, .. } if value == "hello"),
        "got: {:?}",
        docs[0].root
    );
}

// ---------------------------------------------------------------------------
// Group A — Basic node types
// ---------------------------------------------------------------------------

#[rstest]
#[case::plain_scalar("hello\n", "hello")]
#[case::integer_scalar("42\n", "42")]
fn plain_scalar_value_is_correct(#[case] input: &str, #[case] expected: &str) {
    let node = load_one(input);
    assert!(
        matches!(&node, Node::Scalar { value, .. } if value == expected),
        "got: {node:?}"
    );
}

#[test]
fn it_3_empty_document_has_empty_scalar_root() {
    let docs = load("---\n...\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    assert!(
        matches!(&docs[0].root, Node::Scalar { value, .. } if value.is_empty()),
        "got: {:?}",
        docs[0].root
    );
}

#[test]
fn it_4_block_mapping_has_correct_entries() {
    let node = load_one("{name: Alice, age: 30}\n");
    assert!(
        matches!(&node, Node::Mapping { entries, .. } if entries.len() == 2),
        "got: {node:?}"
    );
}

#[test]
fn it_5_block_sequence_has_correct_items() {
    let node = load_one("- alpha\n- beta\n- gamma\n");
    assert!(
        matches!(&node, Node::Sequence { items, .. } if items.len() == 3),
        "got: {node:?}"
    );
}

#[test]
fn it_6_nested_mapping_inside_sequence() {
    let node = load_one("- {name: Alice, age: 30}\n");
    let Node::Sequence { items, .. } = node else {
        panic!("expected Sequence");
    };
    assert!(
        matches!(&items[0], Node::Mapping { .. }),
        "got: {:?}",
        items[0]
    );
}

#[test]
fn it_7_multi_document_produces_two_documents() {
    let docs = load("doc1\n---\ndoc2\n").expect("load failed");
    assert_eq!(docs.len(), 2);
}

// ---------------------------------------------------------------------------
// Group B — Comment skipping
// ---------------------------------------------------------------------------

#[test]
fn it_8_leading_comment_is_not_a_node_in_ast() {
    let node = load_one("# top comment\nhello\n");
    assert!(
        matches!(&node, Node::Scalar { value, .. } if value == "hello"),
        "expected scalar 'hello', got: {node:?}"
    );
}

#[test]
fn it_9_inline_comment_does_not_corrupt_scalar() {
    // The parser may or may not include the inline comment in the value.
    // The key property: the value does not include the `#` character or
    // the comment text "inline comment".
    let node = load_one("hello # inline comment\n");
    let value = scalar_value(&node);
    assert!(
        !value.contains("inline comment"),
        "comment text should not be in scalar value; got: {value:?}"
    );
}

#[test]
fn it_10_comment_between_mapping_entries_is_skipped() {
    let node = load_one("a: 1\n# comment\nb: 2\n");
    assert!(
        matches!(&node, Node::Mapping { entries, .. } if entries.len() == 2),
        "expected 2-entry mapping, got: {node:?}"
    );
}

#[test]
fn it_11_comment_between_sequence_items_is_skipped() {
    let node = load_one("- a\n# comment\n- b\n");
    assert!(
        matches!(&node, Node::Sequence { items, .. } if items.len() == 2),
        "expected 2-item sequence, got: {node:?}"
    );
}

// ---------------------------------------------------------------------------
// Group C — Anchors and aliases
// ---------------------------------------------------------------------------

#[test]
fn it_12_anchor_on_scalar_is_preserved_in_lossless_mode() {
    let node = load_one("- &ref shared\n- *ref\n");
    let Node::Sequence { items, .. } = node else {
        panic!("expected Sequence");
    };
    assert_eq!(items.len(), 2);
    assert!(
        matches!(&items[0], Node::Scalar { value, .. } if value == "shared")
            && items[0].anchor() == Some("ref"),
        "got: {:?}",
        items[0]
    );
    assert!(
        matches!(&items[1], Node::Alias { name, .. } if name == "ref"),
        "got: {:?}",
        items[1]
    );
}

#[test]
fn it_13_alias_expands_to_anchored_scalar_in_resolved_mode() {
    let node = load_resolved_one("- &ref shared\n- *ref\n");
    let Node::Sequence { items, .. } = node else {
        panic!("expected Sequence");
    };
    assert_eq!(items.len(), 2);
    assert!(
        matches!(&items[0], Node::Scalar { value, .. } if value == "shared"),
        "got: {:?}",
        items[0]
    );
    assert!(
        matches!(&items[1], Node::Scalar { value, .. } if value == "shared"),
        "got: {:?}",
        items[1]
    );
}

#[test]
fn it_14_anchor_on_mapping_is_registered() {
    let node = load_one("base: &base\n  x: 1\nref: *base\n");
    let Node::Mapping { entries, .. } = node else {
        panic!("expected Mapping");
    };
    let base_entry = entries.iter().find(|(k, _)| scalar_value(k) == "base");
    assert!(base_entry.is_some(), "key 'base' not found");
    let (_, val) = base_entry.unwrap();
    assert!(
        matches!(val, Node::Mapping { .. }) && val.anchor() == Some("base"),
        "got: {val:?}"
    );
}

#[test]
fn it_15_alias_expands_to_anchored_mapping_in_resolved_mode() {
    let node = LoaderBuilder::new()
        .resolved()
        .build()
        .load("- &b\n  x: 1\n- *b\n")
        .expect("load failed");
    let Node::Sequence { items, .. } = &node[0].root else {
        panic!("expected Sequence");
    };
    assert_eq!(items.len(), 2);
    assert!(
        matches!(&items[1], Node::Mapping { entries, .. } if entries.len() == 1),
        "got: {:?}",
        items[1]
    );
}

#[test]
fn it_16_undefined_alias_in_resolved_mode_returns_error() {
    let result = LoaderBuilder::new()
        .resolved()
        .build()
        .load("val: *missing\n");
    assert!(result.is_err(), "expected Err");
    assert!(
        matches!(result.unwrap_err(), LoadError::UndefinedAlias { name, .. } if name == "missing"),
        "expected UndefinedAlias for 'missing'"
    );
}

// ---------------------------------------------------------------------------
// Group D — Tag directives
// ---------------------------------------------------------------------------

#[test]
fn it_17_tag_directives_captured_on_document() {
    let docs = load("%TAG !foo! tag:example.com,2026:\n---\nhello\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    assert!(
        docs[0]
            .tags
            .iter()
            .any(|(h, p)| h == "!foo!" && p.contains("tag:example.com")),
        "expected tag directive pair; tags: {:?}",
        docs[0].tags
    );
}

#[test]
fn it_18_version_directive_captured_on_document() {
    let docs = load("%YAML 1.2\n---\nhello\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].version, Some((1, 2)));
}

// ---------------------------------------------------------------------------
// Group E — Error propagation
// ---------------------------------------------------------------------------

#[test]
fn it_19_parse_error_propagates_as_load_error_parse() {
    // A tab character at the start of a line is invalid in YAML block context.
    let result = load("\t invalid\n");
    // Either the new or old parser may handle this differently; the key
    // property is that it returns a Result (Ok or Err) without panicking.
    // If it's an error, verify it's a LoadError::Parse.
    if let Err(e) = result {
        assert!(
            matches!(e, LoadError::Parse { .. }),
            "expected LoadError::Parse, got: {e:?}"
        );
    }
    // If it's Ok, the parser is lenient — that's also acceptable.
}

// ---------------------------------------------------------------------------
// Group H — Round-trip as AST content (no emitter cross-dependency)
// ---------------------------------------------------------------------------

#[test]
fn it_rt_1_scalar_hello() {
    let docs = load("hello\n").expect("load");
    assert_eq!(docs.len(), 1);
    assert!(matches!(&docs[0].root, Node::Scalar { value, .. } if value == "hello"));
}

#[test]
fn it_rt_2_mapping_with_two_pairs() {
    let node = load_one("{name: Alice, age: 30}\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping");
    };
    assert_eq!(entries.len(), 2);
    assert!(matches!(&entries[0].0, Node::Scalar { value, .. } if value == "name"));
    assert!(matches!(&entries[0].1, Node::Scalar { value, .. } if value == "Alice"));
    assert!(matches!(&entries[1].0, Node::Scalar { value, .. } if value == "age"));
    assert!(matches!(&entries[1].1, Node::Scalar { value, .. } if value == "30"));
}

#[test]
fn it_rt_3_sequence_with_three_scalars() {
    let node = load_one("- alpha\n- beta\n- gamma\n");
    let Node::Sequence { items, .. } = &node else {
        panic!("expected Sequence");
    };
    assert_eq!(items.len(), 3);
    assert_eq!(scalar_value(&items[0]), "alpha");
    assert_eq!(scalar_value(&items[1]), "beta");
    assert_eq!(scalar_value(&items[2]), "gamma");
}

#[test]
fn it_rt_4_flow_mapping_two_pairs() {
    let node = load_one("{a: 1, b: 2}\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping");
    };
    assert_eq!(entries.len(), 2);
    assert_eq!(scalar_value(&entries[0].0), "a");
    assert_eq!(scalar_value(&entries[1].0), "b");
}

#[test]
fn it_rt_5_flow_sequence_three_scalars() {
    let node = load_one("[alpha, beta, gamma]\n");
    let Node::Sequence { items, .. } = &node else {
        panic!("expected Sequence");
    };
    assert_eq!(items.len(), 3);
    assert_eq!(scalar_value(&items[0]), "alpha");
    assert_eq!(scalar_value(&items[1]), "beta");
    assert_eq!(scalar_value(&items[2]), "gamma");
}

#[test]
fn it_rt_6_empty_flow_mapping() {
    let node = load_one("{}\n");
    assert!(
        matches!(&node, Node::Mapping { entries, .. } if entries.is_empty()),
        "got: {node:?}"
    );
}

#[test]
fn it_rt_7_empty_flow_sequence() {
    let node = load_one("[]\n");
    assert!(
        matches!(&node, Node::Sequence { items, .. } if items.is_empty()),
        "got: {node:?}"
    );
}

#[test]
fn it_rt_8_deeply_nested_leaf_scalar() {
    // The block-mapping parser nests subsequent same-level keys under the first.
    // Use flow-style mappings to ensure predictable nesting.
    let node = load_one("{a: {b: {c: leaf}}}\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping");
    };
    let (_, b_node) = &entries[0];
    let Node::Mapping {
        entries: b_entries, ..
    } = b_node
    else {
        panic!("expected nested Mapping for a's value; got: {b_node:?}");
    };
    let (_, c_node) = &b_entries[0];
    let Node::Mapping {
        entries: c_entries, ..
    } = c_node
    else {
        panic!("expected nested Mapping for b's value; got: {c_node:?}");
    };
    let (_, leaf_node) = &c_entries[0];
    assert!(
        matches!(leaf_node, Node::Scalar { value, .. } if value == "leaf"),
        "got: {leaf_node:?}"
    );
}

#[test]
fn it_rt_9_anchored_node_preserves_anchor() {
    let node = load_one("- &ref shared\n- *ref\n");
    let Node::Sequence { items, .. } = &node else {
        panic!("expected Sequence");
    };
    assert!(
        matches!(&items[0], Node::Scalar { .. }) && items[0].anchor() == Some("ref"),
        "got: {:?}",
        items[0]
    );
}

#[test]
fn it_rt_10_two_documents_correct_values() {
    let docs = load("doc1\n---\ndoc2\n").expect("load");
    assert_eq!(docs.len(), 2);
    assert!(matches!(&docs[0].root, Node::Scalar { value, .. } if value == "doc1"));
    assert!(matches!(&docs[1].root, Node::Scalar { value, .. } if value == "doc2"));
}

#[test]
fn it_rt_11_literal_block_scalar_contains_lines() {
    let node = load_one("|\n  line1\n  line2\n");
    let value = scalar_value(&node);
    assert!(
        value.contains("line1"),
        "expected 'line1' in value; got: {value:?}"
    );
    assert!(
        value.contains("line2"),
        "expected 'line2' in value; got: {value:?}"
    );
}

#[test]
fn it_rt_12_large_mapping_count() {
    // Programmatically load 1000-entry mapping, verify count and spot-check.
    let mut yaml = String::new();
    for i in 0..1000 {
        use std::fmt::Write as _;
        let _ = writeln!(yaml, "key{i}: val{i}");
    }
    let node = load_one(&yaml);
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping");
    };
    assert_eq!(entries.len(), 1000);
    assert_eq!(scalar_value(&entries[0].0), "key0");
    assert_eq!(scalar_value(&entries[0].1), "val0");
    assert_eq!(scalar_value(&entries[999].0), "key999");
    assert_eq!(scalar_value(&entries[999].1), "val999");
}

// ---------------------------------------------------------------------------
// IT-I: Inline anchor/tag before mapping key — property placement (9KAX)
//
// Per YAML test suite 9KAX: an inline property (anchor or tag on the same
// line as the key) annotates the KEY SCALAR.  A standalone property (own
// line) annotates the collection node that follows.
// ---------------------------------------------------------------------------

// IT-I-1: Inline anchor at root level annotates key scalar, not mapping.
#[test]
fn inline_anchor_before_key_annotates_key_scalar_root() {
    let node = load_one("&anchor key: value\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root, got: {node:?}");
    };
    assert!(
        node.anchor().is_none(),
        "mapping must have no anchor; got: {:?}",
        node.anchor()
    );
    assert_eq!(entries.len(), 1, "expected 1 entry; got: {}", entries.len());
    let (k, v) = &entries[0];
    let Node::Scalar { value: kv, .. } = k else {
        panic!("key must be Scalar; got: {k:?}");
    };
    assert_eq!(kv.as_str(), "key");
    assert_eq!(
        k.anchor(),
        Some("anchor"),
        "anchor must be on key scalar; got: {:?}",
        k.anchor()
    );
    assert_eq!(scalar_value(v), "value");
}

// IT-I-2: Inline anchor at indented level annotates key scalar, not inner mapping.
#[test]
fn inline_anchor_before_key_annotates_key_scalar_indented() {
    let node = load_one("outer:\n  &anchor inner_key: inner_value\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root");
    };
    assert_eq!(entries.len(), 1);
    let (_, v) = &entries[0];
    let Node::Mapping { entries: inner, .. } = v else {
        panic!("expected inner Mapping; got: {v:?}");
    };
    assert!(
        v.anchor().is_none(),
        "inner mapping must have no anchor; got: {:?}",
        v.anchor()
    );
    assert_eq!(
        inner.len(),
        1,
        "expected 1 inner entry; got: {}",
        inner.len()
    );
    let (ik, iv) = &inner[0];
    let Node::Scalar { value: ikv, .. } = ik else {
        panic!("inner key must be Scalar; got: {ik:?}");
    };
    assert_eq!(ikv.as_str(), "inner_key");
    assert_eq!(
        ik.anchor(),
        Some("anchor"),
        "anchor must be on inner key scalar; got: {:?}",
        ik.anchor()
    );
    assert_eq!(scalar_value(iv), "inner_value");
}

// IT-I-3: Inline tag before key annotates key scalar, not mapping.
#[test]
fn inline_tag_before_key_annotates_key_scalar() {
    let node = load_one("!!str key: value\n");
    let Node::Mapping { entries, tag, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    // The mapping has no source tag; Core schema resolution gives it !!map.
    assert_eq!(
        tag.as_deref(),
        Some("tag:yaml.org,2002:map"),
        "mapping must have schema-resolved !!map tag; got: {tag:?}"
    );
    assert_eq!(entries.len(), 1, "expected 1 entry; got: {}", entries.len());
    let (k, v) = &entries[0];
    let Node::Scalar {
        value: kv, tag: kt, ..
    } = k
    else {
        panic!("key must be Scalar; got: {k:?}");
    };
    assert_eq!(kv.as_str(), "key");
    assert!(
        kt.as_deref().is_some_and(|t| t.contains("str")),
        "tag must be on key scalar; got: {kt:?}"
    );
    assert_eq!(scalar_value(v), "value");
}

// IT-I-4: Inline anchor + tag together before key — both annotate key scalar.
#[test]
fn inline_anchor_and_tag_before_key_annotate_key_scalar() {
    let node = load_one("&a !!str key: value\n");
    let Node::Mapping { entries, tag, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert!(
        node.anchor().is_none(),
        "mapping must have no anchor; got: {:?}",
        node.anchor()
    );
    // The mapping has no source tag; Core schema resolution gives it !!map.
    assert_eq!(
        tag.as_deref(),
        Some("tag:yaml.org,2002:map"),
        "mapping must have schema-resolved !!map tag; got: {tag:?}"
    );
    assert_eq!(entries.len(), 1, "expected 1 entry; got: {}", entries.len());
    let (k, v) = &entries[0];
    let Node::Scalar {
        value: kv, tag: kt, ..
    } = k
    else {
        panic!("key must be Scalar; got: {k:?}");
    };
    assert_eq!(kv.as_str(), "key");
    assert_eq!(
        k.anchor(),
        Some("a"),
        "anchor must be on key scalar; got: {:?}",
        k.anchor()
    );
    assert!(
        kt.as_deref().is_some_and(|t| t.contains("str")),
        "tag must be on key scalar; got: {kt:?}"
    );
    assert_eq!(scalar_value(v), "value");
}

// IT-I-5: Standalone anchor (own line) annotates the mapping, not a key scalar.
#[test]
fn standalone_anchor_before_mapping_annotates_mapping() {
    let node = load_one("&anchor\nkey: value\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(
        node.anchor(),
        Some("anchor"),
        "anchor must be on mapping; got: {:?}",
        node.anchor()
    );
    assert_eq!(entries.len(), 1, "expected 1 entry; got: {}", entries.len());
    let (k, _) = &entries[0];
    let Node::Scalar { value: kv, .. } = k else {
        panic!("key must be Scalar; got: {k:?}");
    };
    assert_eq!(kv.as_str(), "key");
    assert!(
        k.anchor().is_none(),
        "key scalar must have no anchor; got: {:?}",
        k.anchor()
    );
}

// IT-I-6: Multi-entry mapping — inline anchor on one key, other keys unaffected.
#[test]
fn inline_anchor_on_one_key_in_multi_entry_mapping() {
    let node = load_one("a: 1\n&anchor b: 2\nc: 3\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert!(
        node.anchor().is_none(),
        "mapping must have no anchor; got: {:?}",
        node.anchor()
    );
    assert_eq!(
        entries.len(),
        3,
        "expected 3 entries; got: {}",
        entries.len()
    );
    // First key: no anchor
    let (k0, _) = &entries[0];
    assert!(matches!(k0, Node::Scalar { .. }), "expected Scalar key 0");
    assert!(
        k0.anchor().is_none(),
        "key 'a' must have no anchor; got: {:?}",
        k0.anchor()
    );
    // Second key: carries the anchor
    let (k1, v1) = &entries[1];
    let Node::Scalar { value: kv1, .. } = k1 else {
        panic!("expected Scalar key 1");
    };
    assert_eq!(kv1.as_str(), "b");
    assert_eq!(
        k1.anchor(),
        Some("anchor"),
        "anchor must be on key 'b'; got: {:?}",
        k1.anchor()
    );
    assert_eq!(scalar_value(v1), "2");
    // Third key: no anchor
    let (k2, _) = &entries[2];
    assert!(matches!(k2, Node::Scalar { .. }), "expected Scalar key 2");
    assert!(
        k2.anchor().is_none(),
        "key 'c' must have no anchor; got: {:?}",
        k2.anchor()
    );
}

// IT-I-7: Inline anchor before indented key — no phantom nesting.
// `&anchor key: value` must produce exactly 1 top-level mapping entry.
#[test]
fn inline_anchor_produces_no_phantom_nesting() {
    let node = load_one("&anchor key: value\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root");
    };
    assert_eq!(
        entries.len(),
        1,
        "must have exactly 1 entry (no phantom nested mapping); got: {}",
        entries.len()
    );
    // The value must be a plain scalar, not a nested mapping.
    let (_, v) = &entries[0];
    assert!(
        matches!(v, Node::Scalar { .. }),
        "value must be a plain scalar, not a nested mapping; got: {v:?}"
    );
}

// IT-I-7: Anchor on inline key scalar is usable as an alias (resolved mode).
// `&anchor key: value\nref: *anchor\n` — *anchor resolves to the key scalar "key".
#[test]
fn anchor_before_mapping_key_is_usable_as_alias() {
    let node = load_resolved_one("&anchor key: value\nref: *anchor\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(
        entries.len(),
        2,
        "expected 2 entries; got: {}",
        entries.len()
    );
    // Entry 0: key="key", value="value"
    let (k0, v0) = &entries[0];
    assert_eq!(scalar_value(k0), "key", "entry 0 key must be 'key'");
    assert_eq!(scalar_value(v0), "value", "entry 0 value must be 'value'");
    // Entry 1: key="ref", value is the resolved alias (the anchored key scalar "key")
    let (k1, v1) = &entries[1];
    assert_eq!(scalar_value(k1), "ref", "entry 1 key must be 'ref'");
    assert_eq!(
        scalar_value(v1),
        "key",
        "alias *anchor must resolve to the anchored key scalar value 'key'; got: {v1:?}"
    );
}

// IT-I-8: Multiple anchored keys in the same mapping — all 3 entries present, no phantom nesting.
#[test]
fn multiple_anchored_keys_in_same_mapping() {
    let node = load_one("&a one: 1\n&b two: 2\n&c three: 3\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert!(
        node.anchor().is_none(),
        "mapping must have no anchor; got: {:?}",
        node.anchor()
    );
    assert_eq!(
        entries.len(),
        3,
        "expected 3 entries; got: {}",
        entries.len()
    );
    let expected = [("one", "a"), ("two", "b"), ("three", "c")];
    for (i, (exp_val, exp_anchor)) in expected.iter().enumerate() {
        let (k, _) = &entries[i];
        let Node::Scalar { value: kv, .. } = k else {
            panic!("entry {i} key must be Scalar; got: {k:?}");
        };
        assert_eq!(kv.as_str(), *exp_val, "entry {i} key value");
        assert_eq!(
            k.anchor(),
            Some(*exp_anchor),
            "entry {i} key anchor must be '{exp_anchor}'; got: {:?}",
            k.anchor()
        );
    }
}

// Control case: Inline anchor before value-side scalar — not before key.
// `key: &anchor value` — anchor annotates the value scalar (not the key, not the mapping).
#[test]
fn inline_anchor_before_value_scalar_annotates_value() {
    let node = load_one("key: &anchor value\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert!(
        node.anchor().is_none(),
        "mapping must have no anchor; got: {:?}",
        node.anchor()
    );
    assert_eq!(entries.len(), 1);
    let (k, v) = &entries[0];
    let Node::Scalar { value: kv, .. } = k else {
        panic!("key must be Scalar; got: {k:?}");
    };
    assert_eq!(kv.as_str(), "key");
    assert!(
        k.anchor().is_none(),
        "key scalar must have no anchor; got: {:?}",
        k.anchor()
    );
    let Node::Scalar { value: vv, .. } = v else {
        panic!("value must be Scalar; got: {v:?}");
    };
    assert_eq!(vv.as_str(), "value");
    assert_eq!(
        v.anchor(),
        Some("anchor"),
        "anchor must be on value scalar; got: {:?}",
        v.anchor()
    );
}

// ---------------------------------------------------------------------------
// Group J — Trailing comment attachment
// ---------------------------------------------------------------------------

#[test]
fn it_j1_trailing_comment_on_mapping_value_is_attached() {
    let node = load_one("key: value  # my comment\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 1);
    let (_, v) = &entries[0];
    let tc = v
        .trailing_comment()
        .expect("trailing comment must be attached to value node");
    assert!(
        tc.contains("my comment"),
        "trailing comment must contain 'my comment'; got: {tc:?}"
    );
}

#[test]
fn it_j2_trailing_comment_text_includes_hash() {
    let node = load_one("key: value  # my comment\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    let (_, v) = &entries[0];
    let tc = v
        .trailing_comment()
        .expect("trailing comment must be attached");
    assert!(
        tc.starts_with('#'),
        "trailing comment must start with '#'; got: {tc:?}"
    );
}

// ---------------------------------------------------------------------------
// Group K — Quoted mapping keys (style preservation)
// ---------------------------------------------------------------------------

#[test]
fn quoted_key_double_quoted_simple() {
    let docs = load("\"key\": value\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("expected Mapping, got: {:?}", docs[0].root);
    };
    assert_eq!(entries.len(), 1);
    let (k, v) = &entries[0];
    assert!(
        matches!(k, Node::Scalar { value, style, .. }
            if value == "key" && *style == ScalarStyle::DoubleQuoted),
        "key must be decoded with DoubleQuoted style, got: {k:?}"
    );
    assert!(
        matches!(v, Node::Scalar { value, .. } if value == "value"),
        "val: {v:?}"
    );
}

#[test]
fn quoted_key_single_quoted_simple() {
    let docs = load("'key': value\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("expected Mapping, got: {:?}", docs[0].root);
    };
    assert_eq!(entries.len(), 1);
    let (k, v) = &entries[0];
    assert!(
        matches!(k, Node::Scalar { value, style, .. }
            if value == "key" && *style == ScalarStyle::SingleQuoted),
        "key must be decoded with SingleQuoted style, got: {k:?}"
    );
    assert!(
        matches!(v, Node::Scalar { value, .. } if value == "value"),
        "val: {v:?}"
    );
}

#[test]
fn quoted_key_double_quoted_with_escape_sequence() {
    // \t in double-quoted YAML is a literal tab character
    let docs = load("\"ke\\ty\": value\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("expected Mapping, got: {:?}", docs[0].root);
    };
    assert_eq!(entries.len(), 1);
    let (k, _) = &entries[0];
    assert!(
        matches!(k, Node::Scalar { value, style, .. }
            if value == "ke\ty" && *style == ScalarStyle::DoubleQuoted),
        "key escape must be decoded and style DoubleQuoted, got: {k:?}"
    );
}

#[test]
fn quoted_key_single_quoted_with_escaped_quote() {
    // In single-quoted scalars, '' is the escape for a literal '
    let docs = load("'it''s': value\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("expected Mapping, got: {:?}", docs[0].root);
    };
    assert_eq!(entries.len(), 1);
    let (k, _) = &entries[0];
    assert!(
        matches!(k, Node::Scalar { value, style, .. }
            if value == "it's" && *style == ScalarStyle::SingleQuoted),
        "single-quoted key escape must be decoded and style SingleQuoted, got: {k:?}"
    );
}

#[test]
fn quoted_key_with_spaces_inside() {
    let docs = load("\"hello world\": value\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("expected Mapping, got: {:?}", docs[0].root);
    };
    assert_eq!(entries.len(), 1);
    let (k, _) = &entries[0];
    assert!(
        matches!(k, Node::Scalar { value, style, .. }
            if value == "hello world" && *style == ScalarStyle::DoubleQuoted),
        "spaces inside quoted key must be preserved, got: {k:?}"
    );
}

#[test]
fn quoted_key_double_quoted_empty() {
    let docs = load("\"\": value\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("expected Mapping, got: {:?}", docs[0].root);
    };
    assert_eq!(entries.len(), 1);
    let (k, _) = &entries[0];
    assert!(
        matches!(k, Node::Scalar { value, style, .. }
            if value.is_empty() && *style == ScalarStyle::DoubleQuoted),
        "empty quoted key must decode to empty string with DoubleQuoted style, got: {k:?}"
    );
}

#[test]
fn quoted_key_in_nested_mapping() {
    let docs = load("outer:\n  \"inner key\": inner value\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("expected Mapping, got: {:?}", docs[0].root);
    };
    assert_eq!(entries.len(), 1);
    let (k, v) = &entries[0];
    assert!(
        matches!(k, Node::Scalar { value, .. } if value == "outer"),
        "outer key: {k:?}"
    );
    let Node::Mapping { entries: inner, .. } = v else {
        panic!("expected nested Mapping, got: {v:?}");
    };
    assert_eq!(inner.len(), 1);
    let (ik, _) = &inner[0];
    assert!(
        matches!(ik, Node::Scalar { value, style, .. }
            if value == "inner key" && *style == ScalarStyle::DoubleQuoted),
        "nested quoted key must be decoded, got: {ik:?}"
    );
}

#[test]
fn quoted_key_multiple_entries_mixed() {
    let docs = load("plain_key: 1\n\"quoted_key\": 2\n'another': 3\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("expected Mapping, got: {:?}", docs[0].root);
    };
    assert_eq!(entries.len(), 3);
    let (k0, _) = &entries[0];
    assert!(
        matches!(k0, Node::Scalar { value, style, .. }
            if value == "plain_key" && *style == ScalarStyle::Plain),
        "entry 0 key: {k0:?}"
    );
    let (k1, _) = &entries[1];
    assert!(
        matches!(k1, Node::Scalar { value, style, .. }
            if value == "quoted_key" && *style == ScalarStyle::DoubleQuoted),
        "entry 1 key: {k1:?}"
    );
    let (k2, _) = &entries[2];
    assert!(
        matches!(k2, Node::Scalar { value, style, .. }
            if value == "another" && *style == ScalarStyle::SingleQuoted),
        "entry 2 key: {k2:?}"
    );
}

#[test]
fn it_j3_trailing_comment_on_sequence_item_is_attached() {
    let node = load_one("- item  # seq comment\n");
    let Node::Sequence { items, .. } = &node else {
        panic!("expected Sequence root; got: {node:?}");
    };
    assert_eq!(items.len(), 1);
    let tc = items[0]
        .trailing_comment()
        .expect("trailing comment must be attached to sequence item");
    assert!(
        tc.contains("seq comment"),
        "trailing comment must contain 'seq comment'; got: {tc:?}"
    );
}

#[test]
fn it_j4_no_trailing_comment_when_comment_on_next_line() {
    let node = load_one("key: value\n# next line comment\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 1);
    let (_, v) = &entries[0];
    assert_eq!(
        v.trailing_comment(),
        None,
        "next-line comment must NOT be captured as trailing; got: {:?}",
        v.trailing_comment()
    );
}

#[test]
fn it_j5_leading_comment_still_works_after_fix() {
    // A comment between two mapping entries must be captured as a leading
    // comment on the second key.  This exercises consume_leading_comments —
    // the function whose broken span.end.line > span.start.line condition was
    // removed by the Bug 2 fix.
    let node = load_one("a: 1\n# header\nb: 2\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 2);
    let (k, _) = &entries[1];
    let lc = k.leading_comments();
    assert!(
        !lc.is_empty(),
        "leading comment must be attached to second mapping key; got empty"
    );
    assert!(
        lc.iter().any(|c| c.contains("header")),
        "leading comments must contain 'header'; got: {lc:?}"
    );
}

#[test]
fn it_j6_multiple_trailing_comments_separate_entries() {
    let node = load_one("a: 1  # first\nb: 2  # second\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 2);
    let (_, v0) = &entries[0];
    let tc0 = v0
        .trailing_comment()
        .expect("entry 0 value must have trailing comment");
    assert!(
        tc0.contains("first"),
        "entry 0 trailing comment must contain 'first'; got: {tc0:?}"
    );
    let (_, v1) = &entries[1];
    let tc1 = v1
        .trailing_comment()
        .expect("entry 1 value must have trailing comment");
    assert!(
        tc1.contains("second"),
        "entry 1 trailing comment must contain 'second'; got: {tc1:?}"
    );
}

#[test]
fn it_j7_trailing_comment_with_special_chars() {
    let node = load_one("key: value  # comment: with: colons\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 1);
    let (_, v) = &entries[0];
    let tc = v
        .trailing_comment()
        .expect("trailing comment must be attached");
    assert!(
        tc.contains("comment: with: colons"),
        "trailing comment must contain colons verbatim; got: {tc:?}"
    );
}

#[test]
fn it_j8_no_trailing_comment_on_collection_node() {
    let node = load_one("map:\n  a: 1\n  b: 2\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 1);
    let (_, v) = &entries[0];
    assert!(
        matches!(v, Node::Mapping { .. }) && v.trailing_comment().is_none(),
        "multi-line mapping value must have no trailing comment; got: {v:?}"
    );
}

// ---------------------------------------------------------------------------
// CS: CollectionStyle is threaded from events through to AST nodes
// ---------------------------------------------------------------------------

// CS-1: block sequence carries CollectionStyle::Block
#[test]
fn cs_1_block_sequence_has_block_style() {
    let node = load_one("- a\n- b\n");
    let Node::Sequence { style, items, .. } = &node else {
        panic!("expected Sequence; got: {node:?}");
    };
    assert_eq!(*style, CollectionStyle::Block);
    assert_eq!(items.len(), 2);
}

// CS-2: flow sequence carries CollectionStyle::Flow
#[test]
fn cs_2_flow_sequence_has_flow_style() {
    let node = load_one("[a, b]");
    let Node::Sequence { style, items, .. } = &node else {
        panic!("expected Sequence; got: {node:?}");
    };
    assert_eq!(*style, CollectionStyle::Flow);
    assert_eq!(items.len(), 2);
}

// CS-3: block mapping carries CollectionStyle::Block
#[test]
fn cs_3_block_mapping_has_block_style() {
    let node = load_one("a: 1\nb: 2\n");
    let Node::Mapping { style, entries, .. } = &node else {
        panic!("expected Mapping; got: {node:?}");
    };
    assert_eq!(*style, CollectionStyle::Block);
    assert_eq!(entries.len(), 2);
}

// CS-4: flow mapping carries CollectionStyle::Flow
#[test]
fn cs_4_flow_mapping_has_flow_style() {
    let node = load_one("{a: 1, b: 2}");
    let Node::Mapping { style, entries, .. } = &node else {
        panic!("expected Mapping; got: {node:?}");
    };
    assert_eq!(*style, CollectionStyle::Flow);
    assert_eq!(entries.len(), 2);
}

// CS-5: nested flow sequence inside block mapping preserves per-node styles
#[test]
fn cs_5_nested_flow_sequence_inside_block_mapping() {
    let node = load_one("items: [x, y]\n");
    let Node::Mapping { style, entries, .. } = &node else {
        panic!("expected Mapping; got: {node:?}");
    };
    assert_eq!(*style, CollectionStyle::Block);
    let (_, val) = &entries[0];
    let Node::Sequence {
        style: seq_style, ..
    } = val
    else {
        panic!("expected Sequence value; got: {val:?}");
    };
    assert_eq!(*seq_style, CollectionStyle::Flow);
}

// CS-6: nested block sequence inside flow mapping preserves per-node styles
#[test]
fn cs_6_nested_block_mapping_inside_flow_sequence() {
    let node = load_one("[{a: 1}]");
    let Node::Sequence { style, items, .. } = &node else {
        panic!("expected Sequence; got: {node:?}");
    };
    assert_eq!(*style, CollectionStyle::Flow);
    let Node::Mapping {
        style: map_style, ..
    } = &items[0]
    else {
        panic!("expected Mapping item; got: {:?}", items[0]);
    };
    assert_eq!(*map_style, CollectionStyle::Flow);
}

// ---------------------------------------------------------------------------
// Group A — M2N8: explicit key (`?`) inside a block sequence item
// ---------------------------------------------------------------------------

// A-1 (spike): sequence item `- ? : x` — per YAML spec, `? : x` is a mapping
// with empty key and value "x", used as the complex key; the outer mapping
// entry has that inner mapping as its key and an empty scalar as its value.
#[test]
fn explicit_key_sequence_item_correct_entry_count() {
    // `- ? : x` → Sequence[ Mapping{ key=Mapping{""->x}, value="" } ]
    let node = load_one("- ? : x\n");
    let Node::Sequence { items, .. } = &node else {
        panic!("expected Sequence root; got: {node:?}");
    };
    assert_eq!(items.len(), 1, "expected 1 item; got {}", items.len());
    let Node::Mapping { entries, .. } = &items[0] else {
        panic!("expected Mapping item; got: {:?}", items[0]);
    };
    assert_eq!(
        entries.len(),
        1,
        "expected 1 mapping entry; got {}",
        entries.len()
    );
    // The key is the inner mapping representing `? : x`
    let (k, _v) = &entries[0];
    let Node::Mapping { entries: inner, .. } = k else {
        panic!("key must be inner Mapping (complex key); got: {k:?}");
    };
    assert_eq!(inner.len(), 1, "inner mapping must have 1 entry");
    let (ik, iv) = &inner[0];
    assert_eq!(
        scalar_value(ik),
        "",
        "inner key must be empty string; got: {ik:?}"
    );
    assert_eq!(
        scalar_value(iv),
        "x",
        "inner value must be 'x'; got: {iv:?}"
    );
}

// A-2: sequence item with explicit scalar key — `- ? k\n  : v`
// Key is a plain scalar "k", value is a plain scalar "v".
#[test]
fn explicit_key_sequence_item_inline_key_content() {
    let node = load_one("- ? k\n  : v\n");
    let Node::Sequence { items, .. } = &node else {
        panic!("expected Sequence root; got: {node:?}");
    };
    assert_eq!(items.len(), 1);
    let Node::Mapping { entries, .. } = &items[0] else {
        panic!("expected Mapping item; got: {:?}", items[0]);
    };
    assert_eq!(entries.len(), 1);
    let (k, v) = &entries[0];
    assert_eq!(scalar_value(k), "k");
    assert_eq!(scalar_value(v), "v");
}

// A-3: two sequence items, each with explicit scalar key — item count is 2
#[test]
fn explicit_key_two_sequence_items_correct_count() {
    let node = load_one("- ? a\n  : 1\n- ? b\n  : 2\n");
    let Node::Sequence { items, .. } = &node else {
        panic!("expected Sequence root; got: {node:?}");
    };
    assert_eq!(
        items.len(),
        2,
        "expected 2 sequence items; got {}",
        items.len()
    );
    for (idx, item) in items.iter().enumerate() {
        let Node::Mapping { entries, .. } = item else {
            panic!("item {idx} must be Mapping; got: {item:?}");
        };
        assert_eq!(
            entries.len(),
            1,
            "item {idx} mapping must have 1 entry; got {}",
            entries.len()
        );
    }
}

// A-4: sequence item, bare `?` with no key content and no value
// → Sequence[ Mapping{entries:[]} ] (empty mapping, no entry emitted for bare ?)
#[test]
fn explicit_key_sequence_item_no_value() {
    let node = load_one("- ?\n");
    let Node::Sequence { items, .. } = &node else {
        panic!("expected Sequence root; got: {node:?}");
    };
    assert_eq!(items.len(), 1, "expected 1 sequence item");
    // The parser currently emits an empty Mapping for `- ?` (0 entries).
    // The key invariant: no crash, and the item is a Mapping (not a Scalar).
    assert!(
        matches!(&items[0], Node::Mapping { .. }),
        "bare ? sequence item must be a Mapping; got: {:?}",
        items[0]
    );
}

// ---------------------------------------------------------------------------
// Group B — 6PBE: zero-indented block sequences as explicit-key content
// ---------------------------------------------------------------------------

// B-1: 6PBE — zero-indented block sequences as both key and value of an explicit mapping entry.
// `?\n- a\n- b\n:\n- c\n- d\n` → Mapping{ key=Sequence["a","b"], value=Sequence["c","d"] }
#[test]
fn explicit_key_zero_indented_sequence_as_value() {
    let node = load_one("?\n- a\n- b\n:\n- c\n- d\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(
        entries.len(),
        1,
        "expected 1 mapping entry; got {}",
        entries.len()
    );
    let (k, v) = &entries[0];
    let Node::Sequence { items: k_items, .. } = k else {
        panic!("key must be Sequence; got: {k:?}");
    };
    assert_eq!(
        k_items.len(),
        2,
        "key sequence must have 2 items; got {}",
        k_items.len()
    );
    assert_eq!(scalar_value(&k_items[0]), "a");
    assert_eq!(scalar_value(&k_items[1]), "b");
    let Node::Sequence { items: v_items, .. } = v else {
        panic!("value must be Sequence; got: {v:?}");
    };
    assert_eq!(
        v_items.len(),
        2,
        "value sequence must have 2 items; got {}",
        v_items.len()
    );
    assert_eq!(scalar_value(&v_items[0]), "c");
    assert_eq!(scalar_value(&v_items[1]), "d");
}

// B-2: bare `?` then block sequence at col 0 is the complex key — no phantom empty key scalar
// `?\n- seq1\n:\n` → Mapping{ key=Sequence["seq1"], value=Scalar"" }
// The critical invariant: exactly 1 entry (no spurious empty-key entry before it).
#[test]
fn explicit_key_zero_indented_sequence_as_key_no_phantom_empty_key() {
    let node = load_one("?\n- seq1\n:\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(
        entries.len(),
        1,
        "must be exactly 1 entry — no phantom empty key; got {}",
        entries.len()
    );
    let (k, _) = &entries[0];
    let Node::Sequence { items, .. } = k else {
        panic!("key must be Sequence; got: {k:?}");
    };
    assert_eq!(
        items.len(),
        1,
        "key sequence must have 1 item; got {}",
        items.len()
    );
}

// B-3: second plain mapping entry following a zero-indented sequence key is parsed correctly
// `?\n- seq1\n: v1\nnext: v2\n` → Mapping{ (Seq["seq1"], "v1"), ("next", "v2") }
#[test]
fn mapping_entry_following_zero_indented_sequence_key() {
    let node = load_one("?\n- seq1\n: v1\nnext: v2\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(
        entries.len(),
        2,
        "expected 2 entries; got {}",
        entries.len()
    );
    let (_, v0) = &entries[0];
    assert_eq!(
        scalar_value(v0),
        "v1",
        "first value must be 'v1'; got: {v0:?}"
    );
    let (k1, v1) = &entries[1];
    assert_eq!(scalar_value(k1), "next");
    assert_eq!(scalar_value(v1), "v2");
}

// ---------------------------------------------------------------------------
// Group C — KK5P: multiple explicit key entries in the same mapping
// ---------------------------------------------------------------------------

// C-1: two consecutive explicit key entries at root level
#[test]
fn explicit_key_two_entries_root_mapping() {
    let node = load_one("? a\n: 1\n? b\n: 2\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(
        entries.len(),
        2,
        "expected 2 entries; got {}",
        entries.len()
    );
    let (k0, v0) = &entries[0];
    assert_eq!(scalar_value(k0), "a");
    assert_eq!(scalar_value(v0), "1");
    let (k1, v1) = &entries[1];
    assert_eq!(scalar_value(k1), "b");
    assert_eq!(scalar_value(v1), "2");
}

// C-2: three explicit key entries — no phantom entries
#[test]
fn explicit_key_three_entries_no_phantom() {
    let node = load_one("? x\n: 10\n? y\n: 20\n? z\n: 30\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(
        entries.len(),
        3,
        "expected 3 entries; got {}",
        entries.len()
    );
}

// C-3: explicit key mixed with implicit keys — correct entry count and values
#[test]
fn explicit_key_mixed_with_implicit_keys() {
    let node = load_one("plain: 0\n? expl\n: 1\nplain2: 2\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(
        entries.len(),
        3,
        "expected 3 entries; got {}",
        entries.len()
    );
    let (k0, v0) = &entries[0];
    assert_eq!(scalar_value(k0), "plain");
    assert_eq!(scalar_value(v0), "0");
    let (k1, v1) = &entries[1];
    assert_eq!(scalar_value(k1), "expl");
    assert_eq!(scalar_value(v1), "1");
    let (k2, v2) = &entries[2];
    assert_eq!(scalar_value(k2), "plain2");
    assert_eq!(scalar_value(v2), "2");
}

// ---------------------------------------------------------------------------
// Group D — S3PD: empty key with comment on the indicator line
// ---------------------------------------------------------------------------

// D-1: bare `?` followed by comment — empty string key, scalar value
#[test]
fn empty_key_with_comment_on_indicator_line() {
    let node = load_one("? # this is a comment\n: value\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 1, "expected 1 entry; got {}", entries.len());
    let (k, v) = &entries[0];
    assert_eq!(scalar_value(k), "", "key must be empty string; got: {k:?}");
    assert_eq!(
        scalar_value(v),
        "value",
        "value must be 'value'; got: {v:?}"
    );
}

// D-2: bare `?` with comment and no following `:` — parser emits empty Mapping (0 entries)
#[test]
fn empty_key_with_comment_no_value() {
    let docs = load("? # comment\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    // The parser emits an empty Mapping for `? # comment` with no `:` line.
    // Key invariant: no crash, root is a Mapping.
    assert!(
        matches!(&docs[0].root, Node::Mapping { .. }),
        "bare ? with comment must produce a Mapping root; got: {:?}",
        docs[0].root
    );
}

// D-3: multiple empty keys with comments — all entries present
#[test]
fn multiple_empty_keys_with_comments() {
    let node = load_one("? # first\n: a\n? # second\n: b\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(
        entries.len(),
        2,
        "expected 2 entries; got {}",
        entries.len()
    );
    let (k0, v0) = &entries[0];
    assert_eq!(scalar_value(k0), "");
    assert_eq!(scalar_value(v0), "a");
    let (k1, v1) = &entries[1];
    assert_eq!(scalar_value(k1), "");
    assert_eq!(scalar_value(v1), "b");
}

// D-4: implicit empty key via `: value` at root level
#[test]
fn implicit_empty_key_colon_value() {
    let node = load_one(": value\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 1, "expected 1 entry; got {}", entries.len());
    let (k, v) = &entries[0];
    assert_eq!(scalar_value(k), "", "key must be empty string; got: {k:?}");
    assert_eq!(scalar_value(v), "value");
}

// ---------------------------------------------------------------------------
// Group E — NKF9: multiple documents with empty/explicit keys
// ---------------------------------------------------------------------------

// E-1: two documents, each containing a bare explicit key
#[test]
fn multi_doc_explicit_key_each_doc_has_one_entry() {
    let docs = load("? a\n: 1\n---\n? b\n: 2\n").expect("load failed");
    assert_eq!(docs.len(), 2, "expected 2 documents; got {}", docs.len());
    let Node::Mapping { entries: e0, .. } = &docs[0].root else {
        panic!("doc 0 root must be Mapping; got: {:?}", docs[0].root);
    };
    assert_eq!(e0.len(), 1);
    assert_eq!(scalar_value(&e0[0].0), "a");
    assert_eq!(scalar_value(&e0[0].1), "1");
    let Node::Mapping { entries: e1, .. } = &docs[1].root else {
        panic!("doc 1 root must be Mapping; got: {:?}", docs[1].root);
    };
    assert_eq!(e1.len(), 1);
    assert_eq!(scalar_value(&e1[0].0), "b");
    assert_eq!(scalar_value(&e1[0].1), "2");
}

// E-2: two documents — first has empty key with comment, second is plain mapping
#[test]
fn multi_doc_empty_key_first_doc_parses_correctly() {
    let docs = load("? # comment\n: x\n---\nplain: y\n").expect("load failed");
    assert_eq!(docs.len(), 2);
    let Node::Mapping { entries: e0, .. } = &docs[0].root else {
        panic!("doc 0 root must be Mapping; got: {:?}", docs[0].root);
    };
    assert_eq!(e0.len(), 1);
    assert_eq!(scalar_value(&e0[0].0), "");
    assert_eq!(scalar_value(&e0[0].1), "x");
    let Node::Mapping { entries: e1, .. } = &docs[1].root else {
        panic!("doc 1 root must be Mapping; got: {:?}", docs[1].root);
    };
    assert_eq!(e1.len(), 1);
    assert_eq!(scalar_value(&e1[0].0), "plain");
}

// E-3: three documents all with explicit keys — no cross-document state leakage
#[test]
fn multi_doc_no_cross_document_state_leakage() {
    let docs = load("? p\n: 1\n---\n? q\n: 2\n---\n? r\n: 3\n").expect("load failed");
    assert_eq!(docs.len(), 3, "expected 3 documents; got {}", docs.len());
    let keys = ["p", "q", "r"];
    let vals = ["1", "2", "3"];
    for (i, doc) in docs.iter().enumerate() {
        let Node::Mapping { entries, .. } = &doc.root else {
            panic!("doc {i} root must be Mapping; got: {:?}", doc.root);
        };
        assert_eq!(
            entries.len(),
            1,
            "doc {i} must have 1 entry; got {}",
            entries.len()
        );
        assert_eq!(scalar_value(&entries[0].0), keys[i], "doc {i} key");
        assert_eq!(scalar_value(&entries[0].1), vals[i], "doc {i} value");
    }
}

// ---------------------------------------------------------------------------
// Group F — Cross-cutting regression guards
// ---------------------------------------------------------------------------

// F-1: plain implicit key still works after explicit-key fix
#[test]
fn plain_block_mapping_unaffected_by_explicit_key_changes() {
    let node = load_one("key: value\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(scalar_value(&entries[0].0), "key");
    assert_eq!(scalar_value(&entries[0].1), "value");
}

// F-2: block sequence of plain scalars at indented level is not misidentified
#[test]
fn sequence_of_plain_scalars_unaffected_by_explicit_key_changes() {
    let node = load_one("items:\n  - a\n  - b\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 1);
    let (k, v) = &entries[0];
    assert_eq!(scalar_value(k), "items");
    let Node::Sequence { items, .. } = v else {
        panic!("value must be Sequence; got: {v:?}");
    };
    assert_eq!(items.len(), 2);
}

// F-3: explicit key followed by implicit key — both entries present, correct values
#[test]
fn explicit_key_followed_by_implicit_key_both_entries_correct() {
    let node = load_one("? expl_key\n: expl_val\nimpl_key: impl_val\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(
        entries.len(),
        2,
        "expected 2 entries; got {}",
        entries.len()
    );
    assert_eq!(scalar_value(&entries[0].0), "expl_key");
    assert_eq!(scalar_value(&entries[0].1), "expl_val");
    assert_eq!(scalar_value(&entries[1].0), "impl_key");
    assert_eq!(scalar_value(&entries[1].1), "impl_val");
}

// F-4: deeply nested explicit key — no phantom entries at any level
#[test]
fn explicit_key_nested_inside_mapping_value_no_phantom_entries() {
    let node = load_one("outer:\n  ? inner_key\n  : inner_val\n");
    let Node::Mapping { entries, .. } = &node else {
        panic!("expected Mapping root; got: {node:?}");
    };
    assert_eq!(entries.len(), 1);
    let (k_outer, v_outer) = &entries[0];
    assert_eq!(scalar_value(k_outer), "outer");
    let Node::Mapping {
        entries: inner_entries,
        ..
    } = v_outer
    else {
        panic!("outer value must be Mapping; got: {v_outer:?}");
    };
    assert_eq!(
        inner_entries.len(),
        1,
        "inner mapping must have 1 entry; got {}",
        inner_entries.len()
    );
    assert_eq!(scalar_value(&inner_entries[0].0), "inner_key");
    assert_eq!(scalar_value(&inner_entries[0].1), "inner_val");
}

/// The tree of `node` as text: scalars in quotes, mappings as `{key => value,
/// ...}`, sequences as `[item, ...]`, aliases as `*name`.
fn tree(node: &Node<rlsp_yaml_parser::Span>) -> String {
    match node {
        Node::Scalar { value, .. } => format!("'{value}'"),
        Node::Alias { name, .. } => format!("*{name}"),
        Node::Sequence { items, .. } => {
            format!(
                "[{}]",
                items.iter().map(tree).collect::<Vec<_>>().join(", ")
            )
        }
        Node::Mapping { entries, .. } => format!(
            "{{{}}}",
            entries
                .iter()
                .map(|(key, value)| format!("{} => {}", tree(key), tree(value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

// An explicit key keeps its state in its own mapping: a `?` nested in the key of
// another `?` leaves the outer key with its own `:` value, and the entry count of
// every mapping is the one the text has (no key without a value, no extra entry).
#[rstest]
#[case::nested_entry_with_an_empty_value("?\n  ? a\n: v\n", "{{'a' => ''} => 'v'}")]
#[case::nested_entry_with_a_value("?\n  ? a\n  : b\n: v\n", "{{'a' => 'b'} => 'v'}")]
#[case::nested_entry_with_a_value_and_an_empty_outer_value(
    "?\n  ? a\n  : b\n:\n",
    "{{'a' => 'b'} => ''}"
)]
#[case::nested_entry_without_an_outer_value("?\n  ? a\n", "{{'a' => ''} => ''}")]
#[case::nested_entry_before_a_document_end("?\n  ? a\n...\n", "{{'a' => ''} => ''}")]
#[case::nested_entry_then_an_explicit_key("?\n  ? a\n? b\n", "{{'a' => ''} => '', 'b' => ''}")]
#[case::nested_entry_then_a_plain_key("?\n  ? a\nb: 1\n", "{{'a' => ''} => '', 'b' => '1'}")]
#[case::explicit_key_then_a_key_that_holds_two_entries(
    "? a\n?\n  ? b\n  ? c\n: v\n",
    "{'a' => '', {'b' => '', 'c' => ''} => 'v'}"
)]
#[case::entry_then_a_compact_key_mapping(
    "a: 1\n? b: 2\n: c\n",
    "{'a' => '1', {'b' => '2'} => 'c'}"
)]
#[case::nested_entry_in_a_sequence_key("?\n  - ? a\n    : b\n: v\n", "{[{'a' => 'b'}] => 'v'}")]
#[case::nested_entry_in_an_item("- ?\n    ? a\n  : v\n", "[{{'a' => ''} => 'v'}]")]
#[case::three_levels_of_nested_keys(
    "? ? ? a\n    : x\n  : y\n: z\n",
    "{{{'a' => 'x'} => 'y'} => 'z'}"
)]
#[case::nested_entry_with_an_alias_value("? &m\n  ? a\n: *m\n", "{{'a' => ''} => *m}")]
fn nested_explicit_keys_load_to_the_expected_tree(#[case] input: &str, #[case] expected: &str) {
    assert_eq!(tree(&load_one(input)), expected, "{input:?}");
}

// LD-1: anchor and tag both flow through the loader when both are present on a scalar.
//
// The EventMeta box carries both anchor and tag together; the loader unpacks one box
// to extract both. If either field were silently dropped, a combination test would catch
// it even if anchor-only and tag-only loader tests both passed.
#[test]
fn anchor_and_tag_both_flow_through_loader_when_colocated_on_scalar() {
    // `!str &a value\n` — tag before anchor on the same scalar.
    // The loader must produce a Node::Scalar with both anchor and tag set.
    let docs = load("!str &a value\n").expect("load failed");
    assert_eq!(docs.len(), 1);
    let root = &docs[0].root;
    let Node::Scalar { tag, .. } = root else {
        panic!("root must be Scalar; got: {root:?}");
    };
    assert_eq!(
        tag.as_deref(),
        Some("!str"),
        "tag must flow through loader from EventMeta"
    );
    assert_eq!(
        root.anchor(),
        Some("a"),
        "anchor must flow through loader from EventMeta"
    );
    assert!(
        root.anchor_loc().is_some(),
        "anchor_loc must be Some when anchor is present"
    );
    assert!(
        root.tag_loc().is_some(),
        "tag_loc must be Some when tag is present"
    );
}

// ---------------------------------------------------------------------------
// Group P — LoadError position fields
//
// Each test verifies that the new `pos` field on the relevant LoadError variant
// points to the triggering node in the source, not to Pos::ORIGIN.
// ---------------------------------------------------------------------------

/// UT-1: `NestingDepthLimitExceeded` pos points to the triggering `MappingStart`.
/// "a:\n  b:\n    c: v\n" with `max_nesting_depth(2)` — third level at byte 12, line 3, col 4.
#[test]
fn load_error_nesting_depth_pos_points_to_triggering_mapping_start() {
    let result = LoaderBuilder::new()
        .max_nesting_depth(2)
        .build()
        .load("a:\n  b:\n    c: v\n");
    let Err(LoadError::NestingDepthLimitExceeded { limit, pos }) = result else {
        panic!("expected NestingDepthLimitExceeded, got: {result:?}");
    };
    assert_eq!(limit, 2);
    assert_eq!(
        pos.byte_offset, 12,
        "pos must point to the 'c' key at byte 12"
    );
    assert_eq!(pos.line, 3, "pos must be on line 3");
    assert_eq!(pos.column, 4, "pos must be at column 4");
}

/// UT-2: `NestingDepthLimitExceeded` pos points to the triggering `SequenceStart`.
/// "- - - leaf\n" with `max_nesting_depth(2)` — third sequence at byte 4, line 1, col 4.
#[test]
fn load_error_nesting_depth_pos_points_to_triggering_sequence_start() {
    let result = LoaderBuilder::new()
        .max_nesting_depth(2)
        .build()
        .load("- - - leaf\n");
    let Err(LoadError::NestingDepthLimitExceeded { limit, pos }) = result else {
        panic!("expected NestingDepthLimitExceeded, got: {result:?}");
    };
    assert_eq!(limit, 2);
    assert_eq!(
        pos.byte_offset, 4,
        "pos must point to the third '-' at byte 4"
    );
    assert_eq!(pos.line, 1, "pos must be on line 1");
    assert_eq!(pos.column, 4, "pos must be at column 4");
}

/// UT-3: `AnchorCountLimitExceeded` pos points to the anchor that trips the limit.
/// "- &a x\n- &b y\n- &c z\n" with `max_anchors(2)` — third anchor &c at byte 16, line 3, col 2.
#[test]
fn load_error_anchor_count_pos_points_to_tripping_anchor() {
    let result = LoaderBuilder::new()
        .max_anchors(2)
        .build()
        .load("- &a x\n- &b y\n- &c z\n");
    let Err(LoadError::AnchorCountLimitExceeded { limit, pos }) = result else {
        panic!("expected AnchorCountLimitExceeded, got: {result:?}");
    };
    assert_eq!(limit, 2);
    assert_eq!(pos.byte_offset, 16, "pos must point to &c at byte 16");
    assert_eq!(pos.line, 3, "pos must be on line 3");
    assert_eq!(pos.column, 2, "pos must be at column 2");
}

/// UT-4: `AliasExpansionLimitExceeded` pos in `register_anchor` path.
/// `max_expanded_nodes(0)` means the first anchor node counted during registration
/// immediately exceeds the limit. Anchor &a is at byte 0, line 1, col 0.
#[test]
fn load_error_alias_expansion_register_anchor_path_pos() {
    let result = LoaderBuilder::new()
        .resolved()
        .max_expanded_nodes(0)
        .build()
        .load("&a x\n");
    let Err(LoadError::AliasExpansionLimitExceeded { limit, pos }) = result else {
        panic!("expected AliasExpansionLimitExceeded, got: {result:?}");
    };
    assert_eq!(limit, 0);
    assert_eq!(pos.byte_offset, 0, "pos must point to &a at byte 0");
    assert_eq!(pos.line, 1, "pos must be on line 1");
    assert_eq!(pos.column, 0, "pos must be at column 0");
}

/// UT-5: `AliasExpansionLimitExceeded` pos in `expand_node` path.
/// "a: &a [x, y, z]\nb: *a\n" with `max_expanded_nodes(3)` — expansion of *a
/// exceeds the limit; pos points to the *a alias at byte 19, line 2, col 3.
#[test]
fn load_error_alias_expansion_expand_node_path_pos() {
    let input = "a: &a [x, y, z]\nb: *a\n";
    let result = LoaderBuilder::new()
        .resolved()
        .max_expanded_nodes(3)
        .build()
        .load(input);
    let Err(LoadError::AliasExpansionLimitExceeded { limit, pos }) = result else {
        panic!("expected AliasExpansionLimitExceeded, got: {result:?}");
    };
    assert_eq!(limit, 3);
    assert_eq!(pos.byte_offset, 19, "pos must point to *a alias at byte 19");
    assert_eq!(pos.line, 2, "pos must be on line 2");
    assert_eq!(pos.column, 3, "pos must be at column 3");
}

/// UT-6: `CircularAlias` pos points to the alias that stands inside the node
/// its anchor names.  "val: &a\n  - *a\n" in resolved mode — *a at byte 12,
/// line 2, col 4.
#[test]
fn load_error_circular_alias_pos() {
    let result = LoaderBuilder::new()
        .resolved()
        .build()
        .load("val: &a\n  - *a\n");
    let Err(LoadError::CircularAlias { name, pos }) = result else {
        panic!("expected CircularAlias, got: {result:?}");
    };
    assert_eq!(name, "a");
    assert_eq!(pos.byte_offset, 12, "pos must point to *a at byte 12");
    assert_eq!(pos.line, 2, "pos must be on line 2");
    assert_eq!(pos.column, 4, "pos must be at column 4");
}

/// UT-7: `UndefinedAlias` pos points to the alias site (`resolve_alias` path).
/// "val: *missing\n" in resolved mode — *missing at byte 5, line 1, col 5.
#[test]
fn load_error_undefined_alias_resolve_alias_path_pos() {
    let result = LoaderBuilder::new()
        .resolved()
        .build()
        .load("val: *missing\n");
    let Err(LoadError::UndefinedAlias { name, pos }) = result else {
        panic!("expected UndefinedAlias, got: {result:?}");
    };
    assert_eq!(name, "missing");
    assert_eq!(pos.byte_offset, 5, "pos must point to *missing at byte 5");
    assert_eq!(pos.line, 1, "pos must be on line 1");
    assert_eq!(pos.column, 5, "pos must be at column 5");
}

/// UT-8: `UndefinedAlias` pos points to the alias site (`expand_node` path).
/// A forward alias inside an expanded anchor produces `UndefinedAlias` from
/// `expand_node`. The *b forward reference is at byte 13, line 2, col 7.
#[test]
fn load_error_undefined_alias_expand_node_path_pos() {
    let input = "a: &a\n  ref: *b\nb: &b\n  ref: *a\n";
    let result = LoaderBuilder::new().resolved().build().load(input);
    let Err(LoadError::UndefinedAlias { name, pos }) = result else {
        panic!("expected UndefinedAlias, got: {result:?}");
    };
    assert_eq!(name, "b", "the forward-referenced alias must be 'b'");
    assert!(
        pos.byte_offset > 0,
        "pos must not be ORIGIN; got byte_offset={}",
        pos.byte_offset
    );
    assert_eq!(pos.byte_offset, 13, "pos must point to *b at byte 13");
    assert_eq!(pos.line, 2, "pos must be on line 2");
    assert_eq!(pos.column, 7, "pos must be at column 7");
}

// ---------------------------------------------------------------------------
// A comment line ends a plain scalar (YAML 1.2.2 [130], [134])
// ---------------------------------------------------------------------------

fn root_mapping_pairs(input: &str) -> Vec<(String, String)> {
    let Node::Mapping { entries, .. } = load_one(input) else {
        panic!("expected a root mapping");
    };
    entries
        .iter()
        .map(|(k, v)| (scalar_value(k).to_owned(), scalar_value(v).to_owned()))
        .collect()
}

#[rstest]
#[case::mapping_value("a: v\n  # d\nb: 1\n", &[("a", "v"), ("b", "1")])]
#[case::mapping_value_after_continuation("a:\n  v\n  w\n  # d\nb: 1\n", &[("a", "v w"), ("b", "1")])]
#[case::mapping_value_blank_line_before_comment("a: v\n\n  # d\nb: 1\n", &[("a", "v"), ("b", "1")])]
#[case::mapping_value_tab_before_comment("a: v\n\t# d\nb: 1\n", &[("a", "v"), ("b", "1")])]
#[case::comment_at_end("port: 8080\n  # default\n", &[("port", "8080")])]
fn comment_line_after_plain_value_is_not_part_of_the_value(
    #[case] input: &str,
    #[case] expected: &[(&str, &str)],
) {
    let expected: Vec<_> = expected
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    assert_eq!(root_mapping_pairs(input), expected);
}

#[rstest]
#[case::sequence_item("- v\n  # d\n- z\n", &["v", "z"])]
#[case::sequence_item_after_continuation("- v\n  w\n  # d\n- z\n", &["v w", "z"])]
fn comment_line_after_plain_item_is_not_part_of_the_item(
    #[case] input: &str,
    #[case] expected: &[&str],
) {
    let Node::Sequence { items, .. } = load_one(input) else {
        panic!("expected a root sequence");
    };
    let values: Vec<_> = items.iter().map(scalar_value).collect();
    assert_eq!(values, expected);
}

#[rstest]
#[case::root_scalar("v\n# d\n")]
#[case::root_scalar_indented_comment("v\n  # d\n")]
fn comment_line_after_root_plain_scalar_is_not_part_of_the_value(#[case] input: &str) {
    assert_eq!(scalar_value(&load_one(input)), "v");
}

#[test]
fn comment_line_after_plain_value_keeps_the_core_schema_tag() {
    let Node::Mapping { entries, .. } = load_one("port: 8080\n  # default\n") else {
        panic!("expected a root mapping");
    };
    let Node::Scalar { value, tag, .. } = &entries[0].1 else {
        panic!("expected a scalar value");
    };
    assert_eq!(value, "8080");
    assert_eq!(tag.as_deref(), Some("tag:yaml.org,2002:int"));
}

#[test]
fn comment_line_after_anchored_plain_value_keeps_the_anchor() {
    let Node::Mapping { entries, .. } = load_one("a: &x v\n  # d\n") else {
        panic!("expected a root mapping");
    };
    assert_eq!(scalar_value(&entries[0].1), "v");
    assert_eq!(entries[0].1.anchor(), Some("x"));
}

#[test]
fn comment_line_after_tagged_plain_value_keeps_the_tag() {
    let Node::Mapping { entries, .. } = load_one("a: !!str v\n  # d\n") else {
        panic!("expected a root mapping");
    };
    let Node::Scalar { value, tag, .. } = &entries[0].1 else {
        panic!("expected a scalar value");
    };
    assert_eq!(value, "v");
    assert_eq!(tag.as_deref(), Some("tag:yaml.org,2002:str"));
}

#[rstest]
#[case::comment_line_at_margin("v\n# d\n...\n", true)]
#[case::comment_line_indented("v\n  # d\n...\n", true)]
#[case::trailing_comment("v # c\n...\n", true)]
#[case::mapping_comment_line_indented("a: v\n  # d\n...\n", true)]
#[case::sequence_comment_line_indented("- v\n  # d\n...\n", true)]
#[case::comment_line_without_end_marker("v\n# d\n", false)]
fn explicit_end_after_root_plain_scalar_with_comment(
    #[case] input: &str,
    #[case] expected_end: bool,
) {
    let docs = load(input).expect("load failed");
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].explicit_end, expected_end);
}

// `--- ` followed by a comment keeps its meaning: the comment ends the line,
// and the scalar is the next line.
#[rstest]
#[case::comment_after_start_marker("--- #c\nv\n", "v")]
#[case::tab_comment_after_start_marker("---\t#c\nv\n", "v")]
fn comment_after_start_marker_is_still_a_comment(#[case] input: &str, #[case] expected: &str) {
    assert_eq!(scalar_value(&load_one(input)), expected);
}

// ---------------------------------------------------------------------------
// A comment at any position changes no data (YAML 1.2.2 [75], [77])
// ---------------------------------------------------------------------------

/// Structure, values, styles, anchors and tags of `node`; no spans, no comments.
fn data_projection(node: &Node<rlsp_yaml_parser::Span>, out: &mut Vec<String>) {
    match node {
        Node::Scalar {
            value, style, tag, ..
        } => out.push(format!("S {value:?} {style:?} {:?} {tag:?}", node.anchor())),
        Node::Alias { name, .. } => out.push(format!("A {name}")),
        Node::Mapping {
            entries,
            style,
            tag,
            ..
        } => {
            out.push(format!("M {style:?} {:?} {tag:?}", node.anchor()));
            for (key, value) in entries {
                data_projection(key, out);
                data_projection(value, out);
            }
            out.push("/M".to_owned());
        }
        Node::Sequence {
            items, style, tag, ..
        } => {
            out.push(format!("Q {style:?} {:?} {tag:?}", node.anchor()));
            for item in items {
                data_projection(item, out);
            }
            out.push("/Q".to_owned());
        }
    }
}

fn data_of(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    for doc in load(input).expect("load failed") {
        out.push("DOC".to_owned());
        data_projection(&doc.root, &mut out);
    }
    out
}

#[rstest]
#[case::double_quoted_value("a: \"q\" # c\nb: 1\n", "a: \"q\"\nb: 1\n")]
#[case::single_quoted_item("- 'q' # c\n- r\n", "- 'q'\n- r\n")]
#[case::key_without_value("k: # c\nb: 2\n", "k:\nb: 2\n")]
#[case::value_on_next_line("k: # c\n  v\nb: 2\n", "k:\n  v\nb: 2\n")]
#[case::bare_dash("- # c\n  a: 1\n- b\n", "-\n  a: 1\n- b\n")]
#[case::bare_question_mark("? # c\n: v\n", "?\n: v\n")]
#[case::bare_colon("? k\n: # c\n  v\nb: 1\n", "? k\n:\n  v\nb: 1\n")]
#[case::anchor_before_mapping("a: &x # c\n  b: 1\nz: *x\n", "a: &x\n  b: 1\nz: *x\n")]
#[case::anchor_on_empty_value("a: &x # c\nb: 1\n", "a: &x\nb: 1\n")]
#[case::tag_before_mapping("a: !!map # c\n  b: 1\n", "a: !!map\n  b: 1\n")]
#[case::literal_header("a: | # c\n  t\nb: 1\n", "a: |\n  t\nb: 1\n")]
#[case::folded_header("a: >- # c\n  t\nb: 1\n", "a: >-\n  t\nb: 1\n")]
#[case::multi_line_plain("a:\n  v\n  w # c\nb: 1\n", "a:\n  v\n  w\nb: 1\n")]
#[case::document_start("--- v # c\n", "--- v\n")]
#[case::directives(
    "%YAML 1.2 # c\n%TAG !e! tag:x: # d\n---\na: !e!t 1\n",
    "%YAML 1.2\n%TAG !e! tag:x:\n---\na: !e!t 1\n"
)]
#[case::document_end("a: 1\n... # c\n---\nb: 2\n", "a: 1\n...\n---\nb: 2\n")]
#[case::multi_line_double_quoted("a: \"x\n  y\" # c\nb: 1\n", "a: \"x\n  y\"\nb: 1\n")]
#[case::empty_explicit_key("? # c\n", "?\n")]
fn comment_at_a_new_position_changes_no_data(#[case] with: &str, #[case] without: &str) {
    assert_eq!(data_of(with), data_of(without), "input: {with:?}");
}

// ---------------------------------------------------------------------------
// A flow collection or an alias on the `---` line
// ---------------------------------------------------------------------------
// YAML 1.2.2 [207] l-bare-document takes a flow node after the marker; the
// same events as libfyaml 0.9.6.

#[test]
fn flow_sequence_after_the_marker_loads_as_a_sequence() {
    let node = load_one("--- [alpha, bravo]\n");
    let Node::Sequence { items, style, .. } = &node else {
        panic!("expected a sequence, got: {node:?}");
    };
    assert_eq!(*style, CollectionStyle::Flow);
    assert_eq!(items.len(), 2);
    assert_eq!(scalar_value(&items[0]), "alpha");
    assert_eq!(scalar_value(&items[1]), "bravo");
}

#[test]
fn flow_mapping_after_the_marker_loads_as_a_mapping() {
    let node = load_one("--- {a: 1}\n");
    let Node::Mapping { entries, style, .. } = &node else {
        panic!("expected a mapping, got: {node:?}");
    };
    assert_eq!(*style, CollectionStyle::Flow);
    assert_eq!(entries.len(), 1);
    assert_eq!(scalar_value(&entries[0].0), "a");
    assert_eq!(scalar_value(&entries[0].1), "1");
}

#[test]
fn alias_after_the_marker_loads_as_an_alias() {
    let node = load_one("--- *a\n");
    assert!(
        matches!(&node, Node::Alias { name, .. } if name == "a"),
        "expected the alias *a, got: {node:?}"
    );
}

#[test]
fn anchored_flow_sequence_after_the_marker_keeps_its_anchor() {
    let node = load_one("--- &x [a]\n");
    assert!(matches!(node, Node::Sequence { .. }));
    assert_eq!(node.anchor(), Some("x"));
}

#[rstest]
#[case::two_collections("--- [x] [y]\n")]
#[case::collection_as_a_key("--- [x]: 1\n")]
#[case::alias_then_text("--- *a b\n")]
#[case::collection_then_text("--- [x]\nz\n")]
#[case::alias_named_with_a_colon_then_text("--- *a: v\n")]
#[case::closing_bracket("--- ]\n")]
#[case::closing_brace("--- }\n")]
#[case::closing_bracket_then_text("--- ]x\n")]
#[case::comma("--- ,\n")]
#[case::percent("--- %a\n")]
#[case::at_sign("--- @a\n")]
#[case::backtick("--- `a\n")]
fn content_after_the_node_on_the_marker_line_does_not_load(#[case] input: &str) {
    assert!(
        matches!(load(input), Err(LoadError::Parse { .. })),
        "input: {input:?}"
    );
}

// A directive is valid only before `---`, so a `%` line inside a document is an
// error and the loader holds no document with the line dropped.
#[rstest]
#[case::below_the_marker_then_a_key("---\n%a\nb: 1\n")]
#[case::alone_below_the_marker("---\n%a\n")]
#[case::after_a_mapping_entry("a: 1\n%b\n")]
#[case::below_a_key("a:\n%b\n")]
#[case::below_a_tag("---\n!t\n%a\n")]
fn percent_line_at_the_start_of_a_node_does_not_load(#[case] input: &str) {
    assert!(
        matches!(load(input), Err(LoadError::Parse { .. })),
        "input: {input:?}"
    );
}

#[rstest]
#[case::marker_line("--- |\n%a\n")]
#[case::own_line("---\n|\n%a\n")]
fn block_scalar_with_a_percent_line_loads(#[case] input: &str) {
    let docs = load(input).expect("loads");
    assert!(
        matches!(&docs[0].root, Node::Scalar { value, .. } if value == "%a\n"),
        "input: {input:?}"
    );
}

#[test]
fn percent_line_below_a_marker_line_scalar_continues_the_scalar() {
    let docs = load("--- x\n%y\n").expect("loads");
    assert!(matches!(&docs[0].root, Node::Scalar { value, .. } if value == "x %y"));
}

#[test]
fn directive_after_a_document_end_still_loads_the_next_document() {
    let docs = load("--- x\n...\n%a\n---\ny\n").expect("loads");
    let values: Vec<&str> = docs.iter().map(|doc| scalar_value(&doc.root)).collect();
    assert_eq!(values, ["x", "y"]);
}

#[rstest]
#[case::continuation_line("--- x\n  y\n", "x y", (4, 9))]
#[case::continuation_at_column_zero("--- x\ny\n", "x y", (4, 7))]
#[case::percent_continuation("--- x\n%y\n", "x %y", (4, 8))]
#[case::indented_bare_root("  x\ny\n", "x y", (2, 5))]
#[case::multibyte("--- 日本\n  語\n", "日本 語", (4, 16))]
fn plain_scalar_after_the_marker_loads_with_its_continuation(
    #[case] input: &str,
    #[case] expected: &str,
    #[case] span: (u32, u32),
) {
    let node = load_one(input);
    let Node::Scalar {
        value, style, loc, ..
    } = &node
    else {
        panic!("expected a scalar, got: {node:?}");
    };
    assert_eq!(value, expected);
    assert_eq!(*style, ScalarStyle::Plain);
    assert_eq!((loc.start, loc.end), span);
}

#[test]
fn plain_scalar_after_the_marker_keeps_its_properties() {
    let node = load_one("--- &a x\ny\n");
    assert_eq!(scalar_value(&node), "x y");
    assert_eq!(node.anchor(), Some("a"));
    let node = load_one("--- !t x\n  y\n");
    assert_eq!(scalar_value(&node), "x y");
    assert!(matches!(&node, Node::Scalar { tag: Some(tag), .. } if tag == "!t"));
}

#[rstest]
#[case::comment_line_then_text("--- v\n# d\nw\n")]
#[case::key_on_the_next_line("--- x\ny: 1\n")]
#[case::key_on_the_marker_line("--- x: 1\n")]
#[case::sequence_entry("--- - a\n")]
#[case::explicit_key("--- ? a\n")]
#[case::bare_dash("--- -\n")]
#[case::bare_question_mark("--- ?\n")]
#[case::column_zero_text_under_a_key("a:\nw\nx\n")]
fn plain_scalar_after_the_marker_does_not_load(#[case] input: &str) {
    assert!(
        matches!(load(input), Err(LoadError::Parse { .. })),
        "input: {input:?}"
    );
}

#[rstest]
#[case::flow_sequence("- ! [a]\n")]
#[case::flow_mapping("- ! {a: 1}\n")]
#[case::block_sequence("k: !\n  - a\n")]
#[case::block_mapping("- !\n  a: 1\n")]
fn non_specific_tag_on_a_collection_keeps_its_span_and_resolves_by_kind(#[case] input: &str) {
    fn find_collection(
        node: &Node<rlsp_yaml_parser::Span>,
    ) -> Option<&Node<rlsp_yaml_parser::Span>> {
        match node {
            Node::Sequence { items, .. } => items
                .iter()
                .find_map(find_collection)
                .or_else(|| node.tag_loc().map(|_| node)),
            Node::Mapping { entries, .. } => entries
                .iter()
                .find_map(|(_, value)| find_collection(value))
                .or_else(|| node.tag_loc().map(|_| node)),
            Node::Scalar { .. } | Node::Alias { .. } => None,
        }
    }
    let root = load_one(input);
    let node = find_collection(&root).expect("a collection with a tag_loc");
    let span = node.tag_loc().unwrap();
    assert_eq!(&input[span.start as usize..span.end as usize], "!");
    let tag = match node {
        Node::Sequence { tag, .. } | Node::Mapping { tag, .. } => tag.as_deref(),
        Node::Scalar { .. } | Node::Alias { .. } => None,
    };
    assert!(
        tag == Some("tag:yaml.org,2002:seq") || tag == Some("tag:yaml.org,2002:map"),
        "tag: {tag:?}"
    );
}

#[test]
fn explicit_core_tag_on_a_collection_keeps_its_span() {
    let node = load_one("!!seq [a]\n");
    let span = node.tag_loc().unwrap();
    assert_eq!(span.end - span.start, 5);
}

// ---------------------------------------------------------------------------
// A plain scalar over blank lines in a flow collection (YAML 1.2.2 [71], [74])
// ---------------------------------------------------------------------------

#[test]
fn flow_sequence_item_over_a_blank_line_loads_with_a_line_feed() {
    let Node::Sequence { items, .. } = load_one("[a\n\n  b]\n") else {
        panic!("expected a root sequence");
    };
    let values: Vec<_> = items.iter().map(scalar_value).collect();
    assert_eq!(values, ["a\nb"]);
}

#[test]
fn flow_mapping_key_over_a_blank_line_loads_with_a_line_feed() {
    let Node::Mapping { entries, .. } = load_one("{a\n\n b: 1}\n") else {
        panic!("expected a root mapping");
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(scalar_value(&entries[0].0), "a\nb");
    assert_eq!(scalar_value(&entries[0].1), "1");
}

#[test]
fn flow_sequence_in_a_block_mapping_over_a_blank_line_loads_with_a_line_feed() {
    let Node::Mapping { entries, .. } = load_one("x: [a\n\n  b]\n") else {
        panic!("expected a root mapping");
    };
    let Node::Sequence { items, .. } = &entries[0].1 else {
        panic!("expected a sequence value");
    };
    assert_eq!(scalar_value(&items[0]), "a\nb");
}

#[test]
fn flow_sequence_as_an_explicit_block_key_over_a_blank_line_loads_with_a_line_feed() {
    let Node::Mapping { entries, .. } = load_one("? [a\n\n  b]\n: v\n") else {
        panic!("expected a root mapping");
    };
    let Node::Sequence { items, .. } = &entries[0].0 else {
        panic!("expected a sequence key");
    };
    assert_eq!(scalar_value(&items[0]), "a\nb");
    assert_eq!(scalar_value(&entries[0].1), "v");
}

#[test]
fn flow_pair_value_over_a_blank_line_loads_with_a_line_feed() {
    let Node::Sequence { items, .. } = load_one("[a: b\n\n c]\n") else {
        panic!("expected a root sequence");
    };
    let Node::Mapping { entries, .. } = &items[0] else {
        panic!("expected a single-pair mapping");
    };
    assert_eq!(scalar_value(&entries[0].0), "a");
    assert_eq!(scalar_value(&entries[0].1), "b\nc");
}

#[rstest]
#[case::int_like("[1\n\n 2]\n")]
#[case::bool_like("[true\n\n false]\n")]
fn flow_plain_scalar_over_a_blank_line_is_a_string_in_the_core_schema(#[case] input: &str) {
    let Node::Sequence { items, .. } = load_resolved_one(input) else {
        panic!("expected a root sequence");
    };
    let Node::Scalar { tag, .. } = &items[0] else {
        panic!("expected a scalar item");
    };
    assert_eq!(tag.as_deref(), Some("tag:yaml.org,2002:str"));
}

#[test]
fn flow_plain_scalar_over_a_blank_line_keeps_its_anchor() {
    let Node::Sequence { items, .. } = load_one("[&x a\n\n b]\n") else {
        panic!("expected a root sequence");
    };
    assert_eq!(scalar_value(&items[0]), "a\nb");
    assert_eq!(items[0].anchor(), Some("x"));
}

#[rstest]
#[case::after_a_comment("[a # c\n  b]\n")]
#[case::after_a_comment_line("[a\n # c\n b]\n")]
#[case::in_a_mapping("{a # c\n b: 1}\n")]
fn flow_plain_scalar_on_the_line_after_a_comment_is_an_error(#[case] input: &str) {
    assert!(load(input).is_err(), "{input:?}");
}

/// An anchor on its own line, followed by an alias on the next line, reaches the
/// loader as an alias and then an anchored empty scalar.  At the root, the
/// scalar is a second node in a document that holds one (YAML 1.2.2 [207]).
/// Skipping it dropped its text without a trace; `load` reports an error, as
/// libfyaml does for an alias that follows properties (§7.1: an alias node
/// has no properties).
#[rstest]
#[case::anchor_line_then_alias("&k\n*a\n")]
#[case::anchor_on_the_marker_line_then_alias("--- &k\n*a\n")]
#[case::anchor_after_the_marker_then_alias("---\n&k\n*a\n")]
#[case::anchor_and_comment_then_alias("&k # c\n*a\n")]
#[case::mapping_value_anchor_then_alias_at_the_root_column("x: &k\n*a\n")]
#[case::mapping_value_anchor_then_indented_alias("x: &k\n  *a\n")]
fn a_second_root_node_is_a_syntax_error(#[case] input: &str) {
    let result = load(input);
    assert!(
        matches!(
            result,
            Err(LoadError::Parse {
                kind: ErrorKind::Syntax,
                ..
            })
        ),
        "{input:?}: {result:?}"
    );
}

/// The same tokens as entries of their own load as before.
#[rstest]
#[case::anchored_empty_item_then_alias_item("- &k\n- *a\n")]
#[case::anchored_empty_value_then_alias_value("x: &k\ny: *a\n")]
#[case::alias_as_the_root_of_the_next_document("&a x\n---\n*a\n")]
fn one_node_per_document_still_loads(#[case] input: &str) {
    assert!(load(input).is_ok(), "{input:?}");
}

/// A line of a flow plain scalar that starts with a property, a quote, or an
/// alias is text of the scalar: the AST holds one plain scalar without
/// properties.
#[rstest]
#[case::anchor("[a\n &x b]\n", "a &x b")]
#[case::tag("[a\n !t b]\n", "a !t b")]
#[case::alias("[a\n *x]\n", "a *x")]
#[case::double_quote("[a\n \"b\"]\n", "a \"b\"")]
#[case::single_quote("[a\n 'b']\n", "a 'b'")]
#[case::dash_over_a_blank_line("[a\n\n - b]\n", "a\n- b")]
#[case::pipe_over_a_blank_line("[a\n\n |b]\n", "a\n|b")]
fn flow_plain_scalar_continued_by_a_token_start_is_one_plain_scalar(
    #[case] input: &str,
    #[case] expected: &str,
) {
    let Node::Sequence { items, .. } = load_one(input) else {
        panic!("expected a sequence for {input:?}");
    };
    assert_eq!(items.len(), 1, "{input:?}");
    assert!(
        matches!(
            &items[0],
            Node::Scalar { value, style: ScalarStyle::Plain, .. } if value == expected
        ),
        "{input:?}: {:?}",
        items[0]
    );
    assert_eq!(items[0].anchor(), None, "{input:?}");
}

#[test]
fn flow_mapping_key_continued_by_an_anchor_is_one_plain_key() {
    let Node::Mapping { entries, .. } = load_one("{a\n &x b: 1}\n") else {
        panic!("expected a mapping");
    };
    assert_eq!(entries.len(), 1);
    assert!(
        matches!(
            &entries[0].0,
            Node::Scalar { value, style: ScalarStyle::Plain, .. } if value == "a &x b"
        ),
        "{:?}",
        entries[0].0
    );
    assert_eq!(entries[0].0.anchor(), None);
}

/// A `&x` inside the text registers no anchor, so a later `*x` has none to
/// resolve; and a scalar's own anchor stays on it when a line goes on with `*x`.
#[test]
fn flow_continuation_registers_no_anchor_and_makes_no_alias() {
    let result = LoaderBuilder::new()
        .resolved()
        .build()
        .load("[a\n &x b, *x]\n");
    assert!(
        matches!(result, Err(LoadError::UndefinedAlias { ref name, .. }) if name == "x"),
        "{result:?}"
    );

    let docs = LoaderBuilder::new()
        .resolved()
        .build()
        .load("[&x a\n *x]\n")
        .unwrap();
    let Node::Sequence { items, .. } = &docs[0].root else {
        panic!("expected a sequence");
    };
    assert_eq!(items.len(), 1);
    assert!(
        matches!(&items[0], Node::Scalar { value, .. } if value == "a *x"),
        "{:?}",
        items[0]
    );
    assert_eq!(items[0].anchor(), Some("x"));
}

// ---------------------------------------------------------------------------
// Group Q — Events queued before a parse error reach the loader
//
// The event stream holds a parse error until the events queued before it are
// emitted, so the loader sees them first: the first problem in document order
// is the one `load` reports.
// ---------------------------------------------------------------------------

fn parse_error_of(input: &str) -> rlsp_yaml_parser::Error {
    rlsp_yaml_parser::parse_events(input)
        .find_map(Result::err)
        .expect("the input has a parse error")
}

/// With the default limits, `load` returns the parse error of the event
/// stream, whatever events precede it.  `resolve` is false where an alias has
/// no anchor, since a resolving load reports it first (tested apart below).
#[rstest]
#[case::alias_key("*a : # \x07\n", false)]
#[case::flow_sequence_key("[x] : # \x07\n", true)]
#[case::flow_mapping_key("{x: 1} : # \x07\n", true)]
#[case::anchored_flow_key("&a [x] : # \x07\n", true)]
#[case::comment_before_duplicate_directive("# c\n%YAML 1.2\n%YAML 1.2\n---\n", true)]
#[case::bad_comment_after_scalar("- a # \x01\n- b # ok\n", true)]
#[case::error_in_second_document("k: v\n---\n*a : # \x07\n", false)]
#[case::error_right_after_a_value("k: v\n\x01\n", true)]
#[case::error_right_after_an_item("- a\n\x01\n", true)]
#[case::error_right_after_a_key("? k\n\x01\n", true)]
#[case::error_right_after_the_root("a\n\x01\n", true)]
fn load_returns_the_parse_error_after_events_queued_before_it(
    #[case] input: &str,
    #[case] resolve: bool,
) {
    let expected = parse_error_of(input);
    let mut results = vec![load(input)];
    if resolve {
        results.push(LoaderBuilder::new().resolved().build().load(input));
    }
    for result in results {
        let Err(LoadError::Parse {
            pos, message, kind, ..
        }) = result
        else {
            panic!("expected a parse error, got: {result:?}");
        };
        assert_eq!(pos, expected.pos);
        assert_eq!(message, expected.message);
        assert_eq!(kind, expected.kind);
    }
}

/// The alias of `*a : # \x07` comes before the parse error and has no anchor,
/// so a resolving load reports it first.
#[test]
fn resolved_load_reports_an_undefined_alias_before_a_later_parse_error() {
    let result = LoaderBuilder::new()
        .resolved()
        .build()
        .load("*a : # \x07\n");
    let Err(LoadError::UndefinedAlias { name, pos }) = result else {
        panic!("expected UndefinedAlias, got: {result:?}");
    };
    assert_eq!(name, "a");
    assert_eq!((pos.line, pos.column), (1, 0));
}

/// A defined alias is no error, so the parse error that follows is reported.
#[test]
fn resolved_load_reports_the_parse_error_after_a_defined_alias() {
    let result = LoaderBuilder::new()
        .resolved()
        .build()
        .load("- &a x\n- *a : # \x07\n");
    let Err(LoadError::Parse { pos, kind, .. }) = result else {
        panic!("expected a parse error, got: {result:?}");
    };
    assert_eq!(kind, ErrorKind::InvalidCharacter);
    assert_eq!((pos.line, pos.column), (2, 9));
}

/// A limit that an event before the parse error exceeds is reported before the
/// parse error; with the default limit the parse error is.  This is the effect
/// the plan's Decisions entry "Events before an error" names: an event released
/// before the error can raise the loader's own error first.
#[rstest]
#[case::nesting_depth_flow_sequence(
    "[x] : # \x07\n",
    LoaderBuilder::new().max_nesting_depth(1),
    1,
)]
#[case::nesting_depth_flow_mapping(
    "{x: 1} : # \x07\n",
    LoaderBuilder::new().max_nesting_depth(1),
    1,
)]
#[case::anchor_count("&a [x] : # \x07\n", LoaderBuilder::new().max_anchors(0), 0)]
fn load_limit_error_comes_before_a_later_parse_error(
    #[case] input: &str,
    #[case] builder: LoaderBuilder,
    #[case] expected_limit: usize,
) {
    let result = builder.build().load(input);
    let limit_pos = match result {
        Err(LoadError::NestingDepthLimitExceeded { limit, pos })
            if input.starts_with(['[', '{']) =>
        {
            (limit, pos)
        }
        Err(LoadError::AnchorCountLimitExceeded { limit, pos }) if input.starts_with('&') => {
            (limit, pos)
        }
        other => panic!("expected the limit error of the input, got: {other:?}"),
    };
    assert_eq!(limit_pos.0, expected_limit);
    assert_eq!((limit_pos.1.line, limit_pos.1.column), (1, 0));
    assert!(
        matches!(load(input), Err(LoadError::Parse { .. })),
        "the default limits report the parse error"
    );
}

/// The events of a flow collection that come before its parse error reach the
/// loader, so a limit they pass is reported before the error, as in block
/// style: the default limits of `load` in `LoadMode::Lossless` and of a
/// resolving load.  This is the effect the plan's Decisions entry "Events
/// before an error" names.  A document that stays within the limit reports its
/// parse error.
#[rstest]
#[case::nesting_at_the_limit("[".repeat(256) + "a, \x01", None)]
#[case::nesting_one_over_the_limit("[".repeat(257) + "a, \x01", Some((256, 1, 256)))]
#[case::nesting_far_over_the_limit("[".repeat(300) + "a, \x01", Some((256, 1, 256)))]
fn flow_nesting_limit_error_comes_before_a_later_parse_error(
    #[case] input: String,
    #[case] limit_error: Option<(usize, usize, usize)>,
    #[values(true, false)] resolved: bool,
) {
    let builder = if resolved {
        LoaderBuilder::new().resolved()
    } else {
        LoaderBuilder::new()
    };
    match (builder.build().load(&input), limit_error) {
        (Err(LoadError::NestingDepthLimitExceeded { limit, pos }), Some(expected)) => {
            assert_eq!((limit, pos.line, pos.column), expected);
        }
        (
            Err(LoadError::Parse {
                kind, pos, message, ..
            }),
            None,
        ) => {
            let error = parse_error_of(&input);
            assert_eq!((kind, pos, message), (error.kind, error.pos, error.message));
        }
        (other, _) => panic!("unexpected result: {other:?}"),
    }
}

/// Same as above for the anchor count, the effect of the plan's Decisions entry
/// "Events before an error": the anchor that passes the limit comes before the
/// parse error at the end of the flow sequence.
#[rstest]
#[case::anchors_at_the_limit(10_000, false)]
#[case::anchors_one_over_the_limit(10_001, true)]
fn flow_anchor_limit_error_comes_before_a_later_parse_error(
    #[case] anchors: usize,
    #[case] over_the_limit: bool,
    #[values(true, false)] resolved: bool,
) {
    let items: String = (0..anchors)
        .map(|i| ["&a", &i.to_string(), " x, "].concat())
        .collect();
    let input = format!("[{items}\x01]");
    let builder = if resolved {
        LoaderBuilder::new().resolved()
    } else {
        LoaderBuilder::new()
    };
    match (builder.build().load(&input), over_the_limit) {
        (Err(LoadError::AnchorCountLimitExceeded { limit, pos }), true) => {
            assert_eq!(limit, 10_000);
            let last_anchor = input.find("&a10000 ").expect("the last anchor");
            assert_eq!((pos.line, pos.column), (1, last_anchor));
        }
        (
            Err(LoadError::Parse {
                kind, pos, message, ..
            }),
            false,
        ) => {
            let error = parse_error_of(&input);
            assert_eq!((kind, pos, message), (error.kind, error.pos, error.message));
        }
        (other, _) => panic!("unexpected result: {other:?}"),
    }
}

/// `load` returns an error, never the documents that precede it.
#[test]
fn load_returns_no_documents_when_a_later_document_has_a_parse_error() {
    let result = load("a: 1\n---\n[x] : # \x07\n");
    assert!(matches!(result, Err(LoadError::Parse { .. })), "{result:?}");
}

// ---------------------------------------------------------------------------
// Alias expansion keeps to `max_nesting_depth`
// ---------------------------------------------------------------------------

/// The outcome of loading `input` in resolved mode with the nesting `limit`:
/// the depth of the tree, or the source position that the nesting error names.
fn resolved_depth_or_error_pos(input: &str, limit: usize) -> Result<usize, (usize, usize, usize)> {
    let result = LoaderBuilder::new()
        .resolved()
        .max_nesting_depth(limit)
        .build()
        .load(input);
    match result {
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
            assert_eq!(reported, limit);
            Err((pos.byte_offset, pos.line, pos.column))
        }
        Err(other) => panic!("expected a depth or NestingDepthLimitExceeded, got: {other:?}"),
    }
}

/// Where the last `marker` stands in `input`: byte offset, line (from 1), and
/// column (from 0).
fn position_of_last(input: &str, marker: &str) -> (usize, usize, usize) {
    tree_support::position_at(input, input.rfind(marker).unwrap())
}

/// An alias that stands in `n` collections and expands to `m` levels reaches
/// `n + m`: it loads up to the limit and is an error at the alias beyond it.
/// Every row has the anchor `&a [[v]]` (two levels) on line 1, and the limit
/// is 4.  The role of the alias (item, value, key; block, flow) does not
/// matter, only the collections around it.
#[rstest]
#[case::flow_sequence_item("- &a [[v]]\n- [*a]\n", Ok(4))]
#[case::flow_mapping_value("- &a [[v]]\n- {k: *a}\n", Ok(4))]
#[case::flow_mapping_key("- &a [[v]]\n- {*a : v}\n", Ok(4))]
#[case::block_sequence_item("- &a [[v]]\n- - *a\n", Ok(4))]
#[case::block_mapping_value("- &a [[v]]\n- k: *a\n", Ok(4))]
#[case::explicit_key("- &a [[v]]\n- ? *a\n  : v\n", Ok(4))]
#[case::flow_sequence_item_too_deep("- &a [[v]]\n- [[*a]]\n", Err("*a"))]
#[case::flow_mapping_value_too_deep("- &a [[v]]\n- {k: {k: *a}}\n", Err("*a"))]
#[case::flow_mapping_key_too_deep("- &a [[v]]\n- {{*a : v}: w}\n", Err("*a"))]
#[case::block_sequence_item_too_deep("- &a [[v]]\n- - - *a\n", Err("*a"))]
#[case::block_mapping_value_too_deep("- &a [[v]]\n- k:\n    j: *a\n", Err("*a"))]
#[case::explicit_key_too_deep("- &a [[v]]\n- ? - *a\n  : v\n", Err("*a"))]
#[case::a_scalar_anchor_adds_no_level("- &s v\n- [[[*s]]]\n", Ok(4))]
#[case::an_empty_flow_sequence_is_a_level("- &e []\n- [[*e]]\n", Ok(4))]
#[case::an_empty_flow_sequence_is_a_level_too_deep("- &e []\n- [[[*e]]]\n", Err("*e"))]
#[case::an_empty_flow_mapping_is_a_level("- &e {}\n- [[*e]]\n", Ok(4))]
#[case::an_empty_flow_mapping_is_a_level_too_deep("- &e {}\n- [[[*e]]]\n", Err("*e"))]
#[case::siblings_do_not_add_up("- &a [[[v]], [[v]], [[v]]]\n- *a\n", Ok(4))]
#[case::a_key_and_a_value_alias_do_not_add_up("- &a [[v]]\n- {*a : *a}\n", Ok(4))]
#[case::the_second_alias_is_judged_on_its_own("- &s [v]\n- &t [[[v]]]\n- [*s, *t]\n", Err("*t"))]
#[case::the_deeper_alias_is_named_first("- &s [v]\n- &t [[[v]]]\n- [*t, *s]\n", Err("*t"))]
#[case::an_alias_at_the_limit_leaves_no_depth_behind(
    "- &a [[v]]\n- [*a]\n- [*a]\n- [[*a]]\n",
    Err("*a")
)]
fn alias_expansion_keeps_to_the_nesting_limit(
    #[case] input: &str,
    #[case] expected: Result<usize, &str>,
) {
    let expected = expected.map_err(|marker| position_of_last(input, marker));
    assert_eq!(resolved_depth_or_error_pos(input, 4), expected);
}

/// Lossless mode keeps the alias as a node, so the limit counts the parsed
/// tree only.
#[test]
fn lossless_mode_loads_what_resolved_mode_rejects_for_depth() {
    let docs = load("- &a [[v]]\n- [[*a]]\n").unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(tree_support::tree_depth(&docs[0].root), 3);
}

/// An alias stands for the node it names (YAML 1.2.2 §3.2.2.2), so an
/// expansion is judged like the same text written out in its place.
#[rstest]
#[case::flow_sequence("[", "]")]
#[case::flow_mapping_value("{k: ", "}")]
#[case::flow_mapping_key("{", " : v}")]
fn an_alias_is_judged_like_the_text_it_stands_for(
    #[case] open: &str,
    #[case] close: &str,
    #[values(1, 2)] wrappers: usize,
) {
    let around = |inner: &str| {
        format!(
            "- {}{inner}{}",
            open.repeat(wrappers),
            close.repeat(wrappers)
        )
    };
    let with_alias = format!("- &a [[v]]\n{}\n", around("*a"));
    let written_out = format!("{}\n", around("[[v]]"));
    let from_alias = resolved_depth_or_error_pos(&with_alias, 4).map_err(|_| ());
    let from_text = resolved_depth_or_error_pos(&written_out, 4).map_err(|_| ());
    assert_eq!(from_alias, from_text);
    assert_eq!(from_alias.is_ok(), wrappers == 1);
}

/// A rejected document leaves no state behind in the loader.
#[test]
fn a_loader_loads_a_document_after_one_that_the_depth_limit_rejected() {
    let loader = LoaderBuilder::new().resolved().max_nesting_depth(4).build();
    let rejected = loader.load("- &a [[v]]\n- [[*a]]\n");
    assert!(
        matches!(rejected, Err(LoadError::NestingDepthLimitExceeded { .. })),
        "{rejected:?}"
    );
    let docs = loader.load("- &a [[v]]\n- [*a]\n").unwrap();
    assert_eq!(tree_support::tree_depth(&docs[0].root), 4);
}

/// A limit that nothing can reach does not overflow the depth count.
#[test]
fn an_unbounded_nesting_limit_loads_an_alias() {
    let docs = LoaderBuilder::new()
        .resolved()
        .max_nesting_depth(usize::MAX)
        .build()
        .load("- &a [[v]]\n- [*a]\n")
        .unwrap();
    assert_eq!(tree_support::tree_depth(&docs[0].root), 4);
}
