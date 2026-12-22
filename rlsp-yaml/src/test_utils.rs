// SPDX-License-Identifier: MIT

use std::fmt::Write as _;

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{LoaderBuilder, Schema, Span};
use tower_lsp::lsp_types::{Range, Url};

use crate::editing::formatter::YamlFormatOptions;
use crate::parser::ReadAs;
use crate::server::YamlVersion;

/// Parse YAML text into documents. Returns an empty vec on parse error.
#[must_use]
pub fn parse_docs(text: &str) -> Vec<Document<Span>> {
    rlsp_yaml_parser::load(text).unwrap_or_default()
}

/// The documents of `yaml` as the server loads a file of `yaml_version`: each
/// with the schema of its `%YAML` directive, else of `yaml_version`.  Empty
/// when `yaml` does not load.
#[must_use]
pub fn parse_docs_as(yaml: &str, yaml_version: YamlVersion) -> Vec<Document<Span>> {
    let read_as = ReadAs {
        yaml_version,
        ..ReadAs::default()
    };
    read_as.parse(yaml).documents
}

/// The shape of the data of `yaml` as YAML 1.2 and as YAML 1.1 read it.
///
/// It holds structure, scalar values, aliases, anchors and tags; not spans,
/// styles or comments.  Two texts with one signature are the same data for
/// both versions.  Each load reads every document with its schema, whatever a `%YAML`
/// directive says.
///
/// # Panics
///
/// Panics when `yaml` does not load.
#[must_use]
pub fn data_signature(yaml: &str) -> String {
    data_signature_within(yaml, YamlFormatOptions::default().max_nesting_depth)
}

/// [`data_signature`] of a `yaml` that loads within `max_nesting_depth`.
///
/// # Panics
///
/// Panics when `yaml` does not load within `max_nesting_depth`.
#[must_use]
pub fn data_signature_within(yaml: &str, max_nesting_depth: usize) -> String {
    fn walk(node: &Node<Span>, out: &mut String) {
        let props = format!("&{:?} !{:?}", node.anchor(), node_tag(node));
        match node {
            Node::Scalar { value, .. } => {
                let _ = write!(out, "S{props}{value:?};");
            }
            Node::Alias { name, .. } => {
                let _ = write!(out, "A{name};");
            }
            Node::Mapping { entries, .. } => {
                let _ = write!(out, "M{props}(");
                for (key, value) in entries {
                    walk(key, out);
                    walk(value, out);
                }
                out.push_str(");");
            }
            Node::Sequence { items, .. } => {
                let _ = write!(out, "Q{props}[");
                for item in items {
                    walk(item, out);
                }
                out.push_str("];");
            }
        }
    }
    fn node_tag(node: &Node<Span>) -> Option<&str> {
        match node {
            Node::Scalar { tag, .. } | Node::Mapping { tag, .. } | Node::Sequence { tag, .. } => {
                tag.as_deref()
            }
            Node::Alias { .. } => None,
        }
    }
    let mut out = String::new();
    for schema in [Schema::Core, Schema::Yaml11] {
        let loader = LoaderBuilder::new()
            .max_nesting_depth(max_nesting_depth)
            .schema(schema)
            .build();
        let _ = writeln!(out, "{schema:?}:");
        for doc in loader.load(yaml).expect("test input must parse") {
            walk(&doc.root, &mut out);
            out.push('\n');
        }
    }
    out
}

/// The text a client would replace for a single-line `range`: columns are
/// codepoints, lines end at `\n`, `\r\n`, or a lone `\r`.
///
/// # Panics
///
/// Panics when `range` spans lines or starts on a line `yaml` does not have.
#[must_use]
pub fn text_under(yaml: &str, range: Range) -> String {
    assert_eq!(range.start.line, range.end.line, "single-line range");
    yaml.replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .nth(range.start.line as usize)
        .expect("range line exists")
        .chars()
        .skip(range.start.character as usize)
        .take((range.end.character - range.start.character) as usize)
        .collect()
}

/// A stable test file URI for use in unit tests.
///
/// # Panics
///
/// Never panics — the literal `"file:///test.yaml"` is always a valid URL.
#[must_use]
pub fn test_uri() -> Url {
    Url::parse("file:///test.yaml").expect("valid test URI")
}

/// The VS Code extension manifest (`package.json`), so tests can pin that it
/// agrees with the server.
///
/// # Panics
///
/// Panics when the manifest is missing or is not JSON.
#[must_use]
pub fn vscode_manifest() -> serde_json::Value {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("integrations/vscode/package.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("package.json is readable"))
        .expect("package.json is JSON")
}

/// The `contributes.configuration.properties` object of [`vscode_manifest`].
///
/// # Panics
///
/// Panics when the manifest lacks the object.
#[must_use]
pub fn vscode_manifest_properties() -> serde_json::Map<String, serde_json::Value> {
    vscode_manifest()["contributes"]["configuration"]["properties"]
        .as_object()
        .expect("the manifest declares configuration properties")
        .clone()
}

/// `leaf` inside `depth` nested flow sequences: `[[leaf]]` for a depth of 2.
#[must_use]
pub fn nested_flow(depth: usize, leaf: &str) -> String {
    format!("{}{leaf}{}", "[".repeat(depth), "]".repeat(depth))
}

/// `depth` lines of `entry`, each indented one level deeper than the last.
#[must_use]
pub fn staircase(depth: usize, entry: &str) -> String {
    let mut lines = String::new();
    for level in 0..depth {
        writeln!(lines, "{}{entry}", "  ".repeat(level)).unwrap();
    }
    lines
}

/// Assert that `yaml` loads. `parse_docs` returns no documents on a load
/// error, so a test that expects no diagnostics from a deep document passes
/// vacuously unless it first shows that the document loads.
///
/// # Panics
///
/// Panics when `yaml` does not load.
pub fn assert_loads(yaml: &str) {
    assert!(rlsp_yaml_parser::load(yaml).is_ok(), "the text loads");
}

/// The characters of `range` (a range within one line) in `yaml`; lines end
/// at `\n`, `\r\n` or a lone `\r`.
///
/// # Panics
///
/// Panics when the range spans lines or its line does not exist.
#[must_use]
pub fn text_of(yaml: &str, range: Range) -> String {
    assert_eq!(range.start.line, range.end.line, "a one-line range");
    yaml.replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .nth(range.start.line as usize)
        .expect("the line exists")
        .chars()
        .skip(range.start.character as usize)
        .take((range.end.character - range.start.character) as usize)
        .collect()
}
