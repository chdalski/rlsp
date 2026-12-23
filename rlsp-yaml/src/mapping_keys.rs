// SPDX-License-Identifier: MIT

//! What the key of a mapping entry is, for comparing it with the other keys
//! of its mapping.
//!
//! Two keys are the same key when the parser reads the same type and value
//! in them, under the schema of their document (YAML 1.2.2 and YAML 1.1,
//! section 3.2.1.3).  This module takes type and value from the parser and
//! holds no spelling of its own.  Where the parser gives no value, two keys
//! are the same only with equal tag and text, so that a value nobody knows
//! never makes two different keys one.

use std::cell::OnceCell;

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::schema::{resolve_scalar, scalar_value};
use rlsp_yaml_parser::{ResolvedTag, ScalarValue, Schema, Span};

use crate::navigation::collect_anchored_nodes;

/// The tag of the merge key of YAML 1.1 (<https://yaml.org/type/merge.html>).
pub(crate) const MERGE_TAG: &str = "tag:yaml.org,2002:merge";

/// What a scalar or alias key is when it is compared with another key.
///
/// Two keys are the same key exactly when their readings are equal.  The
/// order has no meaning; it lets equal readings be found by sorting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeyReading<'a> {
    /// The null value.
    Null,
    /// A boolean.
    Bool(bool),
    /// An integer with a value that fits 64 bits.
    Int(i64),
    /// A float, as the bits of its value: one pattern for every
    /// not-a-number, and one for both zeros.
    Float(u64),
    /// A key the parser gives no value of its own: a string, a scalar with a
    /// tag the schema does not know or whose type does not read the text, an
    /// integer outside 64 bits, a decimal too large for a float, a timestamp
    /// of YAML 1.1.  The same key only with the same tag and text.
    Text {
        /// The tag of the node: the written one, else the resolved one.
        tag: Option<&'a str>,
        /// The text of the scalar.
        text: &'a str,
    },
    /// An alias.  Compared by its name and by the anchor it stands for, not
    /// by the node behind it.
    Alias {
        /// The name after `*`.
        name: &'a str,
        /// Where the anchor it refers to starts: the last one of that name
        /// before the alias in its document.  `None` without one.
        definition: Option<u32>,
    },
}

/// An entry whose key is the same key as that of an earlier entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Duplicate {
    /// The index of the entry in its mapping.
    pub entry: usize,
    /// The index of the nearest earlier entry with the same key.
    pub earlier: usize,
}

/// The keys of one document: how each is read, and which are duplicates.
pub struct MappingKeys<'a> {
    document: &'a Document<Span>,
    /// The anchored nodes of the document, sorted by the name and the start
    /// of their anchor, collected when the first alias asks: most documents
    /// have no alias key.
    anchors: OnceCell<Vec<(&'a str, u32, &'a Node<Span>)>>,
}

impl<'a> MappingKeys<'a> {
    /// The keys of `document`, read with the schema it was loaded with.
    #[must_use]
    pub const fn of(document: &'a Document<Span>) -> Self {
        Self {
            document,
            anchors: OnceCell::new(),
        }
    }

