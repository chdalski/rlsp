// SPDX-License-Identifier: MIT

//! What a code action that rewrites a scalar needs to know when the scalar
//! is a mapping key: the other keys of its mapping, and whether one of them
//! may be the same key as the rewritten one.
//!
//! Two keys that become one are one entry for a program that loads the file,
//! and a value is lost without a message.  An action that rewrites a key
//! asks here before it offers its edit.

use std::collections::HashSet;

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::schema::resolve_scalar;
use rlsp_yaml_parser::{Document, ResolvedTag, ScalarStyle, Schema, Span};

use crate::mapping_keys::{KeyReading, MERGE_TAG, MappingKeys, scalar_reading};
use crate::navigation::collect_anchor_alias_entries;

/// What the title of a fix says that puts a key in quotes.
pub(super) const MAKE_THE_KEY_TEXT: &str = "Make the key text";

/// A scalar of a document, and where it stands.
pub(super) struct Found<'a> {
    pub(super) scalar: &'a Node<Span>,
    /// The mapping the scalar is a key of, when it is a key.
    pub(super) mapping: Option<&'a Node<Span>>,
    /// The other keys of the scalar's mapping, when the scalar is a key.
    pub(super) other_keys: Option<Vec<&'a Node<Span>>>,
    /// Whether the scalar lies inside a key that is a collection.
    pub(super) inside_a_key: bool,
    /// The key of the entry whose value the scalar is, when it is one.
    pub(super) key_of_value: Option<&'a Node<Span>>,
}

/// Where a scalar stands, for an action that rewrites it.
pub(super) enum Site<'a> {
    /// No key and inside none: rewriting it changes no key.
    Value,
    /// A key of `mapping`, beside `other_keys`.
    Key {
        mapping: &'a Node<Span>,
        other_keys: Vec<&'a Node<Span>>,
    },
    /// Inside a key that is a collection: rewriting it changes that key.
    InsideAKey,
}

impl<'a> Found<'a> {
    /// Where the scalar stands. A scalar inside a collection key can be a key
    /// of a mapping there too (`? {on: 1}`): it counts as inside a key.
    pub(super) fn into_site(self) -> Site<'a> {
        if self.inside_a_key {
            return Site::InsideAKey;
        }
        match (self.mapping, self.other_keys) {
            (Some(mapping), Some(other_keys)) => Site::Key {
                mapping,
                other_keys,
            },
            (None, None) => Site::Value,
            // One without the other is not built; no rewrite is safe to offer.
            (Some(_), None) | (None, Some(_)) => Site::InsideAKey,
        }
    }
}

/// The spelling a rewrite gives a key.
#[derive(Clone, Copy)]
pub(super) enum NewSpelling<'a> {
    /// The text in quotes: a string for every reader.
    Quoted(&'a str),
    /// A plain scalar: each reader types it anew.
    Plain(&'a str),
}

/// Why a key cannot be rewritten, as far as the documents before the edit
/// show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Against {
    /// The mapping holds the key more than once already.
    WrittenTwice,
    /// The new key may be the same key as another one of its mapping.
    SameAsAnother,
    /// An alias uses the key's anchor.
    AnchorInUse,
    /// A merge key brings the mapping into another one.
    Merged,
    /// An alias may bring the mapping into a key that is a collection.
    InAKeyByAlias,
}

/// Why `key`, a key of `mapping` beside `other_keys` in `document`, cannot be
/// rewritten to `new`.
///
/// The new key is compared under YAML 1.2 and under YAML 1.1, whatever the
/// document was read as: the file may be loaded by a program of either. A
/// reading that is not known counts as a collision.
pub(super) fn reason_against_rewriting(
    key: &Node<Span>,
    mapping: &Node<Span>,
    other_keys: &[&Node<Span>],
    document: &Document<Span>,
    new: NewSpelling<'_>,
) -> Option<Against> {
    // Another key that is the same key today: with one of the two rewritten
    // the duplicate would no longer be reported.
    let keys = MappingKeys::of(document);
    let today = keys.reading(key);
    let written_twice = other_keys
        .iter()
        .any(|other| matches!(other, Node::Scalar { .. }) && keys.reading(other) == today);
    if written_twice {
        return Some(Against::WrittenTwice);
    }
    for reader in [Schema::Core, Schema::Yaml11] {
        let reading = match new {
            NewSpelling::Quoted(text) => KeyReading::Text {
                tag: Some(ResolvedTag::Str.as_str()),
                text,
            },
            NewSpelling::Plain(text) => {
                let Some(tag) = resolve_scalar(reader, ScalarStyle::Plain, text, None)
                    .ok()
                    .flatten()
                else {
                    return Some(Against::SameAsAnother);
                };
                scalar_reading(reader, Some(tag.as_str()), text)
            }
        };
        if other_keys
            .iter()
            .any(|other| may_be_the_same_key(other, reading, reader))
        {
            return Some(Against::SameAsAnother);
        }
    }
    // An alias counts by its name, whichever anchor of that name it refers to.
    let aliases: HashSet<&str> = collect_anchor_alias_entries(document)
        .1
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    if key.anchor().is_some_and(|anchor| aliases.contains(anchor)) {
        return Some(Against::AnchorInUse);
    }
    if is_merged_into_another(&document.root, mapping) {
        return Some(Against::Merged);
    }
    may_lie_in_a_key_through_an_alias(&document.root, mapping, &aliases)
        .then_some(Against::InAKeyByAlias)
}

