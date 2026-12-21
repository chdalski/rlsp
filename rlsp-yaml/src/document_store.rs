// SPDX-License-Identifier: MIT

use std::collections::HashMap;
use std::sync::Arc;

use rlsp_yaml_parser::Span;
use rlsp_yaml_parser::node::Document;
use tower_lsp::lsp_types::{Diagnostic, Url};

use crate::parser::{ParseResult, ReadAs};

/// The text of an open document together with its load.
///
/// The load is the documents and the diagnostics the loader gave for exactly
/// that text, and how the loader read it: its nesting limit and the YAML
/// version of the file.
///
/// A value is built only by loading a text, and nothing changes it afterwards,
/// so its text, its documents, its diagnostics and the way it was read always
/// belong together.
pub struct StoredDocument {
    text: String,
    load: ParseResult,
    read_as: ReadAs,
}

impl StoredDocument {
    /// Load `text` as the settings say (`settings`) and keep both.  A
    /// `$yamlVersion` modeline in `text` goes before the settings' version, so
    /// the version is settled here, for each text, and nowhere else.
    fn load(text: String, settings: ReadAs) -> Self {
        let read_as = settings.for_file(&text);
        let load = read_as.parse(&text);
        Self {
            text,
            load,
            read_as,
        }
    }

    /// The text that was loaded.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The documents of the load; empty when the text did not load, and when
    /// it holds no document.
    #[must_use]
    pub fn documents(&self) -> &[Document<Span>] {
        &self.load.documents
    }

    /// The documents of the load when the text loaded, `None` when it did
    /// not. A text that loaded can hold no document: `Some` of an empty slice.
    /// For the formatter, which formats such a text and must leave a text that
    /// did not load alone.
    #[must_use]
    pub fn loaded_documents(&self) -> Option<&[Document<Span>]> {
        self.load.loaded.then_some(self.load.documents.as_slice())
    }

    /// How the text was loaded: the nesting limit, and the YAML version of
    /// the file (its modeline, else the setting at the time of the load).
    /// Whoever loads a text made from this one — the formatter its output, a
    /// code action its edit — loads it so, so that both loads agree on what
    /// loads and on what each scalar is.
    #[must_use]
    pub const fn read_as(&self) -> ReadAs {
        self.read_as
    }

    /// The diagnostics the loader gave for the text.
    #[must_use]
    pub fn load_diagnostics(&self) -> &[Diagnostic] {
        &self.load.diagnostics
    }
}

/// In-memory store for open YAML documents and their loads.
///
/// The store holds no nesting limit and no YAML version of its own: every call
/// that loads takes what the settings say at that time ([`ReadAs`]), so the
/// caller decides when a stored load is out of date, and each stored value
/// keeps how it was loaded. A call that loads returns the value it stored, so that its
/// caller validates exactly what the store holds. Nothing else loads the text
/// of an open document.
#[derive(Default)]
pub struct DocumentStore {
    documents: HashMap<Url, Arc<StoredDocument>>,
}

impl DocumentStore {
    /// Create a new empty document store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Open a document, loading it as the settings say (`read_as`), and
    /// return what was stored.
    pub fn open(&mut self, uri: Url, text: String, read_as: ReadAs) -> Arc<StoredDocument> {
        let stored = Arc::new(StoredDocument::load(text, read_as));
        self.documents.insert(uri, Arc::clone(&stored));
        stored
    }

    /// Replace an open document's text, loading it as the settings say
    /// (`read_as`), and return what was stored; `None`, and nothing stored,
    /// for a document that is not open.
    pub fn change(
        &mut self,
        uri: &Url,
        text: String,
        read_as: ReadAs,
    ) -> Option<Arc<StoredDocument>> {
        let slot = self.documents.get_mut(uri)?;
        *slot = Arc::new(StoredDocument::load(text, read_as));
        Some(Arc::clone(slot))
    }