    /// What `key` is when compared with another key, or `None` for a
    /// collection: collection keys are not compared.
    #[must_use]
    pub fn reading(&self, key: &'a Node<Span>) -> Option<KeyReading<'a>> {
        match key {
            Node::Scalar { value, tag, .. } => {
                Some(scalar_reading(self.document.schema, tag.as_deref(), value))
            }
            Node::Alias { name, loc, .. } => Some(KeyReading::Alias {
                name,
                definition: self.definition_of(name, loc.start),
            }),
            Node::Mapping { .. } | Node::Sequence { .. } => None,
        }
    }

    /// The entries of `entries` whose key is the same key as that of an
    /// earlier entry, in the order of the entries, each with the nearest
    /// earlier entry of that key.
    ///
    /// Sorts the readings, so the work is `n log n` comparisons whatever the
    /// keys are, and the same in every process.
    #[must_use]
    pub fn duplicates(&self, entries: &'a [(Node<Span>, Node<Span>)]) -> Vec<Duplicate> {
        if entries.len() < 2 {
            return Vec::new();
        }
        // Sorted by fingerprint, so that every comparison is of two numbers.
        // The fingerprint only finds the candidates: keys that share one are
        // read once more and count as the same by their readings alone.
        let mut keys: Vec<(u64, usize)> = entries
            .iter()
            .enumerate()
            .filter_map(|(index, (key, _))| Some((fingerprint(self.reading(key)?), index)))
            .collect();
        keys.sort_unstable();
        let mut duplicates: Vec<Duplicate> = keys
            .chunk_by(|(fingerprint, _), (next, _)| fingerprint == next)
            .filter(|candidates| candidates.len() > 1)
            .flat_map(|candidates| self.equal_readings(entries, candidates))
            .collect();
        duplicates.sort_unstable_by_key(|duplicate| duplicate.entry);
        duplicates
    }

    /// Whether `duplicate` of `duplicates`, the duplicates of `entries`, is
    /// one that YAML 1.2 alone takes for a duplicate: the document is read as
    /// YAML 1.2, one earlier entry has the key and no other, and YAML 1.1
    /// reads two different keys from the pair (`yes` beside `"yes"`).
    ///
    /// With more than one earlier entry the answer is no: what YAML 1.1 makes
    /// of the others is not what the pair shows.
    #[must_use]
    pub fn is_duplicate_for_yaml12_alone(
        &self,
        entries: &'a [(Node<Span>, Node<Span>)],
        duplicates: &[Duplicate],
        duplicate: Duplicate,
    ) -> bool {
        // The cheap questions first: the readings are asked of the parser.
        self.document.schema == Schema::Core
            && duplicates
                .binary_search_by_key(&duplicate.earlier, |earlier| earlier.entry)
                .is_err()
            && entries
                .get(duplicate.entry)
                .zip(entries.get(duplicate.earlier))
                .is_some_and(|((key, _), (earlier, _))| {
                    yaml11_reading(key)
                        .zip(yaml11_reading(earlier))
                        .is_some_and(|(key, earlier)| key != earlier)
                })
    }

    /// The duplicates among `candidates`, the entries of one fingerprint.
    fn equal_readings(
        &self,
        entries: &'a [(Node<Span>, Node<Span>)],
        candidates: &[(u64, usize)],
    ) -> Vec<Duplicate> {
        let mut readings: Vec<(KeyReading<'a>, usize)> = candidates
            .iter()
            .filter_map(|(_, index)| {
                let (key, _) = entries.get(*index)?;
                Some((self.reading(key)?, *index))
            })
            .collect();
        readings.sort_unstable();
        readings
            .windows(2)
            .filter_map(|pair| match pair {
                [(earlier_reading, earlier), (reading, entry)] if earlier_reading == reading => {
                    Some(Duplicate {
                        entry: *entry,
                        earlier: *earlier,
                    })
                }
                _ => None,
            })
            .collect()
    }

    /// Where the anchor starts that an alias `name` at `alias_start` refers
    /// to: the last anchor of that name that starts before the alias.
    pub(crate) fn definition_of(&self, name: &str, alias_start: u32) -> Option<u32> {
        self.anchor_of(name, alias_start).map(|(start, _)| start)
    }

    /// The node an alias `name` at `alias_start` refers to: the one with the
    /// last anchor of that name that starts before the alias (YAML 1.2.2
    /// section 7.1).
    pub(crate) fn target_of(&self, name: &str, alias_start: u32) -> Option<&'a Node<Span>> {
        self.anchor_of(name, alias_start).map(|(_, node)| node)
    }

    /// The start and the node of the anchor that an alias `name` at
    /// `alias_start` refers to.
    fn anchor_of(&self, name: &str, alias_start: u32) -> Option<(u32, &'a Node<Span>)> {
        let anchors = self.anchors.get_or_init(|| {
            let mut anchors: Vec<(&str, u32, &Node<Span>)> = collect_anchored_nodes(self.document)
                .into_iter()
                .map(|(name, span, node)| (name, span.start, node))
                .collect();
            anchors.sort_unstable_by_key(|(name, start, _)| (*name, *start));
            anchors
        });
        let after =
            anchors.partition_point(|(anchor, start, _)| (*anchor, *start) < (name, alias_start));
        anchors
            .get(after.checked_sub(1)?)
            .filter(|(anchor, ..)| *anchor == name)
            .map(|(_, start, node)| (*start, *node))
    }

    /// Whether an alias has asked for its anchor, which collects the anchors
    /// of the document.
    #[cfg(test)]
    pub(crate) fn has_collected_anchors(&self) -> bool {
        self.anchors.get().is_some()
    }
}

/// What YAML 1.1 reads in the scalar key `key`, whatever its document was
/// loaded with.
///
/// The written tag decides, else the tag the YAML 1.1 schema resolves.
/// `None` for a key that is no scalar, and where YAML 1.1 reads no value of
/// the tag's type from the text (`!!int 0o17`): what nobody knows is neither
/// the same as another key nor different from it.
#[must_use]
pub fn yaml11_reading(key: &Node<Span>) -> Option<KeyReading<'_>> {
    let Node::Scalar {
        value, tag, style, ..
    } = key
    else {
        return None;
    };
    let tag = if key.tag_loc().is_some() {
        tag.as_deref()?
    } else {
        resolve_scalar(Schema::Yaml11, *style, value, None)
            .ok()??
            .as_str()
    };
    scalar_value(Schema::Yaml11, tag, value)?;
    Some(scalar_reading(Schema::Yaml11, Some(tag), value))
}