/// The first scalar under `node`, keys before their values, that
/// `is_the_scalar` takes.  The caller's test sees scalars only.
pub(super) fn find_scalar<'a>(
    node: &'a Node<Span>,
    is_the_scalar: &dyn Fn(&Node<Span>) -> bool,
) -> Option<Found<'a>> {
    match node {
        Node::Scalar { .. } if is_the_scalar(node) => Some(Found {
            scalar: node,
            mapping: None,
            other_keys: None,
            inside_a_key: false,
            key_of_value: None,
        }),
        Node::Scalar { .. } | Node::Alias { .. } => None,
        Node::Mapping { entries, .. } => entries.iter().enumerate().find_map(|(at, (k, v))| {
            if let Some(found) = find_scalar(k, is_the_scalar) {
                // The found scalar is this key itself, or lies inside it.
                let is_this_key = std::ptr::eq(found.scalar, k);
                return Some(if is_this_key {
                    Found {
                        scalar: k,
                        mapping: Some(node),
                        other_keys: Some(
                            entries
                                .iter()
                                .enumerate()
                                .filter(|(other, _)| *other != at)
                                .map(|(_, (key, _))| key)
                                .collect(),
                        ),
                        inside_a_key: false,
                        key_of_value: None,
                    }
                } else {
                    Found {
                        inside_a_key: true,
                        ..found
                    }
                });
            }
            let found = find_scalar(v, is_the_scalar)?;
            Some(if std::ptr::eq(found.scalar, v) {
                Found {
                    key_of_value: Some(k),
                    ..found
                }
            } else {
                found
            })
        }),
        Node::Sequence { items, .. } => items
            .iter()
            .find_map(|item| find_scalar(item, is_the_scalar)),
    }
}

/// Whether a reader with the schema `reader` takes the key `key` for the same
/// key as `reading`, or may do so: an alias and a merge key (a plain `<<`, or
/// a key with the merge tag) stand for nodes this check does not follow, so
/// they count.
///
/// A key without a written tag is read anew with `reader`; a written tag
/// stays.  `reading` must be a reading under `reader` too: a reading of one
/// schema compared with keys read by the other misses the keys that become
/// one.
pub(super) fn may_be_the_same_key(
    key: &Node<Span>,
    reading: KeyReading<'_>,
    reader: Schema,
) -> bool {
    match key {
        Node::Scalar {
            value, style, tag, ..
        } => {
            let is_that_key = |tag: &str| scalar_reading(reader, Some(tag), value) == reading;
            if key.tag_loc().is_some() {
                // A key with the merge tag is a merge key whatever its text.
                return tag
                    .as_deref()
                    .is_some_and(|tag| tag == MERGE_TAG || is_that_key(tag));
            }
            if *style == ScalarStyle::Plain && value == "<<" {
                return true;
            }
            // A reading that is not known counts as a collision.
            resolve_scalar(reader, *style, value, None)
                .ok()
                .flatten()
                .is_none_or(|tag| is_that_key(tag.as_str()))
        }
        Node::Alias { .. } => true,
        Node::Mapping { .. } | Node::Sequence { .. } => false,
    }
}

/// Whether `key` is a merge key: a plain `<<`, or a key with the merge tag.
fn is_merge_key(key: &Node<Span>) -> bool {
    match key {
        Node::Scalar {
            value, style, tag, ..
        } => {
            if key.tag_loc().is_some() {
                tag.as_deref() == Some(MERGE_TAG)
            } else {
                *style == ScalarStyle::Plain && value == "<<"
            }
        }
        Node::Alias { .. } | Node::Mapping { .. } | Node::Sequence { .. } => false,
    }
}

