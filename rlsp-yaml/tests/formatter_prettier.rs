// SPDX-License-Identifier: MIT
//
// Compares the formatter's output with Prettier's.
//
// The comparison inputs are the yaml-test-suite cases and the test documents of
// the formatter fixtures, each only when it loads.  `tests/prettier/expected/`
// holds what the pinned Prettier version prints for each input with default
// options (`<name>.yaml`), or the record that Prettier does not format it
// (`<name>.rejected`).  `tests/prettier/differences` names every input whose
// two outputs differ, with the causes; `tests/prettier/actual/` holds the
// formatter's output for each of those, so a change of it shows in a diff.
//
// `tests/prettier/regenerate.sh` writes `expected/` anew; it needs Node.  This
// test needs neither Node nor Prettier.
//
// `RLSP_PRETTIER=update cargo test -p rlsp-yaml --test formatter_prettier`
// rewrites `actual/` and removes the entries whose outputs agree.  With
// `RLSP_PRETTIER=add` it also lists each new difference without a cause and
// each input Prettier does not format as `rejected`; the test then fails until
// each new entry names its causes.

#![expect(missing_docs, reason = "test code")]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a file that cannot be read fails the test"
)]

mod fixture_sections;
mod suite_cases;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rlsp_yaml::document_store::DocumentStore;
use rlsp_yaml::editing::formatter::{YamlFormatOptions, format_loaded, format_yaml};
use rlsp_yaml_parser::Span;
use rlsp_yaml_parser::node::Node;
use tower_lsp::lsp_types::Url;

// ---- The differences list -----------------------------------------------------

/// Why the two outputs of an input differ.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Cause {
    /// A deviation that stays; the anchor of its section in
    /// `docs/configuration.md`.
    Deviation(String),
    /// A cause the second formatter plan removes.
    Later(String),
}

/// One line of the differences list.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    /// Prettier does not format the input.
    Rejected,
    /// The outputs differ for these causes; none yet for a difference that
    /// `RLSP_PRETTIER=add` has just listed.
    Differs(Vec<Cause>),
}

type Differences = BTreeMap<String, Entry>;

/// The kinds an entry can take, for the messages that ask for one.
const KINDS: &str = "`rejected`, or causes `deviation:<anchor>` and `later:<cause>`";

fn parse_cause(word: &str) -> Result<Cause, String> {
    match word.split_once(':') {
        Some(("deviation", anchor)) if !anchor.is_empty() => {
            Ok(Cause::Deviation(anchor.to_string()))
        }
        Some(("later", cause)) if !cause.is_empty() => Ok(Cause::Later(cause.to_string())),
        _ => Err(format!("unknown kind `{word}`; the kinds are {KINDS}")),
    }
}

/// Reads the differences list: one input per line, its name and then
/// `rejected` or one or more causes (`deviation:<anchor>`, `later:<cause>`).
/// A name alone is a difference without a cause yet, which the comparison
/// reports.  Lines that start with `#` and empty lines are skipped.
fn parse_differences(text: &str) -> Result<Differences, String> {
    let mut list = Differences::new();
    for (index, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |message: String| format!("differences line {}: {message}", index + 1);
        let mut words = line.split_whitespace();
        let name = words.next().unwrap_or_default().to_string();
        let rest: Vec<&str> = words.collect();
        let entry = match rest.as_slice() {
            ["rejected"] => Entry::Rejected,
            causes => Entry::Differs(
                causes
                    .iter()
                    .map(|word| parse_cause(word))
                    .collect::<Result<_, _>>()
                    .map_err(at)?,
            ),
        };
        if list.insert(name.clone(), entry).is_some() {
            return Err(at(format!("`{name}` is listed twice")));
        }
    }
    Ok(list)
}

fn render_differences(header: &str, list: &Differences) -> String {
    let mut text = header.to_string();
    for (name, entry) in list {
        let causes = match entry {
            Entry::Rejected => "rejected".to_string(),
            Entry::Differs(causes) => causes
                .iter()
                .map(|cause| match cause {
                    Cause::Deviation(anchor) => format!("deviation:{anchor}"),
                    Cause::Later(cause) => format!("later:{cause}"),
                })
                .collect::<Vec<_>>()
                .join(" "),
        };
        text.push_str(name);
        if !causes.is_empty() {
            text.push(' ');
            text.push_str(&causes);
        }
        text.push('\n');
    }
    text
}

// ---- The comparison -----------------------------------------------------------