    /// Load the stored text of every open document again as the settings say
    /// (`read_as`), leaving the texts as they are, and return each document's
    /// URI and what was stored for it.  Each text keeps its own modeline: a
    /// file that names its YAML version is not moved to the settings' one.
    ///
    /// For a change of the nesting limit or of the YAML version: one call
    /// under one lock, so a text the client changed in the meantime is never
    /// replaced by an older one.
    pub fn reparse_all(&mut self, read_as: ReadAs) -> Vec<(Url, Arc<StoredDocument>)> {
        self.documents
            .iter_mut()
            .map(|(uri, slot)| {
                *slot = Arc::new(StoredDocument::load(slot.text.clone(), read_as));
                (uri.clone(), Arc::clone(slot))
            })
            .collect()
    }

    /// Remove a document from the store when it is closed.
    pub fn close(&mut self, uri: &Url) {
        self.documents.remove(uri);
    }

    /// Return the raw text of an open document.
    #[must_use]
    pub fn get(&self, uri: &Url) -> Option<&str> {
        self.documents.get(uri).map(|doc| doc.text.as_str())
    }

    /// What the store holds for an open document: its text and its load, as
    /// one value that a reader shares with the store.
    #[must_use]
    pub fn stored(&self, uri: &Url) -> Option<Arc<StoredDocument>> {
        self.documents.get(uri).map(Arc::clone)
    }

    /// Return every open document's URI and what the store holds for it.
    #[must_use]
    pub fn all_documents(&self) -> Vec<(Url, Arc<StoredDocument>)> {
        self.documents
            .iter()
            .map(|(uri, doc)| (uri.clone(), Arc::clone(doc)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use rlsp_yaml_parser::node::Node;
    use rlsp_yaml_parser::{DEFAULT_MAX_NESTING_DEPTH, Schema};
    use rstest::rstest;

    use super::*;
    use crate::server::YamlVersion;

    /// The limit of every test that is not about the limit.
    const LIMIT: usize = DEFAULT_MAX_NESTING_DEPTH;

    /// Three nested block mappings: loads with a limit of 3, not with 2.
    const THREE_LEVELS: &str = "a:\n  b:\n    c: 1\n";

    fn test_uri(name: &str) -> Url {
        Url::parse(&format!("file:///test/{name}")).expect("valid test URI")
    }

    /// What the store holds for `uri`, as a reader gets it.
    fn held(store: &DocumentStore, uri: &Url) -> Arc<StoredDocument> {
        store.stored(uri).expect("the store holds the document")
    }

    /// Whether the text the store holds for `uri` loaded to a document.
    fn has_documents(store: &DocumentStore, uri: &Url) -> bool {
        !held(store, uri).documents().is_empty()
    }

    #[test]
    fn should_store_document_on_open() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(
            uri.clone(),
            "key: value".to_string(),
            ReadAs::at_limit(LIMIT),
        );

        assert_eq!(store.get(&uri), Some("key: value"));
    }

    #[test]
    fn should_return_none_for_unknown_uri() {
        let store = DocumentStore::new();
        let uri = test_uri("unknown.yaml");

        assert_eq!(store.get(&uri), None);
    }

    #[test]
    fn should_update_document_on_change() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(uri.clone(), "old text".to_string(), ReadAs::at_limit(LIMIT));
        store.change(&uri, "new text".to_string(), ReadAs::at_limit(LIMIT));

        assert_eq!(store.get(&uri), Some("new text"));
    }

    #[test]
    fn should_remove_document_on_close() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(uri.clone(), "content".to_string(), ReadAs::at_limit(LIMIT));
        store.close(&uri);

        assert_eq!(store.get(&uri), None);
    }