/// The reading of a scalar key with the tag `tag` and the text `text` under
/// `schema`.
pub(crate) fn scalar_reading<'a>(
    schema: Schema,
    tag: Option<&'a str>,
    text: &'a str,
) -> KeyReading<'a> {
    let as_text = KeyReading::Text { tag, text };
    let Some(tag) = tag else {
        return as_text;
    };
    // The common case, and no value to ask the parser for.
    if tag == ResolvedTag::Str.as_str() {
        return as_text;
    }
    // `!!merge <<` is the merge key of its mapping, as the plain `<<` is,
    // which the parser reads as a string.
    if tag == MERGE_TAG && text == "<<" {
        return KeyReading::Text {
            tag: Some(ResolvedTag::Str.as_str()),
            text,
        };
    }
    match scalar_value(schema, tag, text) {
        Some(ScalarValue::Null) => KeyReading::Null,
        Some(ScalarValue::Bool(boolean)) => KeyReading::Bool(boolean),
        Some(ScalarValue::Int(Some(integer))) => KeyReading::Int(integer),
        Some(ScalarValue::Float(float)) if spells(text, float) => KeyReading::Float(bits(float)),
        // No value, a value this code does not know, or the text itself.
        Some(ScalarValue::Int(None) | ScalarValue::Float(_) | ScalarValue::Str | _) | None => {
            as_text
        }
    }
}

/// Whether `scalar` spells the float `float`.  A decimal too large for a float
/// reads as an infinity that the text does not spell: an infinity written as
/// one has no digit.
fn spells(scalar: &str, float: f64) -> bool {
    !float.is_infinite() || !scalar.bytes().any(|byte| byte.is_ascii_digit())
}

/// The bits two equal floats share: every not-a-number has one pattern, and
/// so have the two zeros.
fn bits(float: f64) -> u64 {
    if float.is_nan() {
        f64::NAN.to_bits()
    } else if float == 0.0 {
        0.0_f64.to_bits()
    } else {
        float.to_bits()
    }
}