/// What is committed as Prettier's answer for an input.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Reference {
    Output(String),
    Rejected,
    Missing,
}

/// One comparison input with everything the comparison reads for it.
#[derive(Debug, Clone)]
struct Compared {
    name: String,
    /// What the formatter prints now.
    formatted: String,
    reference: Reference,
    /// The committed formatter output, when there is one.
    committed: Option<String>,
}

fn problem_of(
    case: &Compared,
    entry: Option<&Entry>,
    anchors: &BTreeSet<String>,
) -> Option<String> {
    let name = &case.name;
    let problem = match (&case.reference, entry) {
        (Reference::Missing, _) => "has no committed Prettier output and no rejected record",
        (Reference::Rejected, Some(Entry::Rejected)) => return None,
        (Reference::Rejected, _) => "is not formatted by Prettier and is not listed as rejected",
        (Reference::Output(_), Some(Entry::Rejected)) => {
            "is listed as rejected and has a Prettier output"
        }
        (Reference::Output(expected), None) => {
            if *expected == case.formatted {
                return None;
            }
            "differs from Prettier's output and is not in the differences list"
        }
        (Reference::Output(expected), Some(Entry::Differs(causes))) => {
            if *expected == case.formatted {
                "is in the differences list and no longer differs"
            } else if case.committed.as_ref() != Some(&case.formatted) {
                "is listed, and the formatter's output is not the committed one"
            } else if causes.is_empty() {
                return Some(format!(
                    "{name} has no cause in the differences list; the kinds are {KINDS}"
                ));
            } else {
                let missing = causes.iter().find_map(|cause| match cause {
                    Cause::Deviation(anchor) if !anchors.contains(anchor) => Some(anchor),
                    Cause::Deviation(_) | Cause::Later(_) => None,
                })?;
                return Some(format!(
                    "{name}: docs/configuration.md has no section `#{missing}`"
                ));
            }
        }
    };
    Some(format!("{name} {problem}"))
}

/// Everything that is wrong between the inputs, the committed files and the
/// differences list.  Empty when the comparison passes.
fn problems(cases: &[Compared], list: &Differences, anchors: &BTreeSet<String>) -> Vec<String> {
    let names: BTreeSet<&str> = cases.iter().map(|case| case.name.as_str()).collect();
    let mut found: Vec<String> = cases
        .iter()
        .filter_map(|case| problem_of(case, list.get(&case.name), anchors))
        .collect();
    found.extend(
        list.keys()
            .filter(|name| !names.contains(name.as_str()))
            .map(|name| format!("{name} is in the differences list and is no comparison input")),
    );
    found.extend(
        cases
            .iter()
            .filter(|case| case.committed.is_some())
            .filter(|case| !matches!(list.get(&case.name), Some(Entry::Differs(_))))
            .map(|case| {
                format!(
                    "{} has a committed formatter output and is not listed as differing",
                    case.name
                )
            }),
    );
    found
}

// ---- Reading the inputs and the committed files ---------------------------------

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn prettier_dir() -> PathBuf {
    crate_dir().join("tests/prettier")
}

fn sorted_files(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == extension))
        .collect();
    files.sort();
    files
}

fn stem(path: &Path) -> String {
    path.file_stem().unwrap().to_string_lossy().into_owned()
}

/// A comparison input: its text, and where it comes from, for messages.
struct Input {
    text: String,
    origin: String,
}

/// The comparison inputs, by name: `suite-<file>-<index>` for a case of the
/// yaml-test-suite, `fixture-<file>` for the test document of a formatter
/// fixture.  An input that does not load is none.
fn comparison_inputs() -> BTreeMap<String, Input> {
    let mut inputs = BTreeMap::new();
    for path in sorted_files(&crate_dir().join("../tests/yaml-test-suite/src"), "yaml") {
        for case in suite_cases::load_cases_from_file(&path) {
            let invalid = if case.fail {
                ", invalid by the suite"
            } else {
                ""
            };
            let origin = format!("{}[{}] {}{invalid}", case.file, case.index, case.name);
            let input = Input {
                text: case.yaml,
                origin,
            };
            inputs.insert(format!("suite-{}-{}", stem(&path), case.index), input);
        }
    }
    for path in sorted_files(&crate_dir().join("tests/fixtures/formatter"), "md") {
        let content = std::fs::read_to_string(&path).unwrap();
        let document = fixture_sections::extract_section(
            &content,
            "Test-Document",
            &path.display().to_string(),
        )
        .unwrap();
        let input = Input {
            text: document,
            origin: format!("tests/fixtures/formatter/{}.md", stem(&path)),
        };
        inputs.insert(format!("fixture-{}", stem(&path)), input);
    }
    inputs.retain(|_, input| rlsp_yaml_parser::load(&input.text).is_ok());
    inputs
}