/// Whether a merge key of the document `root` brings `mapping` into another
/// mapping.
///
/// A merge key takes a mapping, an alias to one, or a sequence of these, and
/// the sequence can itself come through an alias.  So `mapping` is brought in
/// where a merge key has for its value, or for an item of its value: that
/// very mapping, an alias with the name of its anchor, or an alias with the
/// name of the anchor of a sequence that holds one of the two.
///
/// An alias counts by its name alone, whichever anchor of that name it
/// refers to.  The keys of `mapping` then stand beside the keys of the other
/// mapping too, which no check of `mapping` alone sees.
fn is_merged_into_another(root: &Node<Span>, mapping: &Node<Span>) -> bool {
    let mut merged = Merged {
        mapping,
        aliases: HashSet::new(),
        written_under_a_merge_key: false,
    };
    merged.collect(root);
    merged.written_under_a_merge_key
        || mapping
            .anchor()
            .is_some_and(|anchor| merged.aliases.contains(anchor))
        || merged.holds_the_mapping_in_a_merged_sequence(root)
}

/// What the merge keys of a document bring in.
struct Merged<'a> {
    mapping: &'a Node<Span>,
    /// The names of the aliases that a merge key has for its value or for an
    /// item of its value.
    aliases: HashSet<&'a str>,
    /// Whether `mapping` itself is the value of a merge key, or an item of it.
    written_under_a_merge_key: bool,
}

impl<'a> Merged<'a> {
    fn collect(&mut self, node: &'a Node<Span>) {
        match node {
            Node::Mapping { entries, .. } => {
                for (key, value) in entries {
                    if is_merge_key(key) {
                        match value {
                            Node::Sequence { items, .. } => {
                                for item in items {
                                    self.take(item);
                                }
                            }
                            Node::Scalar { .. } | Node::Mapping { .. } | Node::Alias { .. } => {
                                self.take(value);
                            }
                        }
                    }
                    self.collect(key);
                    self.collect(value);
                }
            }
            Node::Sequence { items, .. } => {
                for item in items {
                    self.collect(item);
                }
            }
            Node::Scalar { .. } | Node::Alias { .. } => {}
        }
    }

    /// Notes `merged`, the value of a merge key or an item of it.
    fn take(&mut self, merged: &'a Node<Span>) {
        match merged {
            Node::Alias { name, .. } => {
                self.aliases.insert(name.as_str());
            }
            Node::Scalar { .. } | Node::Mapping { .. } | Node::Sequence { .. } => {
                self.written_under_a_merge_key |= std::ptr::eq(merged, self.mapping);
            }
        }
    }

    /// Whether a sequence under `node` whose anchor a merge key names holds
    /// the mapping, or an alias with the name of its anchor.
    fn holds_the_mapping_in_a_merged_sequence(&self, node: &Node<Span>) -> bool {
        let is_the_mapping = |item: &Node<Span>| match item {
            Node::Alias { name, .. } => self.mapping.anchor() == Some(name.as_str()),
            Node::Scalar { .. } | Node::Mapping { .. } | Node::Sequence { .. } => {
                std::ptr::eq(item, self.mapping)
            }
        };
        match node {
            Node::Mapping { entries, .. } => entries.iter().any(|(key, value)| {
                self.holds_the_mapping_in_a_merged_sequence(key)
                    || self.holds_the_mapping_in_a_merged_sequence(value)
            }),
            Node::Sequence { items, .. } => {
                let is_merged = node
                    .anchor()
                    .is_some_and(|anchor| self.aliases.contains(anchor));
                (is_merged && items.iter().any(is_the_mapping))
                    || items
                        .iter()
                        .any(|item| self.holds_the_mapping_in_a_merged_sequence(item))
            }
            Node::Scalar { .. } | Node::Alias { .. } => false,
        }
    }
}

/// Whether an alias may bring `mapping` into a key that is a collection: the
/// mapping, or a node around it, has an anchor that an alias of the document
/// names, and some key of the document is an alias or holds one.
///
/// A rewritten key of `mapping` could then make that collection key the same
/// key as another one of its mapping, as for a mapping written inside a key.
/// Names alone count, and the two halves are not matched: the answer is
/// `true` more often than a duplicate could arise, never less.
fn may_lie_in_a_key_through_an_alias(
    root: &Node<Span>,
    mapping: &Node<Span>,
    aliases: &HashSet<&str>,
) -> bool {
    lies_under_an_anchor_in_use(root, mapping, aliases) == Some(true) && has_an_alias_in_a_key(root)
}