    #[test]
    fn should_handle_multiple_documents() {
        let mut store = DocumentStore::new();
        let uri_a = test_uri("a.yaml");
        let uri_b = test_uri("b.yaml");

        store.open(uri_a.clone(), "alpha".to_string(), ReadAs::at_limit(LIMIT));
        store.open(uri_b.clone(), "beta".to_string(), ReadAs::at_limit(LIMIT));

        assert_eq!(store.get(&uri_a), Some("alpha"));
        assert_eq!(store.get(&uri_b), Some("beta"));
    }

    #[test]
    fn should_close_only_specified_document() {
        let mut store = DocumentStore::new();
        let uri_a = test_uri("a.yaml");
        let uri_b = test_uri("b.yaml");

        store.open(uri_a.clone(), "alpha".to_string(), ReadAs::at_limit(LIMIT));
        store.open(uri_b.clone(), "beta".to_string(), ReadAs::at_limit(LIMIT));
        store.close(&uri_a);

        assert_eq!(store.get(&uri_a), None);
        assert_eq!(store.get(&uri_b), Some("beta"));
    }

    #[test]
    fn should_overwrite_document_if_opened_again() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(uri.clone(), "first".to_string(), ReadAs::at_limit(LIMIT));
        store.close(&uri);
        store.open(uri.clone(), "second".to_string(), ReadAs::at_limit(LIMIT));