fn read_optional(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn compare(inputs: &BTreeMap<String, Input>) -> Vec<Compared> {
    let dir = prettier_dir();
    inputs
        .iter()
        .map(|(name, input)| {
            let reference = read_optional(&dir.join(format!("expected/{name}.yaml"))).map_or_else(
                || {
                    if dir.join(format!("expected/{name}.rejected")).exists() {
                        Reference::Rejected
                    } else {
                        Reference::Missing
                    }
                },
                Reference::Output,
            );
            Compared {
                name: name.clone(),
                formatted: format_yaml(&input.text, &YamlFormatOptions::default()),
                reference,
                committed: read_optional(&dir.join(format!("actual/{name}.yaml"))),
            }
        })
        .collect()
}

/// The anchors GitHub gives the headings of `docs/configuration.md`.
fn docs_anchors() -> BTreeSet<String> {
    anchors_of(&std::fs::read_to_string(crate_dir().join("docs/configuration.md")).unwrap())
}

/// The anchors of the headings of a Markdown text.  A line inside a fenced
/// code block is no heading.
fn anchors_of(markdown: &str) -> BTreeSet<String> {
    let mut in_fence = false;
    let mut anchors = BTreeSet::new();
    for line in markdown.lines() {
        if line.starts_with("```") {
            in_fence = !in_fence;
        } else if !in_fence && line.starts_with('#') {
            anchors.insert(heading_anchor(line.trim_start_matches('#')));
        }
    }
    anchors
}

fn heading_anchor(heading: &str) -> String {
    heading
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

// ---- Maintenance modes -----------------------------------------------------------

/// The comment lines the differences list starts with.
fn list_header(text: &str) -> String {
    let mut header = String::new();
    for line in text
        .lines()
        .take_while(|line| line.starts_with('#') || line.is_empty())
    {
        header.push_str(line);
        header.push('\n');
    }
    header
}

/// Brings the differences list and `actual/` in line with what the formatter
/// prints: drops entries whose outputs agree and rewrites the committed
/// formatter output of the others.  With `add`, lists each new difference
/// without a cause and each input Prettier does not format as `rejected`.
fn update(cases: &[Compared], list: &mut Differences, add: bool) {
    update_in(&prettier_dir().join("actual"), cases, list, add);
}

/// `update` with the committed formatter outputs in `actual`.
fn update_in(actual: &Path, cases: &[Compared], list: &mut Differences, add: bool) {
    std::fs::create_dir_all(actual).unwrap();
    for path in sorted_files(actual, "yaml") {
        std::fs::remove_file(path).unwrap();
    }
    for case in cases {
        match &case.reference {
            Reference::Output(expected) if *expected == case.formatted => {
                list.remove(&case.name);
            }
            Reference::Output(_) => {
                if add {
                    list.entry(case.name.clone())
                        .or_insert_with(|| Entry::Differs(Vec::new()));
                }
                if matches!(list.get(&case.name), Some(Entry::Differs(_))) {
                    std::fs::write(actual.join(format!("{}.yaml", case.name)), &case.formatted)
                        .unwrap();
                }
            }
            Reference::Rejected if add => {
                list.insert(case.name.clone(), Entry::Rejected);
            }
            Reference::Rejected | Reference::Missing => {}
        }
    }
}

// ---- Tests ------------------------------------------------------------------------

#[test]
fn formatter_output_follows_prettier() {
    let inputs = comparison_inputs();
    let mode = std::env::var("RLSP_PRETTIER").unwrap_or_default();
    if let Some(dir) = mode.strip_prefix("inputs=") {
        // `regenerate.sh` reads the comparison inputs from here.
        for (name, input) in &inputs {
            std::fs::write(Path::new(dir).join(format!("{name}.yaml")), &input.text).unwrap();
        }
        return;
    }
    let list_path = prettier_dir().join("differences");
    let list_text = std::fs::read_to_string(&list_path).unwrap();
    let mut list = parse_differences(&list_text).unwrap_or_else(|e| panic!("{e}"));
    let mut cases = compare(&inputs);
    if mode == "update" || mode == "add" {
        update(&cases, &mut list, mode == "add");
        std::fs::write(
            &list_path,
            render_differences(&list_header(&list_text), &list),
        )
        .unwrap();
        cases = compare(&inputs);
    }
    let found: Vec<String> = problems(&cases, &list, &docs_anchors())
        .into_iter()
        .map(|problem| {
            let name = problem.split([' ', ':']).next().unwrap_or_default();
            let origin = inputs.get(name).map_or("", |input| input.origin.as_str());
            format!("{problem} ({origin})")
        })
        .collect();
    assert!(
        found.is_empty(),
        "{} problems; see the head of tests/formatter_prettier.rs:\n{}",
        found.len(),
        found.join("\n")
    );
}

// ---- No space at the end of a line ----------------------------------------------

/// The spans of the scalars in `node`, in `spans`.
fn collect_scalar_spans(node: &Node<Span>, spans: &mut Vec<Span>) {
    match node {
        Node::Scalar { loc, .. } => spans.push(*loc),
        Node::Mapping { entries, .. } => {
            for (key, value) in entries {
                collect_scalar_spans(key, spans);
                collect_scalar_spans(value, spans);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                collect_scalar_spans(item, spans);
            }
        }
        Node::Alias { .. } => {}
    }
}

/// The lines of `text` that end in a space or tab outside a scalar, each with
/// its number.  Where the scalars are comes from the spans of `text` as loaded:
/// a space at the end of a line of a block scalar or of a quoted scalar is part
/// of the value.
fn lines_ending_in_a_blank(text: &str) -> Vec<String> {
    let mut scalars = Vec::new();
    for document in rlsp_yaml_parser::load(text).unwrap() {
        collect_scalar_spans(&document.root, &mut scalars);
    }
    let mut found = Vec::new();
    let mut start = 0;
    for (number, line) in text.split('\n').enumerate() {
        let end = start + line.len();
        if line.ends_with([' ', '\t']) {
            let last = u32::try_from(end - 1).unwrap();
            if !scalars
                .iter()
                .any(|span| span.start <= last && last < span.end)
            {
                found.push(format!("line {}: {line:?}", number + 1));
            }
        }
        start = end + 1;
    }
    found
}

/// `text` formatted the way the server formats an open document: from the load
/// its document store makes, without a load in the formatter. A text that does
/// not load gets no edit, so it stays as it is.
fn format_from_the_stored_load(text: &str, options: &YamlFormatOptions) -> String {
    let uri = Url::parse("file:///test/stored.yaml").unwrap();
    let stored = DocumentStore::new().open(uri, text.to_string(), options.max_nesting_depth);
    stored.loaded_documents().map_or_else(
        || text.to_string(),
        |documents| format_loaded(text, documents.to_vec(), options),
    )
}

/// The server formats an open document from the load its store holds. For
/// every comparison input that gives the text `format_yaml` gives.
#[test]
fn formatting_from_the_stored_load_gives_what_format_yaml_gives() {
    let options = YamlFormatOptions::default();
    let differing: Vec<String> = comparison_inputs()
        .into_iter()
        .filter(|(_, input)| {
            format_from_the_stored_load(&input.text, &options) != format_yaml(&input.text, &options)
        })
        .map(|(name, _)| name)
        .collect();

    assert!(differing.is_empty(), "{differing:?}");
}

#[test]
fn no_line_of_formatter_output_ends_in_a_blank_outside_a_scalar() {
    let problems: Vec<String> = comparison_inputs()
        .iter()
        .flat_map(|(name, input)| {
            [80, 20].into_iter().flat_map(move |print_width| {
                let options = YamlFormatOptions {
                    print_width,
                    ..YamlFormatOptions::default()
                };
                let output = format_yaml(&input.text, &options);
                lines_ending_in_a_blank(&output)
                    .into_iter()
                    .map(move |line| format!("{name} at width {print_width}, {line}"))
            })
        })
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_blank_at_the_end_of_a_line_counts_only_outside_a_scalar() {
    assert_eq!(
        lines_ending_in_a_blank("a: \nb: |\n  t  \nc: \"x \n  y\"\n"),
        ["line 1: \"a: \""]
    );
}

fn case(formatted: &str, reference: Reference, committed: Option<&str>) -> Vec<Compared> {
    vec![Compared {
        name: "in".to_string(),
        formatted: formatted.to_string(),
        reference,
        committed: committed.map(str::to_string),
    }]
}

fn output(text: &str) -> Reference {
    Reference::Output(text.to_string())
}

fn listed(causes: &str) -> Differences {
    parse_differences(&format!("in {causes}\n")).unwrap()
}

fn anchors(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_string()).collect()
}

#[test]
fn an_input_that_agrees_and_is_not_listed_passes() {
    let cases = case("a: 1\n", output("a: 1\n"), None);
    assert!(problems(&cases, &Differences::new(), &anchors(&[])).is_empty());
}

#[test]
fn a_listed_input_with_its_committed_output_passes() {
    let cases = case("a:  1\n", output("a: 1\n"), Some("a:  1\n"));
    let list = listed("deviation:spaces later:comments");
    assert!(problems(&cases, &list, &anchors(&["spaces"])).is_empty());
}

#[test]
fn a_rejected_input_listed_as_rejected_passes() {
    let cases = case("a: 1\n", Reference::Rejected, None);
    assert!(problems(&cases, &listed("rejected"), &anchors(&[])).is_empty());
}

#[test]
fn a_difference_that_is_not_listed_fails() {
    let cases = case("a:  1\n", output("a: 1\n"), None);
    let found = problems(&cases, &Differences::new(), &anchors(&[]));
    assert_eq!(
        found,
        ["in differs from Prettier's output and is not in the differences list"]
    );
}

#[test]
fn a_listed_input_that_no_longer_differs_fails() {
    let cases = case("a: 1\n", output("a: 1\n"), Some("a: 1\n"));
    let found = problems(&cases, &listed("later:x"), &anchors(&[]));
    assert_eq!(
        found,
        ["in is in the differences list and no longer differs"]
    );
}

#[test]
fn a_listed_input_whose_formatter_output_changed_fails() {
    let cases = case("a:   1\n", output("a: 1\n"), Some("a:  1\n"));
    let found = problems(&cases, &listed("later:x"), &anchors(&[]));
    assert_eq!(
        found,
        ["in is listed, and the formatter's output is not the committed one"]
    );
}

#[test]
fn a_listed_input_without_committed_formatter_output_fails() {
    let cases = case("a:  1\n", output("a: 1\n"), None);
    assert_eq!(problems(&cases, &listed("later:x"), &anchors(&[])).len(), 1);
}

#[test]
fn a_deviation_without_its_docs_section_fails() {
    let cases = case("a:  1\n", output("a: 1\n"), Some("a:  1\n"));
    let found = problems(&cases, &listed("deviation:spaces"), &anchors(&["other"]));
    assert_eq!(
        found,
        ["in: docs/configuration.md has no section `#spaces`"]
    );
}

#[test]
fn an_input_without_prettier_output_or_rejected_record_fails() {
    let cases = case("a: 1\n", Reference::Missing, None);
    let found = problems(&cases, &Differences::new(), &anchors(&[]));
    assert_eq!(
        found,
        ["in has no committed Prettier output and no rejected record"]
    );
}

#[test]
fn a_rejected_input_that_is_not_listed_as_rejected_fails() {
    let cases = case("a: 1\n", Reference::Rejected, None);
    assert_eq!(
        problems(&cases, &Differences::new(), &anchors(&[])).len(),
        1
    );
    assert_eq!(problems(&cases, &listed("later:x"), &anchors(&[])).len(), 1);
}

#[test]
fn a_rejected_entry_for_an_input_prettier_formats_fails() {
    let cases = case("a: 1\n", output("a: 1\n"), None);
    assert_eq!(
        problems(&cases, &listed("rejected"), &anchors(&[])).len(),
        1
    );
}

#[test]
fn an_entry_for_no_comparison_input_fails() {
    let list = parse_differences("gone later:x\n").unwrap();
    let found = problems(&[], &list, &anchors(&[]));
    assert_eq!(
        found,
        ["gone is in the differences list and is no comparison input"]
    );
}

#[test]
fn a_cause_of_an_unknown_kind_does_not_parse() {
    for line in [
        "in todo\n",
        "in deviation\n",
        "in later:\n",
        "in open\n",
        "in later:x rejected\n",
    ] {
        assert!(parse_differences(line).is_err(), "{line:?} parsed");
    }
    assert!(parse_differences("in later:x\nin later:x\n").is_err());
}

#[test]
fn the_list_renders_as_it_parses() {
    let text = "# head\n\na deviation:x later:y\nb rejected\nc\n";
    let list = parse_differences(text).unwrap();
    assert_eq!(render_differences(&list_header(text), &list), text);
}

#[test]
fn a_listed_difference_without_a_cause_fails_and_names_the_kinds() {
    let cases = case("a:  1\n", output("a: 1\n"), Some("a:  1\n"));
    let found = problems(&cases, &parse_differences("in\n").unwrap(), &anchors(&[]));
    assert_eq!(
        found,
        [
            "in has no cause in the differences list; the kinds are `rejected`, or causes `deviation:<anchor>` and `later:<cause>`"
        ]
    );
}

#[test]
fn an_unknown_kind_names_the_kinds() {
    let error = parse_differences("in open\n").unwrap_err();
    assert!(
        error.ends_with("unknown kind `open`; the kinds are `rejected`, or causes `deviation:<anchor>` and `later:<cause>`"),
        "{error}"
    );
}

#[test]
fn add_lists_a_new_difference_without_a_cause() {
    let dir = std::env::temp_dir().join(format!("rlsp-prettier-add-{}", std::process::id()));
    let cases = case("a:  1\n", output("a: 1\n"), None);
    let mut list = Differences::new();
    update_in(&dir, &cases, &mut list, true);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(list.get("in"), Some(&Entry::Differs(Vec::new())));
    assert_eq!(render_differences("", &list), "in\n");
}

#[test]
fn a_committed_formatter_output_of_an_unlisted_input_fails() {
    let cases = case("a: 1\n", output("a: 1\n"), Some("a: 1\n"));
    let found = problems(&cases, &Differences::new(), &anchors(&[]));
    assert_eq!(
        found,
        ["in has a committed formatter output and is not listed as differing"]
    );
}

/// The comment after the first key of the root mapping of `yaml`, and the
/// comments above the first item of its value, a sequence.
fn comments_of_the_first_entry(yaml: &str) -> (Option<String>, Vec<String>) {
    let documents = rlsp_yaml_parser::load(yaml).unwrap();
    let Some(Node::Mapping { entries, .. }) = documents.first().map(|document| &document.root)
    else {
        panic!("{yaml:?} is no mapping");
    };
    let Some((key, Node::Sequence { items, .. })) = entries.first() else {
        panic!("{yaml:?}: the first value is no sequence");
    };
    let Some(first_item) = items.first() else {
        panic!("{yaml:?}: the sequence is empty");
    };
    (
        key.trailing_comment().map(str::to_string),
        first_item.leading_comments().to_vec(),
    )
}

// Docs section "Comment after the opening bracket of a value" (`suite-6HB6-0`):
// in Prettier's output the comment belongs to the key, in the input and in the
// formatter's output to the first item.
#[test]
fn prettier_moves_a_comment_after_an_opening_bracket_to_the_key() {
    let input = "k: [ # c\n  a]\n";
    let first_item = (None, vec!["# c".to_string()]);
    assert_eq!(comments_of_the_first_entry(input), first_item);
    assert_eq!(
        comments_of_the_first_entry("k: # c\n  [a]\n"),
        (Some("# c".to_string()), Vec::new())
    );
    let formatted = format_yaml(input, &YamlFormatOptions::default());
    assert_eq!(comments_of_the_first_entry(&formatted), first_item);
}

// Docs section "Comment after properties above a block sequence"
// (`suite-XW4D-0`): in Prettier's output the comment belongs to the key, in
// the input and in the formatter's output to the first item.
#[test]
fn prettier_moves_a_comment_after_properties_above_a_block_sequence_to_the_key() {
    let input = "e:\n  &node # c\n  - x: y\n";
    let first_item = (None, vec!["# c".to_string()]);
    assert_eq!(comments_of_the_first_entry(input), first_item);
    assert_eq!(
        comments_of_the_first_entry("e: &node # c\n  - x: y\n"),
        (Some("# c".to_string()), Vec::new())
    );
    let formatted = format_yaml(input, &YamlFormatOptions::default());
    assert_eq!(comments_of_the_first_entry(&formatted), first_item);
}

#[test]
fn a_comment_in_a_fenced_block_is_no_heading() {
    let markdown = "```yaml\n# z\n```\n## Real\n";
    assert_eq!(anchors_of(markdown), anchors(&["real"]));
}

#[test]
fn a_heading_gives_the_anchor_github_gives_it() {
    assert_eq!(heading_anchor(" `formatPrintWidth`"), "formatprintwidth");
    assert_eq!(
        heading_anchor(" Interop with external formatters"),
        "interop-with-external-formatters"
    );
    assert_eq!(
        heading_anchor(" .editorconfig support"),
        "editorconfig-support"
    );
}