/// For `mapping` at or under `node`: whether it, or a node around it up to
/// `node`, has an anchor named in `aliases`.  `None` where `mapping` is not
/// there.
fn lies_under_an_anchor_in_use(
    node: &Node<Span>,
    mapping: &Node<Span>,
    aliases: &HashSet<&str>,
) -> Option<bool> {
    let in_use = node.anchor().is_some_and(|anchor| aliases.contains(anchor));
    if std::ptr::eq(node, mapping) {
        return Some(in_use);
    }
    let under = |child| lies_under_an_anchor_in_use(child, mapping, aliases);
    let below = match node {
        Node::Mapping { entries, .. } => entries
            .iter()
            .find_map(|(key, value)| under(key).or_else(|| under(value))),
        Node::Sequence { items, .. } => items.iter().find_map(under),
        Node::Scalar { .. } | Node::Alias { .. } => None,
    }?;
    Some(in_use || below)
}

/// Whether a key under `node` is an alias or holds one.
fn has_an_alias_in_a_key(node: &Node<Span>) -> bool {
    match node {
        Node::Mapping { entries, .. } => entries
            .iter()
            .any(|(key, value)| holds_an_alias(key) || has_an_alias_in_a_key(value)),
        Node::Sequence { items, .. } => items.iter().any(has_an_alias_in_a_key),
        Node::Scalar { .. } | Node::Alias { .. } => false,
    }
}