        assert_eq!(store.get(&uri), Some("second"));
    }

    #[test]
    fn should_handle_empty_document_text() {
        let mut store = DocumentStore::new();
        let uri = test_uri("empty.yaml");

        store.open(uri.clone(), String::new(), ReadAs::at_limit(LIMIT));

        assert_eq!(store.get(&uri), Some(""));
    }

    #[test]
    fn should_not_panic_on_change_for_unknown_document() {
        let mut store = DocumentStore::new();
        let uri = test_uri("unknown.yaml");

        store.change(&uri, "new text".to_string(), ReadAs::at_limit(LIMIT));

        assert_eq!(store.get(&uri), None);
    }

    #[test]
    fn should_not_panic_on_close_for_unknown_document() {
        let mut store = DocumentStore::new();
        let uri = test_uri("unknown.yaml");

        store.close(&uri);

        assert_eq!(store.get(&uri), None);
    }

    #[test]
    fn should_overwrite_when_opening_already_open_document() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(uri.clone(), "first".to_string(), ReadAs::at_limit(LIMIT));
        store.open(uri.clone(), "second".to_string(), ReadAs::at_limit(LIMIT));

        assert_eq!(store.get(&uri), Some("second"));
    }

    #[test]
    fn should_store_parsed_documents_alongside_text() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(
            uri.clone(),
            "key: value\n".to_string(),
            ReadAs::at_limit(LIMIT),
        );

        assert_eq!(store.get(&uri), Some("key: value\n"));
        assert_eq!(held(&store, &uri).documents().len(), 1);
    }

    #[test]
    fn should_hold_nothing_for_an_unknown_document() {
        let store = DocumentStore::new();
        let uri = test_uri("unknown.yaml");

        assert!(store.stored(&uri).is_none());
    }

    #[test]
    fn should_update_parsed_documents_on_change() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(
            uri.clone(),
            "key: old\n".to_string(),
            ReadAs::at_limit(LIMIT),
        );
        store.change(&uri, "key: new\n".to_string(), ReadAs::at_limit(LIMIT));

        let stored = held(&store, &uri);
        let docs = stored.documents();
        assert_eq!(docs.len(), 1);
        // Verify the root mapping contains the updated value.
        match &docs[0].root {
            Node::Mapping { entries, .. } => {
                let (_, val) = &entries[0];
                match val {
                    Node::Scalar { value, .. } => assert_eq!(value, "new"),
                    Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                        panic!("expected Scalar value")
                    }
                }
            }
            Node::Scalar { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                panic!("expected Mapping root")
            }
        }
    }

    #[test]
    fn should_clear_ast_on_close() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(
            uri.clone(),
            "key: value\n".to_string(),
            ReadAs::at_limit(LIMIT),
        );
        store.close(&uri);

        assert!(store.stored(&uri).is_none());
    }

    #[test]
    fn all_documents_returns_all_open_documents() {
        let mut store = DocumentStore::new();
        let uri_a = test_uri("a.yaml");
        let uri_b = test_uri("b.yaml");

        store.open(uri_a, "alpha".to_string(), ReadAs::at_limit(LIMIT));
        store.open(uri_b, "beta".to_string(), ReadAs::at_limit(LIMIT));

        let mut docs = store.all_documents();
        docs.sort_by(|a, b| a.0.cmp(&b.0));

        assert_eq!(docs.len(), 2);
        let texts: Vec<&str> = docs.iter().map(|(_, stored)| stored.text()).collect();
        assert!(texts.contains(&"alpha"));
        assert!(texts.contains(&"beta"));
    }

    #[test]
    fn all_documents_returns_empty_when_store_is_empty() {
        let store = DocumentStore::new();
        assert!(store.all_documents().is_empty());
    }

    #[test]
    fn should_store_no_ast_when_parsing_fails() {
        let mut store = DocumentStore::new();
        let uri = test_uri("bad.yaml");

        store.open(
            uri.clone(),
            "key: [bad".to_string(),
            ReadAs::at_limit(LIMIT),
        );

        assert_eq!(store.get(&uri), Some("key: [bad"));
        assert!(!has_documents(&store, &uri));
    }

    #[test]
    fn should_store_multi_document_yaml() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(
            uri.clone(),
            "a: 1\n---\nb: 2\n".to_string(),
            ReadAs::at_limit(LIMIT),
        );

        let stored = held(&store, &uri);
        let docs = stored.documents();
        assert_eq!(docs.len(), 2);
    }

    #[test]
    fn should_update_document_span_root_on_change() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(uri.clone(), "hello\n".to_string(), ReadAs::at_limit(LIMIT));
        store.change(&uri, "world\n".to_string(), ReadAs::at_limit(LIMIT));

        let stored = held(&store, &uri);
        let docs = stored.documents();
        match &docs[0].root {
            Node::Scalar { value, .. } => assert_eq!(value, "world"),
            Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                panic!("expected Scalar")
            }
        }
    }

    #[rstest]
    #[case::fits_the_limit(3, true)]
    #[case::over_the_limit(2, false)]
    fn open_stores_the_ast_only_when_the_document_fits_the_limit(
        #[case] limit: usize,
        #[case] has_ast: bool,
    ) {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        store.open(
            uri.clone(),
            THREE_LEVELS.to_string(),
            ReadAs::at_limit(limit),
        );

        assert_eq!(has_documents(&store, &uri), has_ast);
        assert_eq!(store.get(&uri), Some(THREE_LEVELS));
    }

    #[rstest]
    #[case::lowered_below_the_depth(3, 2, false)]
    #[case::raised_to_the_depth(2, 3, true)]
    fn change_reparses_with_the_given_limit(
        #[case] open_limit: usize,
        #[case] change_limit: usize,
        #[case] has_ast: bool,
    ) {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");
        store.open(
            uri.clone(),
            THREE_LEVELS.to_string(),
            ReadAs::at_limit(open_limit),
        );

        store.change(
            &uri,
            THREE_LEVELS.to_string(),
            ReadAs::at_limit(change_limit),
        );

        assert_eq!(has_documents(&store, &uri), has_ast);
        assert_eq!(store.get(&uri), Some(THREE_LEVELS));
    }

    #[rstest]
    #[case::raised_to_the_depth(2, 3, true)]
    #[case::lowered_below_the_depth(3, 2, false)]
    fn reparse_all_loads_every_stored_text_with_the_given_limit(
        #[case] open_limit: usize,
        #[case] reparse_limit: usize,
        #[case] has_ast: bool,
    ) {
        let mut store = DocumentStore::new();
        let uri_a = test_uri("a.yaml");
        let uri_b = test_uri("b.yaml");
        store.open(
            uri_a.clone(),
            THREE_LEVELS.to_string(),
            ReadAs::at_limit(open_limit),
        );
        store.open(
            uri_b.clone(),
            THREE_LEVELS.to_string(),
            ReadAs::at_limit(open_limit),
        );

        let mut returned: Vec<(Url, String)> = store
            .reparse_all(ReadAs::at_limit(reparse_limit))
            .into_iter()
            .map(|(uri, stored)| (uri, stored.text().to_string()))
            .collect();

        returned.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            returned,
            vec![
                (uri_a.clone(), THREE_LEVELS.to_string()),
                (uri_b.clone(), THREE_LEVELS.to_string())
            ]
        );
        assert_eq!(has_documents(&store, &uri_a), has_ast);
        assert_eq!(has_documents(&store, &uri_b), has_ast);
        assert_eq!(store.get(&uri_a), Some(THREE_LEVELS));
        assert_eq!(store.get(&uri_b), Some(THREE_LEVELS));
    }

    #[test]
    fn open_returns_the_value_the_store_holds() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        let returned = store.open(
            uri.clone(),
            "key: value\n".to_string(),
            ReadAs::at_limit(LIMIT),
        );

        assert!(Arc::ptr_eq(&returned, &held(&store, &uri)));
    }

    #[test]
    fn change_returns_the_value_the_store_holds() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");
        store.open(uri.clone(), "old: 1\n".to_string(), ReadAs::at_limit(LIMIT));

        let returned = store
            .change(&uri, "new: 2\n".to_string(), ReadAs::at_limit(LIMIT))
            .expect("the document is open");

        assert!(Arc::ptr_eq(&returned, &held(&store, &uri)));
        assert_eq!(returned.text(), "new: 2\n");
    }

    #[test]
    fn change_of_a_document_that_is_not_open_returns_none_and_stores_nothing() {
        let mut store = DocumentStore::new();
        let uri = test_uri("unknown.yaml");

        let returned = store.change(&uri, "key: value\n".to_string(), ReadAs::at_limit(LIMIT));

        assert!(returned.is_none());
        assert!(store.all_documents().is_empty());
    }

    #[test]
    fn reparse_all_returns_the_values_the_store_holds() {
        let mut store = DocumentStore::new();
        let uri_a = test_uri("a.yaml");
        let uri_b = test_uri("b.yaml");
        store.open(uri_a, THREE_LEVELS.to_string(), ReadAs::at_limit(2));
        store.open(uri_b, THREE_LEVELS.to_string(), ReadAs::at_limit(2));

        let returned = store.reparse_all(ReadAs::at_limit(3));

        assert_eq!(returned.len(), 2);
        for (uri, stored) in returned {
            assert!(Arc::ptr_eq(&stored, &held(&store, &uri)), "{uri}");
        }
    }

    #[test]
    fn a_stored_text_that_does_not_load_keeps_its_text_and_its_load_diagnostic() {
        let mut store = DocumentStore::new();
        let uri = test_uri("broken.yaml");

        let stored = store.open(uri, "key: [bad".to_string(), ReadAs::at_limit(LIMIT));

        assert_eq!(stored.text(), "key: [bad");
        assert!(stored.documents().is_empty());
        let codes: Vec<_> = stored
            .load_diagnostics()
            .iter()
            .map(|diagnostic| diagnostic.code.clone())
            .collect();
        assert_eq!(
            codes,
            [Some(tower_lsp::lsp_types::NumberOrString::String(
                "yamlSyntax".to_string()
            ))]
        );
    }

    #[test]
    fn a_stored_text_that_loads_has_its_documents_and_no_load_diagnostic() {
        let mut store = DocumentStore::new();
        let uri = test_uri("fine.yaml");

        let stored = store.open(uri, "key: value\n".to_string(), ReadAs::at_limit(LIMIT));

        assert_eq!(stored.documents().len(), 1);
        assert!(stored.load_diagnostics().is_empty());
    }

    #[rstest]
    #[case::comments_only("  # c\n")]
    #[case::blank_lines_only("\n\n")]
    #[case::document_end_marker_only("...\n")]
    #[case::empty("")]
    fn a_text_without_a_document_counts_as_loaded(#[case] text: &str) {
        let mut store = DocumentStore::new();

        let stored = store.open(
            test_uri("doc.yaml"),
            text.to_string(),
            ReadAs::at_limit(LIMIT),
        );

        assert!(stored.loaded_documents().is_some_and(<[_]>::is_empty));
        assert!(stored.documents().is_empty());
    }

    #[rstest]
    #[case::syntax_error("key: [bad", LIMIT)]
    #[case::nested_deeper_than_the_limit("# c\na:\n  b:\n    c: 1\n", 2)]
    fn a_text_the_loader_refuses_does_not_count_as_loaded(
        #[case] text: &str,
        #[case] limit: usize,
    ) {
        let mut store = DocumentStore::new();

        let stored = store.open(
            test_uri("doc.yaml"),
            text.to_string(),
            ReadAs::at_limit(limit),
        );

        assert!(stored.loaded_documents().is_none());
        assert!(stored.documents().is_empty());
    }

    #[test]
    fn a_text_that_loads_gives_its_documents_as_loaded() {
        let mut store = DocumentStore::new();

        let stored = store.open(
            test_uri("doc.yaml"),
            "a: 1\n---\nb: 2\n".to_string(),
            ReadAs::at_limit(LIMIT),
        );

        assert_eq!(stored.loaded_documents().map(<[_]>::len), Some(2));
    }

    #[test]
    fn each_stored_value_keeps_the_limit_it_was_loaded_with() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");

        let opened = store.open(uri.clone(), THREE_LEVELS.to_string(), ReadAs::at_limit(5));
        let changed = store
            .change(&uri, THREE_LEVELS.to_string(), ReadAs::at_limit(4))
            .expect("the document is open");
        let reloaded = store.reparse_all(ReadAs::at_limit(2));

        assert_eq!(opened.read_as().max_nesting_depth, 5);
        assert_eq!(changed.read_as().max_nesting_depth, 4);
        let limits: Vec<usize> = reloaded
            .iter()
            .map(|(_, stored)| stored.read_as().max_nesting_depth)
            .collect();
        assert_eq!(limits, [2]);
        assert_eq!(held(&store, &uri).read_as().max_nesting_depth, 2);
    }

    #[test]
    fn reparse_all_returns_nothing_for_an_empty_store() {
        let mut store = DocumentStore::new();

        assert!(store.reparse_all(ReadAs::at_limit(LIMIT)).is_empty());
    }

    // ---- the YAML version of a load ----

    const MODELINE_1_1: &str = "# yaml-language-server: $yamlVersion=1.1\n";
    const MODELINE_1_2: &str = "# yaml-language-server: $yamlVersion=1.2\n";

    fn file_of(yaml_version: YamlVersion) -> ReadAs {
        ReadAs {
            max_nesting_depth: LIMIT,
            yaml_version,
        }
    }

    /// The schema each document of `stored` was read with.
    fn schemas(stored: &StoredDocument) -> Vec<Schema> {
        stored.documents().iter().map(|doc| doc.schema).collect()
    }

    #[rstest]
    #[case::setting_1_2("a: yes\n".to_string(), YamlVersion::V1_2, Schema::Core)]
    #[case::setting_1_1("a: yes\n".to_string(), YamlVersion::V1_1, Schema::Yaml11)]
    #[case::modeline_before_setting_1_2(format!("{MODELINE_1_1}a: yes\n"), YamlVersion::V1_2, Schema::Yaml11)]
    #[case::modeline_before_setting_1_1(format!("{MODELINE_1_2}a: yes\n"), YamlVersion::V1_1, Schema::Core)]
    #[case::directive_before_setting("%YAML 1.2\n---\na: yes\n".to_string(), YamlVersion::V1_1, Schema::Core)]
    #[case::directive_before_modeline(format!("{MODELINE_1_2}%YAML 1.1\n---\na: yes\n"), YamlVersion::V1_2, Schema::Yaml11)]
    #[case::directive_below_1_1("%YAML 1.0\n---\na: yes\n".to_string(), YamlVersion::V1_2, Schema::Yaml11)]
    #[case::directive_above_1_2("%YAML 1.3\n---\na: yes\n".to_string(), YamlVersion::V1_1, Schema::Core)]
    fn a_document_is_read_with_the_schema_of_its_version(
        #[case] text: String,
        #[case] setting: YamlVersion,
        #[case] expected: Schema,
    ) {
        let mut store = DocumentStore::new();

        let stored = store.open(test_uri("doc.yaml"), text, file_of(setting));

        assert_eq!(schemas(&stored), [expected]);
    }

    #[test]
    fn each_document_of_a_file_follows_its_own_directive() {
        let text = "%YAML 1.1\n---\na: yes\n...\n---\na: yes\n...\n%YAML 1.2\n---\na: yes\n";
        let mut store = DocumentStore::new();

        let in_1_2 = store.open(
            test_uri("a.yaml"),
            text.to_string(),
            file_of(YamlVersion::V1_2),
        );
        let in_1_1 = store.open(
            test_uri("b.yaml"),
            text.to_string(),
            file_of(YamlVersion::V1_1),
        );

        // The second document has no directive: it follows the file.
        assert_eq!(
            schemas(&in_1_2),
            [Schema::Yaml11, Schema::Core, Schema::Core]
        );
        assert_eq!(
            schemas(&in_1_1),
            [Schema::Yaml11, Schema::Yaml11, Schema::Core]
        );
    }

    #[test]
    fn a_directive_that_names_no_version_is_reported_and_loads_nothing() {
        let mut store = DocumentStore::new();

        let stored = store.open(
            test_uri("doc.yaml"),
            "%YAML x\n---\na: yes\n".to_string(),
            file_of(YamlVersion::V1_1),
        );

        assert!(!stored.load_diagnostics().is_empty());
    }

    // The settings carry the version of the setting alone; the modeline is read
    // from each text, on every load.
    #[test]
    fn a_reload_reads_the_modeline_of_each_text_again() {
        let mut store = DocumentStore::new();
        let plain = test_uri("plain.yaml");
        let pinned = test_uri("pinned.yaml");
        store.open(
            plain.clone(),
            "a: yes\n".to_string(),
            file_of(YamlVersion::V1_2),
        );
        store.open(
            pinned.clone(),
            format!("{MODELINE_1_2}a: yes\n"),
            file_of(YamlVersion::V1_2),
        );

        store.reparse_all(file_of(YamlVersion::V1_1));

        assert_eq!(schemas(&held(&store, &plain)), [Schema::Yaml11]);
        assert_eq!(
            held(&store, &plain).read_as().yaml_version,
            YamlVersion::V1_1
        );
        assert_eq!(schemas(&held(&store, &pinned)), [Schema::Core]);
        assert_eq!(
            held(&store, &pinned).read_as().yaml_version,
            YamlVersion::V1_2
        );
    }

    #[test]
    fn a_change_that_adds_a_modeline_follows_it() {
        let mut store = DocumentStore::new();
        let uri = test_uri("doc.yaml");
        store.open(
            uri.clone(),
            "a: yes\n".to_string(),
            file_of(YamlVersion::V1_2),
        );

        let changed = store
            .change(
                &uri,
                format!("{MODELINE_1_1}a: yes\n"),
                file_of(YamlVersion::V1_2),
            )
            .expect("the document is open");

        assert_eq!(schemas(&changed), [Schema::Yaml11]);
    }
}