/// A number that equal readings share (64-bit FNV-1a over the reading).
fn fingerprint(reading: KeyReading<'_>) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let add = |hash: u64, bytes: &[u8]| {
        bytes.iter().fold(hash, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(PRIME)
        })
    };
    match reading {
        KeyReading::Null => add(OFFSET, &[0]),
        KeyReading::Bool(boolean) => add(OFFSET, &[1, u8::from(boolean)]),
        KeyReading::Int(integer) => add(add(OFFSET, &[2]), &integer.to_le_bytes()),
        KeyReading::Float(bits) => add(add(OFFSET, &[3]), &bits.to_le_bytes()),
        // The tag is left out: nearly every key is a string, and two keys of
        // one text and two tags are told apart by their readings.
        KeyReading::Text { text, .. } => add(add(OFFSET, &[4]), text.as_bytes()),
        KeyReading::Alias { name, definition } => {
            let named = add(add(OFFSET, &[5]), name.as_bytes());
            add(
                add(named, &[0xff]),
                &definition.map_or(u64::MAX, u64::from).to_le_bytes(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::server::YamlVersion;
    use crate::test_utils::parse_docs_as;

    /// The pairs `(entry, earlier)` of the duplicates in the root mapping of
    /// the first document of `yaml`, read as `version`.
    fn duplicates_in(yaml: &str, version: YamlVersion) -> Vec<(usize, usize)> {
        let docs = parse_docs_as(yaml, version);
        let [document, ..] = docs.as_slice() else {
            panic!("{yaml:?} has no document");
        };
        let Node::Mapping { entries, .. } = &document.root else {
            panic!("{yaml:?} is no mapping");
        };
        MappingKeys::of(document)
            .duplicates(entries)
            .into_iter()
            .map(|duplicate| (duplicate.entry, duplicate.earlier))
            .collect()
    }

    #[test]
    fn each_duplicate_names_the_nearest_earlier_entry_in_entry_order() {
        assert_eq!(
            duplicates_in("b: 1\na: 2\nb: 3\na: 4\nb: 5\n", YamlVersion::V1_2),
            [(2, 0), (3, 1), (4, 2)]
        );
    }

    #[test]
    fn a_mapping_without_equal_keys_has_no_duplicate() {
        assert_eq!(
            duplicates_in("a: 1\nb: 2\n? [x]\n: 3\n? [x]\n: 4\n", YamlVersion::V1_2),
            []
        );
    }

    // A fingerprint only shortens comparisons: readings of one fingerprint
    // are told apart by the readings themselves.
    #[rstest]
    #[case::one_text_with_two_tags("!a k: 1\n!b k: 2\n")]
    #[case::integer_and_its_text("1: 1\n\"1\": 2\n")]
    fn readings_that_differ_are_no_duplicates(#[case] yaml: &str) {
        assert_eq!(duplicates_in(yaml, YamlVersion::V1_2), []);
    }

    // The three keys share a fingerprint, and the two equal ones do not stand
    // next to each other in the order of the entries.
    #[test]
    fn equal_keys_are_found_among_keys_of_one_fingerprint() {
        assert_eq!(
            duplicates_in("!a k: 1\n!b k: 2\n!a k: 3\n", YamlVersion::V1_2),
            [(2, 0)]
        );
    }

    #[test]
    fn equal_readings_have_equal_fingerprints() {
        let docs = parse_docs_as("0x1F: 1\n31: 2\n", YamlVersion::V1_2);
        let [document] = docs.as_slice() else {
            panic!("one document");
        };
        let Node::Mapping { entries, .. } = &document.root else {
            panic!("a mapping");
        };
        let keys = MappingKeys::of(document);
        let readings: Vec<_> = entries
            .iter()
            .filter_map(|(key, _)| keys.reading(key))
            .collect();

        assert_eq!(readings, [KeyReading::Int(31), KeyReading::Int(31)]);
        assert_eq!(
            readings.iter().map(|r| fingerprint(*r)).collect::<Vec<_>>(),
            [fingerprint(KeyReading::Int(31)); 2]
        );
    }
}