fn holds_an_alias(node: &Node<Span>) -> bool {
    match node {
        Node::Alias { .. } => true,
        Node::Mapping { entries, .. } => entries
            .iter()
            .any(|(key, value)| holds_an_alias(key) || holds_an_alias(value)),
        Node::Sequence { items, .. } => items.iter().any(holds_an_alias),
        Node::Scalar { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use rlsp_yaml_parser::ResolvedTag;

    use super::*;
    use crate::test_utils::parse_docs;

    /// Whether the key of the last entry of the mapping `yaml` may be the
    /// same key as `reading` for `reader`.
    fn last_key_may_be(yaml: &str, reading: KeyReading<'_>, reader: Schema) -> bool {
        let docs = parse_docs(yaml);
        let Some(Node::Mapping { entries, .. }) = docs.first().map(|doc| &doc.root) else {
            panic!("a mapping: {yaml:?}");
        };
        let (key, _) = entries.last().expect("an entry");
        may_be_the_same_key(key, reading, reader)
    }

    const ONE_AS_TEXT: KeyReading<'static> = KeyReading::Text {
        tag: Some(ResolvedTag::Str.as_str()),
        text: "1",
    };

    #[rstest]
    #[case::double_quoted("\"1\": 0\n", true)]
    #[case::single_quoted("'1': 0\n", true)]
    #[case::string_tag("!!str 1: 0\n", true)]
    #[case::plain_number("1: 0\n", false)]
    #[case::unknown_tag("!x 1: 0\n", false)]
    #[case::other_text("\"2\": 0\n", false)]
    fn a_text_reading_meets_the_keys_that_are_that_text(#[case] yaml: &str, #[case] same: bool) {
        for reader in [Schema::Core, Schema::Yaml11] {
            assert_eq!(
                last_key_may_be(yaml, ONE_AS_TEXT, reader),
                same,
                "{reader:?}"
            );
        }
    }

    #[rstest]
    #[case::hexadecimal("0x1F: 0\n", KeyReading::Int(31), Schema::Core, true)]
    #[case::hexadecimal_for_yaml_1_1("0x1F: 0\n", KeyReading::Int(31), Schema::Yaml11, true)]
    #[case::its_text("\"31\": 0\n", KeyReading::Int(31), Schema::Core, false)]
    #[case::leading_zero_is_decimal_for_yaml_1_2(
        "010: 0\n",
        KeyReading::Int(10),
        Schema::Core,
        true
    )]
    #[case::leading_zero_is_not_octal_for_yaml_1_2(
        "010: 0\n",
        KeyReading::Int(8),
        Schema::Core,
        false
    )]
    #[case::leading_zero_is_octal_for_yaml_1_1(
        "010: 0\n",
        KeyReading::Int(8),
        Schema::Yaml11,
        true
    )]
    #[case::leading_zero_is_not_decimal_for_yaml_1_1(
        "010: 0\n",
        KeyReading::Int(10),
        Schema::Yaml11,
        false
    )]
    #[case::tagged_integer("!!int 31: 0\n", KeyReading::Int(31), Schema::Core, true)]
    fn an_integer_reading_meets_the_keys_the_reader_reads_as_that_integer(
        #[case] yaml: &str,
        #[case] reading: KeyReading<'static>,
        #[case] reader: Schema,
        #[case] same: bool,
    ) {
        assert_eq!(last_key_may_be(yaml, reading, reader), same);
    }

    // What an alias or a merge key brings in is not followed: they count,
    // whatever the reading.
    #[rstest]
    #[case::alias("&a k: 0\n*a : 1\n", true)]
    #[case::plain_merge_key("x: &m {p: 1}\n<<: *m\n", true)]
    #[case::merge_tag_on_another_text("x: &m {p: 1}\n!!merge y: *m\n", true)]
    #[case::quoted_merge_text("\"<<\": 0\n", false)]
    #[case::sequence_key("? [a]\n: 0\n", false)]
    #[case::mapping_key("? {a: 1}\n: 0\n", false)]
    fn an_alias_and_a_merge_key_count_and_a_collection_key_does_not(
        #[case] yaml: &str,
        #[case] counts: bool,
    ) {
        for reader in [Schema::Core, Schema::Yaml11] {
            for reading in [ONE_AS_TEXT, KeyReading::Int(31)] {
                assert_eq!(last_key_may_be(yaml, reading, reader), counts, "{reader:?}");
            }
        }
    }

    /// The scalars `find_scalar` reports for the text `wanted` in `yaml`: the
    /// number of other keys, and whether the scalar lies inside a key.
    fn found(yaml: &str, wanted: &str) -> Option<(Option<usize>, bool)> {
        let docs = parse_docs(yaml);
        let root = &docs.first().expect("a document").root;
        let found = find_scalar(
            root,
            &|node| matches!(node, Node::Scalar { value, .. } if value == wanted),
        )?;
        assert_eq!(found.mapping.is_some(), found.other_keys.is_some());
        Some((found.other_keys.map(|keys| keys.len()), found.inside_a_key))
    }

    #[rstest]
    #[case::value("a: x\nb: 1\n", "x", Some((None, false)))]
    #[case::key_with_its_other_keys("a: 1\nx: 2\nc: 3\n", "x", Some((Some(2), false)))]
    #[case::only_key("x: 1\n", "x", Some((Some(0), false)))]
    #[case::key_of_a_nested_mapping("m:\n  x: 1\n  b: 2\n", "x", Some((Some(1), false)))]
    #[case::item("- a\n- x\n", "x", Some((None, false)))]
    #[case::item_of_a_key("? [a, x]\n: 1\n", "x", Some((None, true)))]
    #[case::key_inside_a_key("? {x: 1, b: 2}\n: 1\n", "x", Some((Some(1), true)))]
    #[case::key_before_its_value("x: x\n", "x", Some((Some(0), false)))]
    #[case::absent("a: 1\n", "x", None)]
    fn the_lookup_says_where_the_scalar_stands(
        #[case] yaml: &str,
        #[case] wanted: &str,
        #[case] expected: Option<(Option<usize>, bool)>,
    ) {
        assert_eq!(found(yaml, wanted), expected);
    }

    /// Whether a merge key of `yaml` brings in the first mapping that has
    /// the key `k`.
    fn the_mapping_of_k_is_merged(yaml: &str) -> bool {
        let docs = parse_docs(yaml);
        let root = &docs.first().expect("a document").root;
        let found = find_scalar(
            root,
            &|node| matches!(node, Node::Scalar { value, .. } if value == "k"),
        )
        .expect("the key k");
        is_merged_into_another(root, found.mapping.expect("a key"))
    }

    #[rstest]
    #[case::by_an_alias("b: &b {k: 1}\nx:\n  <<: *b\n", true)]
    #[case::by_an_alias_in_a_list("a: &a {p: 1}\nb: &b {k: 1}\nx:\n  <<: [*a, *b]\n", true)]
    #[case::written_under_the_merge_key("x:\n  <<: {k: 1}\n  p: 2\n", true)]
    #[case::written_in_a_list_under_the_merge_key("x:\n  <<: [{k: 1}, {p: 1}]\n", true)]
    #[case::by_a_key_with_the_merge_tag("b: &b {k: 1}\nx:\n  !!merge y: *b\n", true)]
    #[case::deep_in_the_document("b: &b {k: 1}\nx:\n  - [{<<: *b}]\n", true)]
    #[case::inside_a_key("b: &b {k: 1}\n? {<<: *b}\n: 1\n", true)]
    #[case::by_an_alias_to_a_sequence_that_holds_it("l: &l [{k: 1}]\nx:\n  <<: *l\n", true)]
    #[case::by_an_alias_to_a_sequence_of_an_alias_to_it(
        "b: &b {k: 1}\nl: &l [*b]\nx:\n  <<: *l\n",
        true
    )]
    #[case::by_an_alias_to_a_sequence_in_a_list("l: &l [{k: 1}]\nx:\n  <<: [*l]\n", true)]
    #[case::alias_that_is_no_merge("b: &b {k: 1}\nx: *b\n", false)]
    #[case::alias_to_its_sequence_that_is_no_merge("l: &l [{k: 1}]\nx: *l\n", false)]
    #[case::merged_sequence_that_does_not_hold_it(
        "b: {k: 1}\nl: &l [{p: 1}]\nx:\n  <<: *l\n",
        false
    )]
    #[case::merge_of_another_mapping("a: &a {p: 1}\nb: &b {k: 1}\nx:\n  <<: *a\n", false)]
    #[case::quoted_merge_text("b: &b {k: 1}\nx:\n  \"<<\": *b\n", false)]
    #[case::its_own_merge_key("a: &a {p: 1}\nb:\n  <<: *a\n  k: 1\n", false)]
    #[case::no_anchor_and_no_merge("b: {k: 1}\n", false)]
    fn a_merge_key_brings_a_mapping_into_another(#[case] yaml: &str, #[case] merged: bool) {
        assert_eq!(the_mapping_of_k_is_merged(yaml), merged);
    }

    /// Whether an alias of `yaml` may bring the first mapping that has the
    /// key `k` into a collection key.
    fn the_mapping_of_k_may_lie_in_a_key(yaml: &str) -> bool {
        let docs = parse_docs(yaml);
        let document = docs.first().expect("a document");
        let found = find_scalar(
            &document.root,
            &|node| matches!(node, Node::Scalar { value, .. } if value == "k"),
        )
        .expect("the key k");
        let aliases = crate::navigation::collect_anchor_alias_entries(document)
            .1
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        may_lie_in_a_key_through_an_alias(&document.root, found.mapping.expect("a key"), &aliases)
    }

    #[rstest]
    #[case::alias_key("b: &b {k: 1}\nm:\n  ? *b\n  : 1\n", true)]
    #[case::alias_key_to_its_sequence("l: &l [{k: 1}]\nm:\n  ? *l\n  : 1\n", true)]
    #[case::alias_inside_a_sequence_key("b: &b {k: 1}\nm:\n  ? [*b]\n  : 1\n", true)]
    #[case::alias_inside_a_mapping_key("b: &b {k: 1}\nm:\n  ? {p: *b}\n  : 1\n", true)]
    #[case::alias_key_through_a_chain("b: &b {k: 1}\nl: &l [*b]\nm:\n  ? *l\n  : 1\n", true)]
    #[case::anchor_two_levels_around("o: &o\n  i:\n    k: 1\nm:\n  ? *o\n  : 1\n", true)]
    #[case::alias_as_a_value_only("b: &b {k: 1}\nx: *b\n", false)]
    #[case::alias_key_and_no_anchor_around("b: {k: 1}\nc: &c 1\nm:\n  ? *c\n  : 1\n", false)]
    #[case::anchor_without_an_alias("b: &b {k: 1}\nm:\n  ? [p]\n  : 1\n", false)]
    #[case::no_anchor_and_no_alias("b: {k: 1}\n", false)]
    fn an_alias_may_bring_a_mapping_into_a_key(#[case] yaml: &str, #[case] may: bool) {
        assert_eq!(the_mapping_of_k_may_lie_in_a_key(yaml), may);
    }

    #[test]
    fn the_test_of_the_caller_sees_scalars_only() {
        let docs = parse_docs("&a k: [1, {b: 2}]\n*a : 3\n");
        let root = &docs.first().expect("a document").root;

        let found = find_scalar(root, &|node| {
            assert!(matches!(node, Node::Scalar { .. }), "{node:?}");
            false
        });

        assert!(found.is_none());
    }
}
