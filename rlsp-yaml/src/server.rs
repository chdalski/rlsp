// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use rlsp_yaml_parser::node::Document;
use rlsp_yaml_parser::{Schema, Span};
use tower_lsp::jsonrpc::Result;
use tower_lsp::lsp_types::{
    CodeAction, CodeActionOptions, CodeActionParams, CodeActionProviderCapability,
    CodeActionResponse, CodeLens, CodeLensOptions, CodeLensParams, ColorInformation,
    ColorPresentation, ColorPresentationParams, ColorProviderCapability, CompletionOptions,
    CompletionParams, CompletionResponse, Diagnostic, DidChangeConfigurationParams,
    DidChangeTextDocumentParams, DidChangeWatchedFilesParams,
    DidChangeWatchedFilesRegistrationOptions, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, DocumentColorParams, DocumentFormattingParams, DocumentLink,
    DocumentLinkOptions, DocumentLinkParams, DocumentOnTypeFormattingOptions,
    DocumentOnTypeFormattingParams, DocumentRangeFormattingParams, DocumentSymbolParams,
    DocumentSymbolResponse, FileSystemWatcher, FoldingRange, FoldingRangeParams, GlobPattern,
    GotoDefinitionParams, GotoDefinitionResponse, Hover, HoverParams, InitializeParams,
    InitializeResult, InitializedParams, Location, NumberOrString, OneOf, Position,
    PrepareRenameResponse, Range, ReferenceParams, Registration, RenameOptions, RenameParams,
    SelectionRange, SelectionRangeParams, SelectionRangeProviderCapability, SemanticTokens,
    SemanticTokensFullOptions, SemanticTokensOptions, SemanticTokensParams, SemanticTokensResult,
    SemanticTokensServerCapabilities, ServerCapabilities, ServerInfo, TextDocumentSyncCapability,
    TextDocumentSyncKind, TextEdit, Url, WatchKind, WorkDoneProgressOptions, WorkspaceEdit,
};
use tower_lsp::{Client, LanguageServer};

use crate::document_store::{DocumentStore, StoredDocument};
use crate::parser::ReadAs;
use crate::position_encoding::{ClientPositions, PositionConverter};
use crate::schema::{self, ParseContext, SchemaCache, SchemaStoreCatalog};
use crate::schema_validation::Completeness;
pub use crate::settings::Settings;
use crate::settings::{Entry, RejectedValue, Rejection, SettingsRead};

/// The YAML version a document is read with: it chooses the schema that types
/// the document's plain scalars, and nothing of its syntax.
///
/// The version of a document is its `%YAML` directive, else the
/// `$yamlVersion` modeline of its file, else the `yamlVersion` setting, else
/// 1.2.  The parser reads each document with the schema of that version
/// ([`crate::parser::ReadAs::loader`]), and [`YamlVersion::of`] reads it back
/// from the loaded document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YamlVersion {
    /// YAML 1.1 (`yes` is a boolean, `0755` the octal number 493).
    V1_1,
    /// YAML 1.2 (`yes` and `0o755` as the Core schema reads them).
    V1_2,
}

impl YamlVersion {
    /// The version a setting or modeline value names: `"1.1"` is YAML 1.1,
    /// every other value YAML 1.2.
    #[must_use]
    pub fn named(value: &str) -> Self {
        if value == "1.1" {
            Self::V1_1
        } else {
            Self::V1_2
        }
    }

    /// The version `document` was read with.
    #[must_use]
    pub const fn of(document: &Document<Span>) -> Self {
        Self::of_schema(document.schema)
    }

    /// The version whose types `schema` gives.
    #[must_use]
    pub const fn of_schema(schema: Schema) -> Self {
        match schema {
            Schema::Yaml11 => Self::V1_1,
            // Every schema of YAML 1.2, and one this code does not know yet.
            Schema::Failsafe | Schema::Json | Schema::Core | _ => Self::V1_2,
        }
    }
}

/// Kubernetes version used when `kubernetesVersion` is absent or invalid.
const DEFAULT_KUBERNETES_VERSION: &str = "master";

/// Spaces per indent level in the text code actions produce: a code action
/// request carries no tab size.
const CODE_ACTION_TAB_WIDTH: usize = 2;

/// Longest rejected setting value echoed into a client log message, in
/// characters: a rejected `kubernetesVersion` string and any rejected text a
/// settings reader reports.
pub(crate) const MAX_LOGGED_SETTING_CHARS: usize = 32;

/// Longest schema URL echoed into a client log message, in characters.
const MAX_LOGGED_URL_CHARS: usize = 200;

/// Longest client log message about a schema, in characters.
const MAX_SCHEMA_LOG_CHARS: usize = 512;

/// Where a schema URL came from, which decides whether a failure is logged.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SchemaSource {
    /// Named by the user or a catalog: a modeline, the `schemas` setting, or a
    /// `SchemaStore` match.
    Declared,
    /// Guessed from a root `apiVersion` and `kind`.
    AutoDetectedKubernetes,
}

/// Build the log message for a schema that could not be applied.
///
/// The URL and the error text can carry attacker-chosen content (a modeline,
/// a catalog entry, a server's error), so the message drops URL credentials,
/// query and fragment, replaces control and bidirectional-formatting
/// characters, and is length-capped.
fn schema_failure_message(schema_url: &str, error: &schema::SchemaError) -> String {
    printable_log_message(&format!(
        "Schema {} could not be applied: {error}",
        loggable_url(schema_url)
    ))
}

/// Build the log message for a schema whose validation stopped early.
///
/// The text is fixed and the URL goes through the same sanitizing as in
/// [`schema_failure_message`].
fn validation_incomplete_message(schema_url: &str) -> String {
    printable_log_message(&format!(
        "Validation against schema {} is incomplete: it stopped at its work or \
         diagnostic limit, so some problems may not be reported",
        loggable_url(schema_url)
    ))
}

/// Build the Warning for a `kubernetesVersion` setting that is not a valid
/// version, or `None` when the setting is absent or valid.
///
/// The rejected value comes from workspace settings, so it is cut, escaped,
/// and put last: the cut can then never remove the explanation.
fn invalid_kubernetes_version_message(raw: Option<&str>) -> Option<String> {
    let raw = raw.filter(|value| schema::KubernetesVersion::new(value).is_none())?;
    Some(printable_log_message(&format!(
        "Setting kubernetesVersion must be \"master\" or MAJOR.MINOR.PATCH with digits only \
         (for example \"1.29.0\", without a leading \"v\"); falling back to \
         \"{DEFAULT_KUBERNETES_VERSION}\". Rejected value: {:?}",
        truncate_chars(raw, MAX_LOGGED_SETTING_CHARS)
    )))
}

/// Build the Warning for a setting or setting entry the settings reader
/// rejected.
///
/// The rejected value and the schema key come from workspace settings, so the
/// message names the setting from a fixed list, shows a schema key only through
/// [`loggable_url`], describes the value in at most [`MAX_LOGGED_SETTING_CHARS`]
/// characters (containers by size only), and puts it last so the cap of
/// [`printable_log_message`] can never remove the explanation.
fn rejection_message(rejection: &Rejection) -> String {
    let subject = match &rejection.entry {
        Entry::Whole => format!("Setting {}", rejection.setting),
        Entry::Index(index) => format!("Setting {}, entry {index}", rejection.setting),
        Entry::Key(key) => format!("Setting {}, entry {}", rejection.setting, loggable_url(key)),
    };
    let outcome = match rejection.entry {
        Entry::Whole => "falling back to its default",
        Entry::Index(_) | Entry::Key(_) => "the entry is ignored",
    };
    printable_log_message(&format!(
        "{subject} must be {}; {outcome}. Rejected value: {}",
        rejection.expected,
        describe_rejected_value(&rejection.found)
    ))
}

fn describe_rejected_value(found: &RejectedValue) -> String {
    match found {
        RejectedValue::Null => "null".to_string(),
        RejectedValue::Bool(flag) => flag.to_string(),
        RejectedValue::Number(number) => number.clone(),
        RejectedValue::Text(text) => {
            format!("{:?}", truncate_chars(text, MAX_LOGGED_SETTING_CHARS))
        }
        RejectedValue::Array(len) => format!("an array of {len} elements"),
        RejectedValue::Object(len) => format!("an object with {len} entries"),
        RejectedValue::Withheld(kind) => format!("{kind} (not logged)"),
    }
}

/// Every Warning a settings update has to send: one per listed rejection, one
/// line counting the unlisted ones, and the `kubernetesVersion` Warning.
///
/// A `kubernetesVersion` of the wrong type is a rejection and reads as absent,
/// so the two never report the same value.
fn settings_warnings(read: &SettingsRead) -> Vec<String> {
    let unlisted = (read.unlisted_rejections > 0).then(|| {
        format!(
            "{} further rejected settings or entries are not listed",
            read.unlisted_rejections
        )
    });
    read.rejections
        .iter()
        .map(rejection_message)
        .chain(unlisted)
        .chain(invalid_kubernetes_version_message(
            read.settings.kubernetes_version.as_deref(),
        ))
        .collect()
}

/// Replace control and bidirectional-formatting characters in `message` and cap
/// its length at [`MAX_SCHEMA_LOG_CHARS`].
fn printable_log_message(message: &str) -> String {
    let printable: String = message
        .chars()
        .map(|c| if is_unsafe_log_char(c) { '?' } else { c })
        .collect();
    truncate_chars(&printable, MAX_SCHEMA_LOG_CHARS)
}

/// The part of `raw` that identifies a schema without exposing credentials:
/// scheme, host, port, and path, capped at [`MAX_LOGGED_URL_CHARS`].
///
/// A URL that does not parse is replaced by a placeholder, since stripping
/// credentials from unstructured text is not reliable.
fn loggable_url(raw: &str) -> String {
    let Ok(mut url) = Url::parse(raw) else {
        return format!("<unparsable URL, {} bytes>", raw.len());
    };
    // Both setters fail only for URLs that cannot carry userinfo; there is
    // nothing to strip then.
    url.set_username("").ok();
    url.set_password(None).ok();
    url.set_query(None);
    url.set_fragment(None);
    truncate_chars(url.as_str(), MAX_LOGGED_URL_CHARS)
}

const fn is_unsafe_log_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{2028}' | '\u{2029}'
                | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

/// Keep at most `max` characters of `s`, marking a cut with `…`.
fn truncate_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &s[..cut]),
        None => s.to_string(),
    }
}

/// What a document handler reads of an open document: the value the store
/// holds, shared with it, and the converter for its text.
struct OpenDocument {
    stored: Arc<StoredDocument>,
    /// Converts the positions of the text between the code-point columns the
    /// features count and the UTF-16 columns of the client.
    converter: PositionConverter,
}

impl OpenDocument {
    fn text(&self) -> &str {
        self.stored.text()
    }

    /// The documents loaded from the text; empty when the text did not load,
    /// and when it holds no document.
    fn documents(&self) -> &[rlsp_yaml_parser::node::Document<rlsp_yaml_parser::Span>] {
        self.stored.documents()
    }

    /// The documents for a handler that answers nothing without one: `None`
    /// when there is none.
    fn non_empty_documents(
        &self,
    ) -> Option<&[rlsp_yaml_parser::node::Document<rlsp_yaml_parser::Span>]> {
        Some(self.documents()).filter(|documents| !documents.is_empty())
    }
}

// Lock acquisition order — always acquire in this sequence to prevent deadlock.
// Every handler that needs multiple locks must follow this order and must fully
// release each guard (let it drop) before acquiring the next:
//
//   1. document_store
//   2. schema_associations
//   3. schema_cache
//   4. diagnostics
//   5. settings
//
// schemastore_catalog is independent — it is never held concurrently with any
// of the above locks.
//
// No std::sync::Mutex guard may be held across an .await point. Extract the
// needed data as owned values, drop the guard, then call async operations.
/// The LSP server backend holding shared state for all document handlers.
pub struct Backend {
    client: Client,
    document_store: Mutex<DocumentStore>,
    /// Maps document URI to the schema URL associated with that document.
    schema_associations: Mutex<HashMap<Url, String>>,
    /// In-memory schema cache shared across all documents.
    schema_cache: Mutex<SchemaCache>,
    /// The diagnostics last computed per document, with internal positions
    /// (columns count code points): code actions compare them with the spans
    /// of the AST. They are converted to client columns when published and
    /// when attached to an action.
    diagnostics: Mutex<HashMap<Url, Vec<Diagnostic>>>,
    settings: Mutex<Settings>,
    /// Lazily-fetched `SchemaStore` catalog, cached for the session.
    schemastore_catalog: Mutex<Option<Arc<SchemaStoreCatalog>>>,
    /// Whether the client announced `textDocument.codeAction.disabledSupport` at
    /// `initialize`. Set once; a client that never announces it is unsupported.
    code_action_disabled_support: OnceLock<bool>,
}

impl Backend {
    /// Create a new backend with the given LSP client handle.
    #[must_use]
    pub fn new(client: Client) -> Self {
        Self {
            client,
            document_store: Mutex::new(DocumentStore::new()),
            schema_associations: Mutex::new(HashMap::new()),
            schema_cache: Mutex::new(SchemaCache::new()),
            diagnostics: Mutex::new(HashMap::new()),
            settings: Mutex::new(Settings::default()),
            schemastore_catalog: Mutex::new(None),
            code_action_disabled_support: OnceLock::new(),
        }
    }

    pub(crate) fn get_custom_tags(&self) -> Vec<String> {
        self.settings
            .lock()
            .ok()
            .map(|s| s.custom_tags.clone())
            .unwrap_or_default()
    }

    /// Return `true` if a key the schema names gets no YAML 1.1 hint
    /// (default: `true`).
    pub(crate) fn get_yaml11_keys_follow_schema(&self) -> bool {
        self.settings
            .lock()
            .ok()
            .is_none_or(|s| s.yaml11_keys_follow_schema.unwrap_or(true))
    }

    pub(crate) fn get_key_ordering(&self) -> bool {
        self.settings.lock().is_ok_and(|s| s.key_ordering)
    }

    /// The workspace's `schemas` setting, cloned so no lock is held while
    /// matching.
    pub(crate) fn get_schemas(&self) -> BTreeMap<String, schema::FilePatterns> {
        self.settings
            .lock()
            .ok()
            .map(|s| s.schemas.clone())
            .unwrap_or_default()
    }

    /// The configured Kubernetes version, or `master` when it is absent or
    /// invalid. Called for every document, so it never logs; the Warning for an
    /// invalid value is sent once per settings change by `store_settings`.
    pub(crate) fn get_kubernetes_version(&self) -> schema::KubernetesVersion {
        self.settings
            .lock()
            .ok()
            .and_then(|s| {
                s.kubernetes_version
                    .as_deref()
                    .and_then(schema::KubernetesVersion::new)
            })
            .unwrap_or_else(schema::KubernetesVersion::master)
    }

    /// Return `true` if `SchemaStore` automatic association is enabled.
    ///
    /// Defaults to `true` when `schemaStore` is absent from settings.
    pub(crate) fn get_schema_store_enabled(&self) -> bool {
        self.settings
            .lock()
            .ok()
            .is_none_or(|s| s.schema_store.unwrap_or(true))
    }

    /// Return the configured HTTP proxy URL, or `None` if not set.
    pub(crate) fn get_http_proxy(&self) -> Option<String> {
        self.settings.lock().ok().and_then(|s| s.http_proxy.clone())
    }

    /// Return `true` if `format` keyword validation is enabled.
    ///
    /// Defaults to `true` when `formatValidation` is absent from settings.
    pub(crate) fn get_format_validation(&self) -> bool {
        self.settings
            .lock()
            .ok()
            .is_none_or(|s| s.format_validation.unwrap_or(true))
    }

    /// Return the cached `SchemaStore` catalog, fetching it on first call.
    ///
    /// On fetch failure, logs a warning and returns `None` — `SchemaStore`
    /// is non-fatal: the server continues without it.
    ///
    /// Pattern: check cache under lock → drop lock → fetch if miss →
    /// re-acquire lock → insert. No lock is held across the blocking fetch.
    async fn get_or_fetch_schemastore_catalog(&self) -> Option<Arc<SchemaStoreCatalog>> {
        // Check cache without holding the lock across spawn_blocking.
        let cached = self
            .schemastore_catalog
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(Arc::clone));

        if cached.is_some() {
            return cached;
        }

        // Cache miss — fetch without holding any lock.
        let proxy = self.get_http_proxy();
        let fetched = tokio::task::spawn_blocking(move || {
            crate::schema::fetch_schemastore_catalog(proxy.as_deref())
        })
        .await;

        match fetched {
            Ok(Ok(catalog)) => {
                let catalog = Arc::new(catalog);
                // Concurrent misses both fetch; the first to finish wins, so
                // every caller shares one catalog.
                match self.schemastore_catalog.lock() {
                    Ok(mut guard) => Some(Arc::clone(guard.get_or_insert(catalog))),
                    Err(_) => Some(catalog),
                }
            }
            Ok(Err(e)) => {
                self.client
                    .log_message(
                        tower_lsp::lsp_types::MessageType::WARNING,
                        format!("SchemaStore catalog fetch failed: {e}"),
                    )
                    .await;
                None
            }
            Err(_) => None,
        }
    }

    /// Return the raw text of the document at `uri`, or `None` if not open.
    pub fn get_document_text(&self, uri: &str) -> Option<String> {
        let parsed = Url::parse(uri).ok()?;
        let store = self.document_store.lock().ok()?;
        store.get(&parsed).map(str::to_string)
    }

    /// Read the open document at `uri` for a document handler, or `None` when
    /// it is not open. The handler shares the value the store holds, so the
    /// spans of the documents fit the text, and the converter is built from
    /// that text. Nothing is copied.
    fn read_document(&self, uri: &Url) -> Option<OpenDocument> {
        let stored = self.document_store.lock().ok()?.stored(uri)?;
        let converter = PositionConverter::new(stored.text());
        Some(OpenDocument { stored, converter })
    }

    /// Return the diagnostics last computed for `uri`, or `None`, with
    /// internal positions: columns count code points, not the UTF-16 code
    /// units of the client. The client gets them converted.
    pub fn get_diagnostics(&self, uri: &str) -> Option<Vec<Diagnostic>> {
        let parsed = Url::parse(uri).ok()?;
        let diags = self.diagnostics.lock().ok()?;
        diags.get(&parsed).cloned()
    }

    /// Pre-populate the schema cache so integration tests can exercise schema
    /// validation without a network fetch.
    ///
    /// Use a `$schema=<schema_url>` modeline in the test document so that
    /// `process_schema` picks up the URL, normalises it, and finds the schema
    /// already in the cache — skipping the network call entirely.
    /// `schema_url` must be a valid `https://` URL (the same value used in the
    /// modeline), since `validate_and_normalize_url` only permits http/https.
    #[doc(hidden)]
    pub fn seed_schema_cache(&self, schema_url: &str, schema: crate::schema::ParsedSchema) {
        if let Ok(mut cache) = self.schema_cache.lock() {
            cache.insert(schema_url.to_string(), Arc::new(schema));
        }
    }

    /// Pre-populate the `SchemaStore` catalog so integration tests can exercise
    /// catalog matching without a network fetch.
    ///
    /// Build `catalog` with [`crate::schema::parse_schemastore_catalog`] and
    /// seed the schema it names with [`Self::seed_schema_cache`], so that
    /// `process_schema` finds it in the cache.
    #[doc(hidden)]
    pub fn seed_schemastore_catalog(&self, catalog: SchemaStoreCatalog) {
        if let Ok(mut cached) = self.schemastore_catalog.lock() {
            *cached = Some(Arc::new(catalog));
        }
    }

    /// Tell the user in the client log why `schema_url` could not be applied.
    ///
    /// Auto-detected Kubernetes schemas stay silent: their URL is a guess, and
    /// the schema repository may not hold the version asked for.
    async fn log_schema_failure(
        &self,
        source: SchemaSource,
        schema_url: &str,
        error: &crate::schema::SchemaError,
    ) {
        if source == SchemaSource::AutoDetectedKubernetes {
            return;
        }
        self.client
            .log_message(
                tower_lsp::lsp_types::MessageType::WARNING,
                schema_failure_message(schema_url, error),
            )
            .await;
    }

    /// Tell the user in the client log that validation against `schema_url`
    /// stopped early, so its diagnostics are incomplete.
    ///
    /// Unlike a failed fetch this is logged for every source: the schema
    /// loaded, so even an auto-detected Kubernetes URL was right.
    async fn log_validation_incomplete(&self, schema_url: &str) {
        self.client
            .log_message(
                tower_lsp::lsp_types::MessageType::WARNING,
                validation_incomplete_message(schema_url),
            )
            .await;
    }

    /// Normalize `schema_url`, record the association, fetch/cache the schema,
    /// and append schema-validation diagnostics to `diagnostics`.
    ///
    /// Returns the schema it validated with, `None` on every way that ends
    /// without one.
    ///
    /// Failures are logged to the client according to `source`; a run that
    /// stops early is logged for every source.
    ///
    /// No Mutex guard is held across any `.await` point.
    async fn process_schema(
        &self,
        uri: &Url,
        schema_url: &str,
        diagnostics: &mut Vec<Diagnostic>,
        documents: &[rlsp_yaml_parser::node::Document<rlsp_yaml_parser::Span>],
        source: SchemaSource,
    ) -> Option<Arc<crate::schema::ParsedSchema>> {
        let normalised = match crate::schema::validate_and_normalize_url(schema_url) {
            Ok(url) => Some(url),
            Err(e) => {
                self.log_schema_failure(source, schema_url, &e).await;
                None
            }
        };

        let url = normalised?;

        // Record the association (lock → insert → drop).
        if let Ok(mut assoc) = self.schema_associations.lock() {
            assoc.insert(uri.clone(), url.clone());
        }

        // Check cache without holding the lock across spawn_blocking.
        let cached = self
            .schema_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(&url).cloned());

        let schema = if let Some(s) = cached {
            // Already parsed as this URL's own schema, with remote `$ref` resolution.
            Some(s)
        } else {
            // Take the cache out of the Mutex so it can be moved into
            // spawn_blocking (which requires 'static).  Replace with an
            // empty cache, then put the enriched cache back after the fetch.
            let mut taken_cache = self
                .schema_cache
                .lock()
                .ok()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default();

            let url_clone = url.clone();
            let proxy = self.get_http_proxy();
            let join_result = tokio::task::spawn_blocking(move || {
                let mut ctx = ParseContext::new(&mut taken_cache, proxy.as_deref());
                let result =
                    crate::schema::fetch_schema_raw(&url_clone, proxy.as_deref(), Some(&mut ctx));
                (result, taken_cache)
            })
            .await;

            let Ok((fetch_result, returned_cache)) = join_result else {
                return None;
            };

            // Merge the returned cache back into the live cache.  merge()
            // keeps the first-write-wins invariant: any URL inserted by a
            // concurrent process_schema call during the spawn_blocking
            // window is not overwritten.
            if let Ok(mut guard) = self.schema_cache.lock() {
                guard.merge(returned_cache);
            }

            match fetch_result {
                Ok((document, schema)) => {
                    let schema = Arc::new(schema);
                    if let Ok(mut cache) = self.schema_cache.lock() {
                        cache.insert_document(url.clone(), document);
                        cache.insert(url, Arc::clone(&schema));
                    }
                    Some(schema)
                }
                Err(e) => {
                    self.log_schema_failure(source, &url, &e).await;
                    None
                }
            }
        };

        if let Some(s) = &schema {
            let format_validation = self.get_format_validation();
            let validation =
                crate::schema_validation::validate_schema(documents, s, format_validation);
            diagnostics.extend(validation.diagnostics);
            if validation.completeness == Completeness::StoppedEarly {
                self.log_validation_incomplete(schema_url).await;
            }
        }
        schema
    }

    /// Route schema validation for a document, trying modeline → workspace
    /// associations → Kubernetes auto-detection → `SchemaStore` in that order.
    ///
    /// Returns the schema the documents were validated with, `None` when no
    /// schema applies or it could not be loaded.
    ///
    /// Lock ordering: `schema_associations` → `schema_cache` (`document_store`
    /// is not held here; diagnostics is accumulated by the caller).
    /// No Mutex guard is held across any `.await` point.
    async fn run_schema_validation(
        &self,
        uri: &Url,
        text: &str,
        documents: &[rlsp_yaml_parser::node::Document<rlsp_yaml_parser::Span>],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Option<Arc<crate::schema::ParsedSchema>> {
        if let Some(schema_url) = crate::schema::extract_schema_url(text) {
            if schema_url.eq_ignore_ascii_case("none") {
                // $schema=none disables schema processing for this document.
                // Clear any previous association so stale schema info is not
                // carried over from a prior save.
                if let Ok(mut assoc) = self.schema_associations.lock() {
                    assoc.remove(uri);
                }
                return None;
            }
            return self
                .process_schema(
                    uri,
                    &schema_url,
                    diagnostics,
                    documents,
                    SchemaSource::Declared,
                )
                .await;
        }
        // No modeline — check workspace associations, then auto-detection.
        // get_schemas(), get_kubernetes_version(), and
        // get_schema_store_enabled() each acquire and release the settings
        // lock before any schema_associations or schema_cache lock is taken.
        let schemas = self.get_schemas();
        let k8s_version = self.get_kubernetes_version();
        let schema_store_enabled = self.get_schema_store_enabled();
        let filename = uri.path();
        if let Some(schema_url) = crate::schema::match_schema_by_filename(filename, &schemas) {
            self.process_schema(
                uri,
                &schema_url,
                diagnostics,
                documents,
                SchemaSource::Declared,
            )
            .await
        } else if let Some(resource) = crate::schema::detect_kubernetes_resource(documents)
            && let Some(schema_url) = crate::schema::kubernetes_schema_url(&resource, &k8s_version)
        {
            // Third fallback: Kubernetes auto-detection.  A custom resource
            // has no URL and goes on to SchemaStore.
            self.process_schema(
                uri,
                &schema_url,
                diagnostics,
                documents,
                SchemaSource::AutoDetectedKubernetes,
            )
            .await
        } else if schema_store_enabled {
            // Fourth fallback: SchemaStore catalog.
            // get_or_fetch_schemastore_catalog() acquires and releases
            // schemastore_catalog lock without holding any other lock.
            if let Some(catalog) = self.get_or_fetch_schemastore_catalog().await
                && let Some(schema_url) = crate::schema::match_schemastore(filename, &catalog)
            {
                self.process_schema(
                    uri,
                    &schema_url,
                    diagnostics,
                    documents,
                    SchemaSource::Declared,
                )
                .await
            } else {
                None
            }
        } else {
            None
        }
    }

    /// Validate `stored`, what the document store holds for `uri`, and publish
    /// the diagnostics.
    ///
    /// Nothing is loaded here: the syntax diagnostics, the documents the
    /// validators read and the text all come from `stored`, so the diagnostics
    /// describe the load the requests answer from.
    async fn validate_and_publish(&self, uri: Url, stored: &StoredDocument) {
        let text = stored.text();
        let documents = stored.documents();
        if !self.get_validate() {
            if let Ok(mut diags) = self.diagnostics.lock() {
                diags.insert(uri.clone(), Vec::new());
            }
            self.client.publish_diagnostics(uri, Vec::new(), None).await;
            return;
        }

        let mut diagnostics = stored.load_diagnostics().to_vec();

        // Run validators and combine diagnostics
        diagnostics.extend(crate::validation::validators::validate_unused_anchors(
            documents,
        ));
        let validation_settings = {
            let settings = self.settings.lock().ok();
            settings
                .as_ref()
                .map_or_else(crate::validation::ValidationSettings::default, |s| {
                    crate::validation::ValidationSettings::from_settings(s)
                })
        };
        diagnostics.extend(crate::validation::validators::validate_flow_style(
            documents,
            &validation_settings,
        ));
        diagnostics.extend(crate::validation::validators::validate_duplicate_keys(
            documents,
            &validation_settings,
        ));

        // Custom tag validation: merge workspace settings tags with per-document modeline tags.
        // get_custom_tags() and get_key_ordering() acquire and release the settings lock before
        // any other lock below.
        let key_ordering = self.get_key_ordering();
        if key_ordering {
            diagnostics.extend(crate::validation::validators::validate_key_ordering(
                documents,
            ));
        }

        // Parse settings tags and modeline tags into CustomTag entries.
        // Modeline wins on name collision: insert settings first, then let modeline overwrite.
        let mut tag_map: std::collections::HashMap<
            String,
            crate::validation::validators::CustomTag,
        > = self
            .get_custom_tags()
            .into_iter()
            .map(|s| {
                let ct = crate::validation::validators::parse_custom_tag(&s);
                (ct.name.clone(), ct)
            })
            .collect();
        for s in crate::schema::extract_custom_tags(text) {
            let ct = crate::validation::validators::parse_custom_tag(&s);
            tag_map.insert(ct.name.clone(), ct);
        }
        let allowed_tags: Vec<crate::validation::validators::CustomTag> =
            tag_map.into_values().collect();
        diagnostics.extend(crate::validation::validators::validate_custom_tags(
            documents,
            &allowed_tags,
        ));

        // Schema validation — see run_schema_validation for routing logic.
        // It runs first because the hints need its schema; its diagnostics
        // keep their place after those of the validators.
        let mut schema_diagnostics = Vec::new();
        let schema = self
            .run_schema_validation(&uri, text, documents, &mut schema_diagnostics)
            .await;

        // YAML 1.1 compatibility: the validator hints in the documents read
        // as YAML 1.2 and in no other, and not on a key the schema names
        // unless the setting asks for those hints.
        let named = schema
            .as_deref()
            .filter(|_| self.get_yaml11_keys_follow_schema());
        diagnostics.extend(crate::validation::validators::validate_yaml11_compat(
            documents, named,
        ));

        diagnostics.extend(crate::validation::validators::validate_large_integer_keys(
            documents,
        ));

        diagnostics.extend(schema_diagnostics);

        // Filter out suppressed diagnostics before storing and publishing.
        let suppressions = crate::validation::suppression::build_suppression_map(text);
        diagnostics.retain(|diag| {
            let code = diag.code.as_ref().and_then(|c| match c {
                NumberOrString::String(s) => Some(s.as_str()),
                NumberOrString::Number(_) => None,
            });
            !suppressions.is_suppressed(diag.range.start.line, code.unwrap_or(""))
        });

        // Of the diagnostics that are reported, a scalar keeps its strongest
        // one about the YAML versions; a suppressed one drops no other.
        crate::validation::version_diagnostics::keep_the_strongest_per_scalar(&mut diagnostics);

        if let Ok(mut diags) = self.diagnostics.lock() {
            diags.insert(uri.clone(), diagnostics.clone());
        }

        self.client
            .publish_diagnostics(
                uri,
                diagnostics.to_client(&PositionConverter::new(text)),
                None,
            )
            .await;
    }

    /// Return the server capabilities that do not depend on the client;
    /// `initialize` adds the one that does.
    #[must_use]
    pub fn capabilities() -> ServerCapabilities {
        ServerCapabilities {
            text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
            hover_provider: Some(tower_lsp::lsp_types::HoverProviderCapability::Simple(true)),
            document_symbol_provider: Some(OneOf::Left(true)),
            completion_provider: Some(CompletionOptions {
                resolve_provider: Some(false),
                ..CompletionOptions::default()
            }),
            definition_provider: Some(OneOf::Left(true)),
            references_provider: Some(OneOf::Left(true)),
            folding_range_provider: Some(
                tower_lsp::lsp_types::FoldingRangeProviderCapability::Simple(true),
            ),
            rename_provider: Some(OneOf::Right(RenameOptions {
                prepare_provider: Some(true),
                work_done_progress_options: WorkDoneProgressOptions::default(),
            })),
            document_link_provider: Some(DocumentLinkOptions {
                resolve_provider: Some(false),
                work_done_progress_options: WorkDoneProgressOptions::default(),
            }),
            selection_range_provider: Some(SelectionRangeProviderCapability::Simple(true)),
            // `initialize` offers code actions to a client that can read them.
            code_action_provider: None,
            code_lens_provider: Some(CodeLensOptions {
                resolve_provider: Some(false),
            }),
            document_formatting_provider: Some(OneOf::Left(true)),
            document_range_formatting_provider: Some(OneOf::Left(true)),
            document_on_type_formatting_provider: Some(DocumentOnTypeFormattingOptions {
                first_trigger_character: "\n".to_string(),
                more_trigger_character: None,
            }),
            semantic_tokens_provider: Some(
                SemanticTokensServerCapabilities::SemanticTokensOptions(SemanticTokensOptions {
                    legend: crate::analysis::semantic_tokens::legend(),
                    full: Some(SemanticTokensFullOptions::Bool(true)),
                    ..SemanticTokensOptions::default()
                }),
            ),
            color_provider: Some(ColorProviderCapability::Simple(true)),
            ..ServerCapabilities::default()
        }
    }

    /// Return `true` if color decorators are enabled (default: `true`).
    pub(crate) fn get_color_decorators_enabled(&self) -> bool {
        self.settings
            .lock()
            .ok()
            .is_none_or(|s| s.color_decorators.unwrap_or(true))
    }

    /// Return `true` if diagnostic validation is enabled (default: `true`).
    pub(crate) fn get_validate(&self) -> bool {
        self.settings
            .lock()
            .ok()
            .is_none_or(|s| s.validate.unwrap_or(true))
    }

    /// Return `true` if hover responses are enabled (default: `true`).
    pub(crate) fn get_hover_enabled(&self) -> bool {
        self.settings
            .lock()
            .ok()
            .is_none_or(|s| s.hover.unwrap_or(true))
    }

    /// Return `true` if completion responses are enabled (default: `true`).
    pub(crate) fn get_completion_enabled(&self) -> bool {
        self.settings
            .lock()
            .ok()
            .is_none_or(|s| s.completion.unwrap_or(true))
    }

    /// Return the maximum number of items computed for document symbols and
    /// folding ranges. Defaults to 5000 when absent.
    pub(crate) fn get_max_items_computed(&self) -> usize {
        self.settings
            .lock()
            .ok()
            .and_then(|s| s.max_items_computed)
            .unwrap_or(5000)
    }

    /// How the settings have documents loaded: the nesting limit and the YAML
    /// version of a file without a modeline (defaults: [`ReadAs::default`]).
    ///
    /// A handler reads it once and passes the value on, so that one request
    /// never loads in two ways.
    pub(crate) fn get_read_as(&self) -> ReadAs {
        self.settings
            .lock()
            .ok()
            .map_or_else(ReadAs::default, |s| s.read_as())
    }

    /// Replace the stored settings; the single store path for `initialize`
    /// and `did_change_configuration`.
    ///
    /// Returns how the new settings have documents loaded when that differs
    /// from the old settings, in the nesting limit or in the YAML version: the
    /// caller has to load the open documents again. Old and new value are
    /// compared under one settings lock, so no change is lost.
    ///
    /// Sends one Warning to the client log per rejected setting or entry (see
    /// [`settings_warnings`]) and one for an invalid `kubernetesVersion`
    /// string. `Client::log_message` is not held back before initialization
    /// completes, so this also reaches the client from `initialize`.
    async fn store_settings(&self, read: SettingsRead) -> Option<ReadAs> {
        let warnings = settings_warnings(&read);
        let new = read.settings.read_as();
        let changed = self.settings.lock().ok().and_then(|mut s| {
            let old = s.read_as();
            *s = read.settings;
            (old != new).then_some(new)
        });
        for message in warnings {
            self.client
                .log_message(tower_lsp::lsp_types::MessageType::WARNING, message)
                .await;
        }
        changed
    }

    /// Load every open document again as `read_as` says and publish its
    /// diagnostics.
    ///
    /// The store parses the texts it already holds under one lock, so a text
    /// the client changes meanwhile is never replaced by an older one. A
    /// document whose text changed before its turn is skipped: its own change
    /// has published diagnostics for the newer text. So is every document once
    /// the settings have moved on to another limit or version: the settings
    /// update that moved them runs its own loop. The store is then left alone
    /// as well, so an older update cannot load it in a way the settings no
    /// longer ask for.
    async fn reparse_open_documents(&self, read_as: ReadAs) {
        if self.get_read_as() != read_as {
            return;
        }
        let docs = match self.document_store.lock() {
            Ok(mut store) => store.reparse_all(read_as),
            Err(_) => return,
        };
        for (uri, stored) in docs {
            if self.load_is_current(&uri, stored.text(), read_as) {
                self.validate_and_publish(uri, &stored).await;
            }
        }
    }

    /// Whether the load of `text` as `read_as`, a value of the settings, still
    /// describes the open document `uri`: the settings still say `read_as`,
    /// and the store holds that text. The settings lock is released before
    /// the store lock is taken.
    fn load_is_current(&self, uri: &Url, text: &str, read_as: ReadAs) -> bool {
        self.get_read_as() == read_as
            && self
                .document_store
                .lock()
                .is_ok_and(|store| store.get(uri) == Some(text))
    }

    /// The text that formatting leaves of `open`, or `None` when its text did
    /// not load: such a text gets no edit.
    ///
    /// The formatter works on a copy of the load the store holds and loads
    /// nothing of the input. It settles its copy, which the store's value must
    /// not see.
    fn formatted(&self, uri: &Url, open: &OpenDocument, tab_width: usize) -> Option<String> {
        let documents = open.stored.loaded_documents()?.to_vec();
        let options = self.format_options(uri, &open.stored, tab_width);
        Some(crate::editing::formatter::format_loaded(
            open.text(),
            documents,
            &options,
        ))
    }

    fn resolve_editor_config(
        uri: &Url,
        respect: bool,
    ) -> crate::editing::editor_config::EditorConfigSettings {
        if respect {
            crate::editing::editor_config::resolve(uri)
        } else {
            crate::editing::editor_config::EditorConfigSettings::default()
        }
    }

    /// The formatter options for the open document `stored` at `uri`.
    ///
    /// Each option comes from the workspace settings first; `print_width`,
    /// `line_ending`, and `insert_final_newline` fall back to the
    /// `.editorconfig` (unless `formatRespectEditorconfig` is off), then to the
    /// default. `tab_width` is the caller's: the request's tab size for
    /// formatting, a fixed width for the code actions. The nesting limit and
    /// the YAML version are not the settings' but the ones `stored` was loaded
    /// with, so that the formatter and the code actions load the text they
    /// make as its source was loaded.
    fn format_options(
        &self,
        uri: &Url,
        stored: &StoredDocument,
        tab_width: usize,
    ) -> crate::editing::formatter::YamlFormatOptions {
        let read_as = stored.read_as();
        let settings = self.settings.lock().ok();
        let respect_ec = settings
            .as_ref()
            .and_then(|s| s.format_respect_editorconfig)
            .unwrap_or(true);
        let ec = Self::resolve_editor_config(uri, respect_ec);
        let options = crate::editing::formatter::YamlFormatOptions {
            print_width: settings
                .as_ref()
                .and_then(|s| s.format_print_width)
                .or(ec.max_line_length)
                .unwrap_or(80),
            tab_width,
            single_quote: settings
                .as_ref()
                .and_then(|s| s.format_single_quote)
                .unwrap_or(false),
            preserve_quotes: settings
                .as_ref()
                .and_then(|s| s.format_preserve_quotes)
                .unwrap_or(false),
            format_remove_unneeded_quotes: settings
                .as_ref()
                .and_then(|s| s.format_remove_unneeded_quotes)
                .unwrap_or(false),
            format_remove_redundant_tags: settings
                .as_ref()
                .and_then(|s| s.format_remove_redundant_tags)
                .unwrap_or(false),
            bracket_spacing: settings
                .as_ref()
                .and_then(|s| s.format_bracket_spacing)
                .unwrap_or(true),
            yaml_version: read_as.yaml_version,
            format_enforce_block_style: settings
                .as_ref()
                .and_then(|s| s.format_enforce_block_style)
                .unwrap_or(false),
            format_indent_sequences: settings
                .as_ref()
                .and_then(|s| s.format_indent_sequences)
                .unwrap_or(true),
            line_ending: ec
                .end_of_line
                .unwrap_or(crate::editing::editor_config::LineEnding::Lf),
            insert_final_newline: ec.insert_final_newline.unwrap_or(true),
            max_nesting_depth: read_as.max_nesting_depth,
        };
        drop(settings);
        options
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        let read = params
            .initialization_options
            .as_ref()
            .and_then(SettingsRead::from_json)
            .unwrap_or_default();
        let code_action = params
            .capabilities
            .text_document
            .as_ref()
            .and_then(|text_document| text_document.code_action.as_ref());
        let disabled_support = code_action
            .and_then(|code_action| code_action.disabled_support)
            .unwrap_or(false);
        self.code_action_disabled_support
            .get_or_init(|| disabled_support);
        // The answer to a code-action request holds `CodeAction` literals, which
        // only a client that announces its support for them can read, and only
        // such a client may be told the kinds.
        let code_action_provider = code_action
            .is_some_and(|code_action| code_action.code_action_literal_support.is_some())
            .then(|| {
                CodeActionProviderCapability::Options(CodeActionOptions {
                    code_action_kinds: Some(crate::editing::code_actions::PROVIDED_KINDS.to_vec()),
                    work_done_progress_options: WorkDoneProgressOptions::default(),
                    resolve_provider: None,
                })
            });
        // No document is open before `initialize`, so a changed nesting limit
        // has nothing to load again.
        self.store_settings(read).await;
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                code_action_provider,
                ..Self::capabilities()
            },
            // The name and the version Cargo built this crate with.
            server_info: Some(ServerInfo {
                name: env!("CARGO_PKG_NAME").to_string(),
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
            ..InitializeResult::default()
        })
    }

    async fn did_change_configuration(&self, params: DidChangeConfigurationParams) {
        if let Some(read) = SettingsRead::from_json(&params.settings)
            && let Some(read_as) = self.store_settings(read).await
        {
            self.reparse_open_documents(read_as).await;
        }
    }

    async fn initialized(&self, _: InitializedParams) {
        let watchers = vec![
            FileSystemWatcher {
                glob_pattern: GlobPattern::String("**/*.yaml".to_string()),
                kind: Some(WatchKind::all()),
            },
            FileSystemWatcher {
                glob_pattern: GlobPattern::String("**/*.yml".to_string()),
                kind: Some(WatchKind::all()),
            },
            FileSystemWatcher {
                glob_pattern: GlobPattern::String("**/.editorconfig".to_string()),
                kind: Some(WatchKind::all()),
            },
        ];
        let registration = Registration {
            id: "yaml-file-watcher".to_string(),
            method: "workspace/didChangeWatchedFiles".to_string(),
            register_options: serde_json::to_value(DidChangeWatchedFilesRegistrationOptions {
                watchers,
            })
            .ok(),
        };
        let client = self.client.clone();
        tokio::spawn(async move {
            let _ = client.register_capability(vec![registration]).await;
        });
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }

    async fn did_change_watched_files(&self, params: DidChangeWatchedFilesParams) {
        // Invalidate the .editorconfig cache if any changed file is a .editorconfig.
        let has_editorconfig_change = params
            .changes
            .iter()
            .any(|c| c.uri.path().ends_with("/.editorconfig"));
        if has_editorconfig_change {
            crate::editing::editor_config::invalidate_all();
        }

        // Collect what the store holds, releasing the lock before any async
        // work. Nothing is loaded again: each document is validated as stored.
        let docs = if let Ok(store) = self.document_store.lock() {
            store.all_documents()
        } else {
            return;
        };
        for (uri, stored) in docs {
            self.validate_and_publish(uri, &stored).await;
        }
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let uri = params.text_document.uri;
        let text = params.text_document.text;
        let read_as = self.get_read_as();

        let Ok(stored) = self
            .document_store
            .lock()
            .map(|mut store| store.open(uri.clone(), text, read_as))
        else {
            return;
        };
        self.validate_and_publish(uri, &stored).await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let uri = params.text_document.uri;
        if let Some(change) = params.content_changes.into_iter().last() {
            let read_as = self.get_read_as();
            // A document the client never opened is not stored, and gets no
            // diagnostics: LSP has the client open a document before it
            // changes it.
            let stored = self
                .document_store
                .lock()
                .ok()
                .and_then(|mut store| store.change(&uri, change.text, read_as));
            if let Some(stored) = stored {
                self.validate_and_publish(uri, &stored).await;
            }
        }
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        let uri = params.text_document.uri;

        if let Ok(mut store) = self.document_store.lock() {
            store.close(&uri);
        }

        if let Ok(mut diags) = self.diagnostics.lock() {
            diags.remove(&uri);
        }

        self.client.publish_diagnostics(uri, Vec::new(), None).await;
    }

    async fn hover(&self, params: HoverParams) -> Result<Option<Hover>> {
        if !self.get_hover_enabled() {
            return Ok(None);
        }

        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };
        let Some(docs) = open.non_empty_documents() else {
            return Ok(None);
        };
        let position = position.to_internal(&open.converter);

        // Lock ordering: document_store → schema_associations → schema_cache
        let schema_url = self
            .schema_associations
            .lock()
            .ok()
            .and_then(|assoc| assoc.get(&uri).cloned());

        let schema = schema_url.and_then(|url| {
            self.schema_cache
                .lock()
                .ok()
                .and_then(|cache| cache.get(&url).cloned())
        });

        Ok(crate::hover::hover_at(docs, position, schema.as_deref())
            .map(|hover| hover.to_client(&open.converter)))
    }

    async fn completion(&self, params: CompletionParams) -> Result<Option<CompletionResponse>> {
        if !self.get_completion_enabled() {
            return Ok(None);
        }

        let uri = params.text_document_position.text_document.uri;
        let position = params.text_document_position.position;

        // Lock ordering: document_store → schema_associations → schema_cache
        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };

        // Retrieve the schema URL for this document (if any).
        let schema_url = self
            .schema_associations
            .lock()
            .ok()
            .and_then(|assoc| assoc.get(&uri).cloned());

        // Retrieve the cached schema (if any) — no lock held across await.
        let schema = schema_url.and_then(|url| {
            self.schema_cache
                .lock()
                .ok()
                .and_then(|cache| cache.get(&url).cloned())
        });

        let items = crate::completion::complete_at(
            open.documents(),
            position.to_internal(&open.converter),
            schema.as_deref(),
        );
        if items.is_empty() {
            return Ok(None);
        }

        Ok(Some(CompletionResponse::Array(
            items.to_client(&open.converter),
        )))
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };
        let Some(docs) = open.non_empty_documents() else {
            return Ok(None);
        };

        let location = crate::navigation::references::goto_definition(
            docs,
            &uri,
            position.to_internal(&open.converter),
        );
        Ok(location
            .map(|location| GotoDefinitionResponse::Scalar(location.to_client(&open.converter))))
    }

    async fn references(&self, params: ReferenceParams) -> Result<Option<Vec<Location>>> {
        let uri = params.text_document_position.text_document.uri;
        let position = params.text_document_position.position;
        let include_declaration = params.context.include_declaration;

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };
        let Some(docs) = open.non_empty_documents() else {
            return Ok(None);
        };

        let locations = crate::navigation::references::find_references(
            docs,
            &uri,
            position.to_internal(&open.converter),
            include_declaration,
        );
        if locations.is_empty() {
            return Ok(None);
        }

        Ok(Some(locations.to_client(&open.converter)))
    }

    async fn folding_range(&self, params: FoldingRangeParams) -> Result<Option<Vec<FoldingRange>>> {
        let uri = params.text_document.uri;

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };

        let mut ranges = crate::analysis::folding::folding_ranges(open.documents(), open.text());
        let limit = self.get_max_items_computed();
        ranges.truncate(limit);

        if ranges.is_empty() {
            return Ok(None);
        }

        Ok(Some(ranges.to_client(&open.converter)))
    }

    async fn document_link(&self, params: DocumentLinkParams) -> Result<Option<Vec<DocumentLink>>> {
        let uri = params.text_document.uri;

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };

        let links = crate::decorators::document_links::find_document_links(
            open.documents(),
            open.text(),
            Some(&uri),
        );
        if links.is_empty() {
            return Ok(None);
        }

        Ok(Some(links.to_client(&open.converter)))
    }

    async fn selection_range(
        &self,
        params: SelectionRangeParams,
    ) -> Result<Option<Vec<SelectionRange>>> {
        let uri = params.text_document.uri;

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };

        let internal: Vec<Position> = params
            .positions
            .iter()
            .map(|position| position.to_internal(&open.converter))
            .collect();
        let chains = crate::analysis::selection::selection_ranges(open.documents(), &internal);
        if chains.is_empty() {
            return Ok(None);
        }

        // A position without a node answers the empty range at the position
        // the client sent, which may lie inside an astral character.
        let result = chains
            .into_iter()
            .zip(&params.positions)
            .map(|(chain, &sent)| {
                chain.map_or_else(
                    || SelectionRange {
                        range: Range::new(sent, sent),
                        parent: None,
                    },
                    |chain| chain.to_client(&open.converter),
                )
            })
            .collect();
        Ok(Some(result))
    }

    async fn code_action(&self, params: CodeActionParams) -> Result<Option<CodeActionResponse>> {
        let Some(open) = self.read_document(&params.text_document.uri) else {
            return Ok(None);
        };
        let params = params.to_internal(&open.converter);
        let uri = params.text_document.uri;
        let range = params.range;
        let only = params.context.only;

        let diagnostics = self.get_diagnostics(uri.as_str()).unwrap_or_default();

        let format_options = self.format_options(&uri, &open.stored, CODE_ACTION_TAB_WIDTH);

        let mut actions = crate::editing::code_actions::code_actions(
            open.documents(),
            open.text(),
            range,
            &diagnostics,
            &uri,
            &format_options,
        );
        actions.retain(|action| {
            crate::editing::code_actions::kind_requested(only.as_deref(), action.kind.as_ref())
        });
        // A client that does not announce `disabledSupport` could show a disabled
        // action as an ordinary one, so it gets none.
        if !self
            .code_action_disabled_support
            .get()
            .copied()
            .unwrap_or(false)
        {
            actions.retain(|action| action.disabled.is_none());
        }
        if actions.is_empty() {
            return Ok(None);
        }

        Ok(Some(
            actions
                .to_client(&open.converter)
                .into_iter()
                .map(CodeAction::into)
                .collect(),
        ))
    }

    async fn code_lens(&self, params: CodeLensParams) -> Result<Option<Vec<CodeLens>>> {
        let uri = params.text_document.uri;

        // Lock ordering: schema_associations → schema_cache
        let schema_url = self
            .schema_associations
            .lock()
            .ok()
            .and_then(|assoc| assoc.get(&uri).cloned());

        let Some(url) = schema_url else {
            return Ok(None);
        };

        let schema = self
            .schema_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(&url).cloned());

        let lenses = crate::decorators::code_lens::code_lenses(&url, schema.as_deref());
        if lenses.is_empty() {
            return Ok(None);
        }

        Ok(Some(lenses))
    }

    async fn formatting(&self, params: DocumentFormattingParams) -> Result<Option<Vec<TextEdit>>> {
        let uri = params.text_document.uri;

        if !self
            .settings
            .lock()
            .ok()
            .is_none_or(|s| s.format_enable.unwrap_or(true))
        {
            return Ok(None);
        }

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };
        let text = open.text();

        // Tab settings come from LSP params (editor override); other settings from workspace.
        let Some(formatted) = self.formatted(&uri, &open, params.options.tab_size as usize) else {
            return Ok(None);
        };

        // One edit replaces the entire document; none when nothing changes.
        Ok(crate::lsp_util::full_format_edit(text, &formatted)
            .map(|edit| vec![edit.to_client(&open.converter)]))
    }

    async fn range_formatting(
        &self,
        params: DocumentRangeFormattingParams,
    ) -> Result<Option<Vec<TextEdit>>> {
        let uri = params.text_document.uri;

        if !self
            .settings
            .lock()
            .ok()
            .is_none_or(|s| s.format_enable.unwrap_or(true))
        {
            return Ok(None);
        }

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };
        let text = open.text();
        let requested = params.range.to_internal(&open.converter);

        let Some(formatted) = self.formatted(&uri, &open, params.options.tab_size as usize) else {
            return Ok(None);
        };

        // The requested lines are the start line to the end line, both
        // inclusive; the end character is not read, so a selection that ends
        // at column 0 of the next line still covers that line. A range that
        // touches the lines formatting changes gets one edit for all of them.
        Ok(crate::lsp_util::range_format_edit(
            text,
            &formatted,
            requested.start.line,
            requested.end.line,
        )
        .map(|edit| vec![edit.to_client(&open.converter)]))
    }

    async fn on_type_formatting(
        &self,
        params: DocumentOnTypeFormattingParams,
    ) -> Result<Option<Vec<TextEdit>>> {
        let uri = params.text_document_position.text_document.uri;

        if !self
            .settings
            .lock()
            .ok()
            .is_none_or(|s| s.format_enable.unwrap_or(true))
        {
            return Ok(None);
        }

        let position = params.text_document_position.position;
        let ch = &params.ch;
        let tab_size = params.options.tab_size;

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };

        let edits = crate::editing::on_type_formatting::format_on_type(
            open.documents(),
            position.to_internal(&open.converter),
            ch,
            tab_size,
        );
        if edits.is_empty() {
            return Ok(None);
        }

        Ok(Some(edits.to_client(&open.converter)))
    }

    async fn semantic_tokens_full(
        &self,
        params: SemanticTokensParams,
    ) -> Result<Option<SemanticTokensResult>> {
        let uri = params.text_document.uri;
        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };
        // The tokens are converted by their absolute positions: the client
        // counts both the start and the length in its own units, and the
        // deltas must be taken between the converted starts.
        let tokens =
            crate::analysis::semantic_tokens::absolute_tokens(open.documents(), open.text());
        if tokens.is_empty() {
            return Ok(None);
        }
        Ok(Some(SemanticTokensResult::Tokens(SemanticTokens {
            result_id: None,
            data: crate::analysis::semantic_tokens::encode_deltas(
                tokens.to_client(&open.converter),
            ),
        })))
    }

    async fn document_symbol(
        &self,
        params: DocumentSymbolParams,
    ) -> Result<Option<DocumentSymbolResponse>> {
        let uri = params.text_document.uri;

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };

        let mut symbols = crate::analysis::symbols::document_symbols(open.documents());
        let limit = self.get_max_items_computed();
        symbols.truncate(limit);

        if symbols.is_empty() {
            return Ok(None);
        }

        Ok(Some(DocumentSymbolResponse::Nested(
            symbols.to_client(&open.converter),
        )))
    }

    async fn prepare_rename(
        &self,
        params: tower_lsp::lsp_types::TextDocumentPositionParams,
    ) -> Result<Option<PrepareRenameResponse>> {
        let uri = params.text_document.uri;
        let position = params.position;

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };
        let Some(docs) = open.non_empty_documents() else {
            return Ok(None);
        };

        let range =
            crate::navigation::rename::prepare_rename(docs, position.to_internal(&open.converter));
        Ok(range.map(|range| PrepareRenameResponse::Range(range.to_client(&open.converter))))
    }

    async fn rename(&self, params: RenameParams) -> Result<Option<WorkspaceEdit>> {
        let uri = params.text_document_position.text_document.uri;
        let position = params.text_document_position.position;
        let new_name = params.new_name;

        let Some(open) = self.read_document(&uri) else {
            return Ok(None);
        };
        let Some(docs) = open.non_empty_documents() else {
            return Ok(None);
        };

        Ok(crate::navigation::rename::rename(
            docs,
            &uri,
            position.to_internal(&open.converter),
            &new_name,
        )
        .map(|edit| edit.to_client(&open.converter)))
    }

    async fn document_color(&self, params: DocumentColorParams) -> Result<Vec<ColorInformation>> {
        if !self.get_color_decorators_enabled() {
            return Ok(Vec::new());
        }

        let uri = params.text_document.uri;
        let Some(open) = self.read_document(&uri) else {
            return Ok(Vec::new());
        };

        let colors = crate::decorators::color::find_colors(open.documents(), open.text())
            .into_iter()
            .map(|m| ColorInformation {
                range: m.range,
                color: m.color,
            })
            .collect::<Vec<_>>()
            .to_client(&open.converter);

        Ok(colors)
    }

    async fn color_presentation(
        &self,
        params: ColorPresentationParams,
    ) -> Result<Vec<ColorPresentation>> {
        Ok(crate::decorators::color::color_presentations(params.color))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rlsp_yaml_parser::DEFAULT_MAX_NESTING_DEPTH;
    use rstest::rstest;
    use tower_lsp::lsp_types::{
        FormattingOptions, HoverProviderCapability, OneOf, PartialResultParams, Position, Range,
        TextDocumentIdentifier, TextDocumentSyncCapability, TextDocumentSyncKind,
        WorkDoneProgressParams,
    };

    #[test]
    fn should_advertise_full_text_document_sync() {
        let caps = Backend::capabilities();

        assert_eq!(
            caps.text_document_sync,
            Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL))
        );
    }

    #[test]
    fn should_advertise_hover_provider() {
        let caps = Backend::capabilities();

        assert_eq!(
            caps.hover_provider,
            Some(HoverProviderCapability::Simple(true))
        );
    }

    #[test]
    fn should_advertise_document_symbol_provider() {
        let caps = Backend::capabilities();

        assert!(matches!(
            caps.document_symbol_provider,
            Some(OneOf::Left(true))
        ));
    }

    #[test]
    fn should_advertise_completion_provider() {
        let caps = Backend::capabilities();

        assert!(
            caps.completion_provider.is_some(),
            "capabilities should include completion_provider"
        );
    }

    #[test]
    fn should_advertise_definition_provider() {
        let caps = Backend::capabilities();

        assert!(
            caps.definition_provider.is_some(),
            "capabilities should include definition_provider"
        );
    }

    #[test]
    fn should_advertise_references_provider() {
        let caps = Backend::capabilities();

        assert!(
            caps.references_provider.is_some(),
            "capabilities should include references_provider"
        );
    }

    #[test]
    fn should_advertise_folding_range_provider() {
        let caps = Backend::capabilities();

        assert!(
            caps.folding_range_provider.is_some(),
            "capabilities should include folding_range_provider"
        );
    }

    #[test]
    fn should_advertise_selection_range_provider() {
        let caps = Backend::capabilities();

        assert!(
            caps.selection_range_provider.is_some(),
            "capabilities should include selection_range_provider"
        );
    }

    #[test]
    fn should_advertise_rename_provider_with_prepare_support() {
        let caps = Backend::capabilities();

        assert!(
            caps.rename_provider.is_some(),
            "capabilities should include rename_provider"
        );

        if let Some(OneOf::Right(rename_opts)) = caps.rename_provider {
            assert_eq!(
                rename_opts.prepare_provider,
                Some(true),
                "rename_provider should have prepare_provider set to true"
            );
        } else {
            panic!("rename_provider should be RenameOptions with prepare_provider");
        }
    }

    #[test]
    fn should_advertise_document_link_provider() {
        let caps = Backend::capabilities();

        assert!(
            caps.document_link_provider.is_some(),
            "capabilities should include document_link_provider"
        );
    }

    // ---- Schema associations wiring ----

    #[test]
    fn get_schemas_returns_empty_by_default() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert!(backend.get_schemas().is_empty());
    }

    #[test]
    fn get_schemas_returns_the_configured_entries() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"schemas": {"https://example.com/schema.json": "*.yaml"}});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        let schemas = backend.get_schemas();
        assert_eq!(schemas.len(), 1);
        assert!(
            schemas
                .get("https://example.com/schema.json")
                .is_some_and(|patterns| patterns.matches("/docs/a.yaml"))
        );
    }

    // ---- SchemaStore catalog cache ----

    #[tokio::test]
    async fn get_or_fetch_schemastore_catalog_shares_the_cached_catalog() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"schemas": [
            {"url": "https://example.com/s.json", "fileMatch": ["*.yaml"]}
        ]});
        let cached = Arc::new(crate::schema::parse_schemastore_catalog(&json).unwrap());
        *backend.schemastore_catalog.lock().unwrap() = Some(Arc::clone(&cached));

        let first = backend.get_or_fetch_schemastore_catalog().await.unwrap();
        let second = backend.get_or_fetch_schemastore_catalog().await.unwrap();

        assert!(Arc::ptr_eq(&first, &cached));
        assert!(Arc::ptr_eq(&first, &second));
    }

    // ---- Kubernetes version setting ----

    #[test]
    fn default_kubernetes_version_is_master() {
        assert_eq!(DEFAULT_KUBERNETES_VERSION, "master");
    }

    #[test]
    fn get_kubernetes_version_returns_default_when_not_configured() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert_eq!(
            backend.get_kubernetes_version(),
            schema::KubernetesVersion::master()
        );
        assert_eq!(
            backend.get_kubernetes_version().as_str(),
            DEFAULT_KUBERNETES_VERSION
        );
    }

    #[test]
    fn get_kubernetes_version_returns_configured_value() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"kubernetesVersion": "1.29.0"});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        assert_eq!(backend.get_kubernetes_version().as_str(), "1.29.0");
    }

    #[rstest]
    #[case::garbage("bad")]
    #[case::empty("")]
    #[case::capitalised_master("Master")]
    #[case::two_groups("1.29")]
    #[case::leading_v("v1.29.0")]
    fn get_kubernetes_version_falls_back_to_master_for_invalid_value(#[case] raw: &str) {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"kubernetesVersion": raw});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        assert_eq!(
            backend.get_kubernetes_version(),
            schema::KubernetesVersion::master()
        );
    }

    #[rstest]
    #[case::absent(None)]
    #[case::master(Some("master"))]
    #[case::numeric(Some("1.29.0"))]
    fn invalid_kubernetes_version_message_is_none_for_absent_or_valid_value(
        #[case] raw: Option<&str>,
    ) {
        assert_eq!(invalid_kubernetes_version_message(raw), None);
    }

    #[rstest]
    #[case::garbage("bad")]
    #[case::empty("")]
    #[case::leading_v("v1.29.0")]
    #[case::traversal("1/../../x")]
    fn invalid_kubernetes_version_message_names_setting_value_and_fallback(#[case] raw: &str) {
        let message = invalid_kubernetes_version_message(Some(raw)).expect("invalid value warns");
        assert!(message.contains("kubernetesVersion"), "{message}");
        assert!(message.contains("falling back to \"master\""), "{message}");
        assert!(
            message.ends_with(&format!("Rejected value: {raw:?}")),
            "{message}"
        );
    }

    #[test]
    fn invalid_kubernetes_version_message_escapes_control_and_bidi_characters() {
        let raw = "1.2\n[ERROR] forged\r\u{1b}[31m\u{202e}\u{2028}\0\"";
        let message = invalid_kubernetes_version_message(Some(raw)).expect("invalid value warns");
        assert!(!message.chars().any(is_unsafe_log_char), "{message:?}");
        assert!(message.contains("kubernetesVersion"), "{message}");
    }

    #[rstest]
    #[case::long_text("x".repeat(10_000))]
    #[case::long_escaped_characters("\u{202e}".repeat(10_000))]
    #[case::long_multibyte("\u{e9}".repeat(10_000))]
    fn invalid_kubernetes_version_message_caps_a_long_value(#[case] raw: String) {
        let message = invalid_kubernetes_version_message(Some(&raw)).expect("invalid value warns");
        assert!(message.chars().count() <= MAX_SCHEMA_LOG_CHARS, "{message}");
        assert!(message.contains("falling back to \"master\""), "{message}");
        assert!(message.contains("Rejected value: \""), "{message}");
        assert!(message.contains('…'), "{message}");
    }

    // ---- Rejected settings ----

    /// The Warnings a settings update with `json` as its payload sends.
    fn warnings_for(json: &serde_json::Value) -> Vec<String> {
        settings_warnings(&SettingsRead::from_json(json).expect("an object reads"))
    }

    fn sole_warning(json: &serde_json::Value) -> String {
        let mut warnings = warnings_for(json);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        warnings.remove(0)
    }

    #[test]
    fn settings_warnings_pins_the_text_of_a_wrong_typed_field() {
        assert_eq!(
            sole_warning(&serde_json::json!({"keyOrdering": "yes"})),
            "Setting keyOrdering must be a boolean; falling back to its default. \
             Rejected value: \"yes\""
        );
    }

    #[test]
    fn settings_warnings_pins_the_text_of_a_dropped_entry() {
        assert_eq!(
            sole_warning(&serde_json::json!({"customTags": ["!a", "!b", 5]})),
            "Setting customTags, entry 2 must be a string; the entry is ignored. \
             Rejected value: 5"
        );
    }

    #[rstest]
    #[case::boolean(serde_json::json!({"hover": 1}), "must be a boolean", "1")]
    #[case::count(serde_json::json!({"formatPrintWidth": "80"}), "must be a non-negative integer", "\"80\"")]
    #[case::text(serde_json::json!({"flowStyle": true}), "must be a string", "true")]
    #[case::tags(serde_json::json!({"customTags": {}}), "must be an array of strings", "an object with 0 entries")]
    #[case::array(serde_json::json!({"hover": [1, 2, 3]}), "must be a boolean", "an array of 3 elements")]
    #[case::null_entry(serde_json::json!({"customTags": [null]}), "entry 0 must be a string", "null")]
    fn settings_warnings_name_the_expected_type_and_the_rejected_value(
        #[case] json: serde_json::Value,
        #[case] expected: &str,
        #[case] value: &str,
    ) {
        let message = sole_warning(&json);
        assert!(message.contains(expected), "{message}");
        assert!(
            message.ends_with(&format!("Rejected value: {value}")),
            "{message}"
        );
    }

    #[test]
    fn settings_warnings_distinguish_a_string_from_a_number() {
        let string = sole_warning(&serde_json::json!({"formatPrintWidth": "1"}));
        let number = sole_warning(&serde_json::json!({"keyOrdering": 1}));
        assert!(string.ends_with("\"1\""), "{string}");
        assert!(number.ends_with(": 1"), "{number}");
    }

    #[rstest]
    #[case::credentials_query_fragment("https://user:secret@example.com/s.json?token=abc#frag")]
    #[case::unparsable_with_forged_line("not a url\n[ERROR] forged")]
    #[case::very_long_key(&format!("https://example.com/{}", "a".repeat(10_000)))]
    #[case::empty_key("")]
    fn settings_warnings_show_a_schema_key_only_through_loggable_url(#[case] key: &str) {
        let message = sole_warning(&serde_json::json!({"schemas": {key: 5}}));
        assert!(message.starts_with("Setting schemas, entry "), "{message}");
        assert!(message.contains(&loggable_url(key)), "{message}");
        assert!(message.chars().count() <= MAX_SCHEMA_LOG_CHARS, "{message}");
        for secret in ["secret", "token", "frag", "forged"] {
            assert!(!message.contains(secret), "{message}");
        }
        assert!(
            message.contains("must be a glob or an array of at most 32 globs"),
            "{message}"
        );
        assert!(message.contains("the entry is ignored"), "{message}");
    }

    #[rstest]
    #[case::proxy_object(serde_json::json!({"httpProxy": {"u": "http://u:pw@proxy"}}))]
    #[case::proxy_array(serde_json::json!({"httpProxy": ["http://u:pw@proxy"]}))]
    #[case::schemas_string(serde_json::json!({"schemas": "https://u:pw@h/x"}))]
    #[case::schema_entry_array(serde_json::json!({"schemas": {"https://h/a.json": ["https://u:pw@h/x", 5]}}))]
    fn settings_warnings_never_show_the_value_of_a_url_setting(#[case] json: serde_json::Value) {
        let message = sole_warning(&json);
        assert!(!message.contains("pw"), "{message}");
        assert!(message.contains("not logged"), "{message}");
    }

    #[rstest]
    #[case::long_text(serde_json::json!({"formatPrintWidth": "x".repeat(1_000_000)}))]
    #[case::long_multibyte(serde_json::json!({"formatPrintWidth": "\u{e9}".repeat(1_000_000)}))]
    #[case::long_array(serde_json::json!({"keyOrdering": vec![0; 100_000]}))]
    fn settings_warnings_cap_a_large_rejected_value(#[case] json: serde_json::Value) {
        let message = sole_warning(&json);
        assert!(message.chars().count() <= MAX_SCHEMA_LOG_CHARS, "{message}");
        assert!(message.contains("must be a"), "{message}");
    }

    #[test]
    fn settings_warnings_cut_a_long_text_after_the_logged_prefix() {
        let message = sole_warning(&serde_json::json!({"formatPrintWidth": "x".repeat(100)}));
        assert!(
            message.ends_with(&format!("\"{}…\"", "x".repeat(MAX_LOGGED_SETTING_CHARS))),
            "{message}"
        );
    }

    #[test]
    fn settings_warnings_escape_control_and_bidi_characters() {
        let hostile = "a\nb[ERROR] forged\r\u{1b}[31m\u{202e}\u{2028}\0\u{2066}";
        for json in [
            serde_json::json!({"keyOrdering": hostile}),
            serde_json::json!({"customTags": [hostile]}),
            serde_json::json!({"schemas": {hostile: 1}}),
            serde_json::json!({hostile: 1, "hover": 1}),
        ] {
            for message in warnings_for(&json) {
                assert!(!message.chars().any(is_unsafe_log_char), "{message:?}");
            }
        }
    }

    #[test]
    fn settings_warnings_never_name_an_unknown_key() {
        let warnings = warnings_for(&serde_json::json!({"fooBar\n[ERROR]": 1, "keyOrdering": 1}));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(!warnings[0].contains("fooBar"), "{warnings:?}");
    }

    #[test]
    fn settings_warnings_are_empty_for_valid_absent_or_null_settings() {
        assert!(warnings_for(&serde_json::json!({})).is_empty());
        assert!(
            warnings_for(&serde_json::json!({"keyOrdering": null, "customTags": null})).is_empty()
        );
        assert!(warnings_for(&serde_json::json!({"keyOrdering": true, "unknown": 1})).is_empty());
    }

    #[test]
    fn settings_warnings_send_one_per_rejection_in_declaration_order() {
        let warnings = warnings_for(&serde_json::json!({
            "httpProxy": 1,
            "customTags": [1, "!a", null],
            "keyOrdering": "x",
        }));
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        for (warning, expected) in warnings.iter().zip([
            "customTags, entry 0",
            "customTags, entry 2",
            "keyOrdering",
            "httpProxy",
        ]) {
            assert!(
                warning.starts_with(&format!("Setting {expected}")),
                "{warning}"
            );
        }
    }

    #[test]
    fn settings_warnings_list_a_bounded_number_and_count_the_rest() {
        let warnings = warnings_for(&serde_json::json!({"customTags": vec![0; 10_000]}));
        assert_eq!(warnings.len(), crate::settings::MAX_LISTED_REJECTIONS + 1);
        assert_eq!(
            warnings.last().map(String::as_str),
            Some("9980 further rejected settings or entries are not listed")
        );
    }

    #[rstest]
    #[case::fractional(serde_json::json!(1.29))]
    #[case::integer(serde_json::json!(129))]
    #[case::boolean(serde_json::json!(true))]
    #[case::array(serde_json::json!(["1.29.0"]))]
    fn settings_warnings_send_one_for_a_wrong_typed_kubernetes_version(
        #[case] version: serde_json::Value,
    ) {
        let message = sole_warning(&serde_json::json!({"kubernetesVersion": version}));
        assert!(
            message.starts_with("Setting kubernetesVersion must be a string"),
            "{message}"
        );
    }

    #[test]
    fn settings_warnings_keep_the_existing_warning_for_an_invalid_kubernetes_version_string() {
        let message = sole_warning(&serde_json::json!({"kubernetesVersion": "bad"}));
        assert_eq!(
            Some(message),
            invalid_kubernetes_version_message(Some("bad"))
        );
    }

    // ---- YAML version setting ----

    #[test]
    fn file_version_is_v1_2_when_nothing_configured() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert_eq!(
            backend.get_read_as().for_file("key: value\n").yaml_version,
            YamlVersion::V1_2
        );
    }

    #[test]
    fn file_version_is_v1_1_when_setting_is_1_1() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"yamlVersion": "1.1"});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        assert_eq!(
            backend.get_read_as().for_file("key: value\n").yaml_version,
            YamlVersion::V1_1
        );
    }

    #[test]
    fn file_version_is_v1_2_when_setting_is_1_2() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"yamlVersion": "1.2"});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        assert_eq!(
            backend.get_read_as().for_file("key: value\n").yaml_version,
            YamlVersion::V1_2
        );
    }

    #[test]
    fn file_version_is_v1_1_from_modeline_overriding_v1_2_setting() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"yamlVersion": "1.2"});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        let text = "# yaml-language-server: $yamlVersion=1.1\nkey: value\n";
        assert_eq!(
            backend.get_read_as().for_file(text).yaml_version,
            YamlVersion::V1_1
        );
    }

    #[test]
    fn file_version_is_v1_2_from_modeline_overriding_v1_1_setting() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"yamlVersion": "1.1"});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        let text = "# yaml-language-server: $yamlVersion=1.2\nkey: value\n";
        assert_eq!(
            backend.get_read_as().for_file(text).yaml_version,
            YamlVersion::V1_2
        );
    }

    #[test]
    fn file_version_is_v1_2_default_when_setting_has_invalid_value() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"yamlVersion": "2.0"});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        assert_eq!(
            backend.get_read_as().for_file("key: value\n").yaml_version,
            YamlVersion::V1_2
        );
    }

    #[test]
    fn file_version_ignores_an_invalid_modeline_and_uses_the_setting() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"yamlVersion": "1.1"});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        let text = "# yaml-language-server: $yamlVersion=2.0\nkey: value\n";
        assert_eq!(
            backend.get_read_as().for_file(text).yaml_version,
            YamlVersion::V1_1
        );
    }

    // ---- Custom tags wiring ----

    #[test]
    fn get_custom_tags_returns_empty_vec_by_default() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert!(backend.get_custom_tags().is_empty());
    }

    #[test]
    fn should_advertise_code_lens_provider() {
        let caps = Backend::capabilities();
        assert!(caps.code_lens_provider.is_some());
    }

    #[test]
    fn should_advertise_on_type_formatting_provider() {
        let caps = Backend::capabilities();
        assert!(caps.document_on_type_formatting_provider.is_some());
    }

    #[test]
    fn should_advertise_semantic_tokens_provider() {
        let caps = Backend::capabilities();
        assert!(
            caps.semantic_tokens_provider.is_some(),
            "capabilities should include semantic_tokens_provider"
        );
    }

    // ---- schemaStore setting ----

    #[test]
    fn get_schema_store_enabled_returns_true_by_default() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert!(backend.get_schema_store_enabled());
    }

    #[test]
    fn get_schema_store_enabled_returns_false_when_disabled() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"schemaStore": false});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        assert!(!backend.get_schema_store_enabled());
    }

    #[test]
    fn get_schema_store_enabled_returns_true_when_explicitly_enabled() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({"schemaStore": true});
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        assert!(backend.get_schema_store_enabled());
    }

    // ---- HTTP proxy setting ----

    #[test]
    fn get_http_proxy_returns_none_by_default() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert!(backend.get_http_proxy().is_none());
    }

    #[test]
    fn get_http_proxy_returns_configured_value() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({ "httpProxy": "http://proxy.corp:8080" });
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        assert_eq!(
            backend.get_http_proxy().as_deref(),
            Some("http://proxy.corp:8080")
        );
    }

    // ---- Formatting capability ----

    #[test]
    fn should_advertise_document_formatting_provider() {
        let caps = Backend::capabilities();
        assert!(
            caps.document_formatting_provider.is_some(),
            "capabilities should include document_formatting_provider"
        );
    }

    #[test]
    fn should_advertise_document_range_formatting_provider() {
        let caps = Backend::capabilities();
        assert!(
            caps.document_range_formatting_provider.is_some(),
            "capabilities should include document_range_formatting_provider"
        );
    }

    // ---- Range formatting handler ----

    #[tokio::test]
    async fn range_formatting_returns_none_when_range_already_formatted() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let uri = Url::parse("file:///test.yaml").unwrap();
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(
                uri.clone(),
                "key: value\nother: 1\n".to_string(),
                ReadAs::at_limit(DEFAULT_MAX_NESTING_DEPTH),
            );
        }

        let params = DocumentRangeFormattingParams {
            text_document: TextDocumentIdentifier { uri },
            range: Range {
                start: Position {
                    line: 0,
                    character: 0,
                },
                end: Position {
                    line: 0,
                    character: 0,
                },
            },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..FormattingOptions::default()
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
        };

        let result = LanguageServer::range_formatting(backend, params)
            .await
            .unwrap();
        assert!(
            result.is_none(),
            "already-formatted range should return None"
        );
    }

    #[tokio::test]
    async fn range_formatting_returns_edit_scoped_to_requested_lines() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let uri = Url::parse("file:///test.yaml").unwrap();
        // Line 1 has a double-space after the colon; the formatter normalises
        // `b:  2` → `b: 2`, guaranteeing a change on exactly that line.
        let text = "a: 1\nb:  2\nc: 3\n";
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(
                uri.clone(),
                text.to_string(),
                ReadAs::at_limit(DEFAULT_MAX_NESTING_DEPTH),
            );
        }

        let params = DocumentRangeFormattingParams {
            text_document: TextDocumentIdentifier { uri },
            // Request only line 1 (b:  2).
            range: Range {
                start: Position {
                    line: 1,
                    character: 0,
                },
                end: Position {
                    line: 1,
                    character: 0,
                },
            },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..FormattingOptions::default()
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
        };

        let result = LanguageServer::range_formatting(backend, params)
            .await
            .unwrap();
        let edits = result.expect("formatter must produce an edit for `b:  2`");
        assert_eq!(edits.len(), 1);
        // The edit must cover line 1 only, not touch line 0 or line 2.
        assert_eq!(edits[0].range.start.line, 1, "edit start must be line 1");
        assert_eq!(
            edits[0].range.end.line, 2,
            "edit end must be line 2 (exclusive)"
        );
        assert!(
            edits[0].new_text.contains("b: 2"),
            "formatted line must normalise double-space: {:?}",
            edits[0].new_text
        );
    }

    // ---- Formatting handler: version-aware plumbing ----

    #[tokio::test]
    async fn formatting_handler_uses_v1_1_from_modeline() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let uri = Url::parse("file:///test.yaml").unwrap();
        // Double-space after colon forces a formatting change, ensuring the handler
        // runs and produces an edit. Modeline declares V1.1 so `"yes"` must stay quoted.
        let text = "# yaml-language-server: $yamlVersion=1.1\nvalue:  \"yes\"\n";
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(
                uri.clone(),
                text.to_string(),
                ReadAs::at_limit(DEFAULT_MAX_NESTING_DEPTH),
            );
        }

        let params = DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..FormattingOptions::default()
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
        };

        let result = LanguageServer::formatting(backend, params).await.unwrap();
        let edits = result.expect("formatter must produce an edit for double-space input");
        let new_text = edits
            .iter()
            .map(|e| e.new_text.as_str())
            .collect::<String>();
        assert!(
            new_text.contains("\"yes\""),
            "V1.1 modeline: yes must stay quoted in formatted output: {new_text:?}"
        );
    }

    // ---- Color provider capability ----

    #[test]
    fn should_advertise_color_provider() {
        let caps = Backend::capabilities();
        assert!(
            caps.color_provider.is_some(),
            "capabilities should include color_provider"
        );
    }

    // ---- colorDecorators setting ----

    #[test]
    fn get_color_decorators_enabled_returns_true_by_default() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert!(backend.get_color_decorators_enabled());
    }

    #[test]
    fn get_color_decorators_enabled_returns_false_when_disabled() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({ "colorDecorators": false });
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        assert!(!backend.get_color_decorators_enabled());
    }

    // ---- document_color handler ----

    #[tokio::test]
    async fn document_color_returns_colors_for_yaml_with_hex_values() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let uri = Url::parse("file:///test.yaml").unwrap();
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(
                uri.clone(),
                "color: '#ff0000'\n".to_string(),
                ReadAs::at_limit(DEFAULT_MAX_NESTING_DEPTH),
            );
        }

        let params = DocumentColorParams {
            text_document: TextDocumentIdentifier { uri },
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
        };

        let colors = LanguageServer::document_color(backend, params)
            .await
            .unwrap();
        assert!(!colors.is_empty(), "should detect hex color in YAML value");
    }

    #[tokio::test]
    async fn document_color_returns_empty_when_color_decorators_disabled() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();

        let json = serde_json::json!({ "colorDecorators": false });
        let new_settings: Settings = serde_json::from_value(json).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }

        let uri = Url::parse("file:///test.yaml").unwrap();
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(
                uri.clone(),
                "color: '#ff0000'\n".to_string(),
                ReadAs::at_limit(DEFAULT_MAX_NESTING_DEPTH),
            );
        }

        let params = DocumentColorParams {
            text_document: TextDocumentIdentifier { uri },
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
        };

        let colors = LanguageServer::document_color(backend, params)
            .await
            .unwrap();
        assert!(
            colors.is_empty(),
            "should return empty when color decorators are disabled"
        );
    }

    // ---- validate setting ----

    #[test]
    fn get_validate_returns_true_by_default() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert!(backend.get_validate());
    }

    #[test]
    fn get_validate_returns_false_when_disabled() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        let new_settings: Settings =
            serde_json::from_value(serde_json::json!({"validate": false})).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }
        assert!(!backend.get_validate());
    }

    #[test]
    fn get_validate_returns_true_when_explicitly_enabled() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        let new_settings: Settings =
            serde_json::from_value(serde_json::json!({"validate": true})).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }
        assert!(backend.get_validate());
    }

    // ---- hover setting ----

    #[test]
    fn get_hover_enabled_returns_true_by_default() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert!(backend.get_hover_enabled());
    }

    #[test]
    fn get_hover_enabled_returns_false_when_disabled() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        let new_settings: Settings =
            serde_json::from_value(serde_json::json!({"hover": false})).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }
        assert!(!backend.get_hover_enabled());
    }

    // ---- completion setting ----

    #[test]
    fn get_completion_enabled_returns_true_by_default() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert!(backend.get_completion_enabled());
    }

    #[test]
    fn get_completion_enabled_returns_false_when_disabled() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        let new_settings: Settings =
            serde_json::from_value(serde_json::json!({"completion": false})).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }
        assert!(!backend.get_completion_enabled());
    }

    // ---- maxItemsComputed setting ----

    #[test]
    fn get_max_items_computed_returns_5000_when_setting_absent() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        assert_eq!(backend.get_max_items_computed(), 5000);
    }

    #[test]
    fn get_max_items_computed_returns_configured_value() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        let new_settings: Settings =
            serde_json::from_value(serde_json::json!({"maxItemsComputed": 100})).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }
        assert_eq!(backend.get_max_items_computed(), 100);
    }

    #[test]
    fn get_max_items_computed_returns_5000_when_field_is_none() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        let new_settings: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }
        assert_eq!(backend.get_max_items_computed(), 5000);
    }

    #[test]
    fn get_max_items_computed_returns_zero_when_configured_to_zero() {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let backend = service.inner();
        let new_settings: Settings =
            serde_json::from_value(serde_json::json!({"maxItemsComputed": 0})).unwrap();
        if let Ok(mut s) = backend.settings.lock() {
            *s = new_settings;
        }
        assert_eq!(backend.get_max_items_computed(), 0);
    }

    // ---- maxNestingDepth setting ----

    fn backend_with_settings(json: &serde_json::Value) -> tower_lsp::LspService<Backend> {
        let (service, _) = tower_lsp::LspService::new(Backend::new);
        let settings: Settings = serde_json::from_value(json.clone()).unwrap();
        if let Ok(mut s) = service.inner().settings.lock() {
            *s = settings;
        }
        service
    }

    #[rstest]
    #[case::absent(serde_json::json!({}), DEFAULT_MAX_NESTING_DEPTH)]
    #[case::least(serde_json::json!({"maxNestingDepth": 1}), 1)]
    #[case::cap(serde_json::json!({"maxNestingDepth": 512}), 512)]
    #[case::rejected(serde_json::json!({"maxNestingDepth": 0}), DEFAULT_MAX_NESTING_DEPTH)]
    fn the_nesting_limit_is_the_configured_value_or_the_default(
        #[case] json: serde_json::Value,
        #[case] expected: usize,
    ) {
        let service = backend_with_settings(&json);

        assert_eq!(service.inner().get_read_as().max_nesting_depth, expected);
    }

    /// The limit of the options is the one the stored text was loaded with,
    /// also while the setting holds another: between a change of the setting
    /// and the reload of the open documents.
    #[rstest::rstest]
    #[case::the_setting_agrees(7, 7)]
    #[case::the_setting_was_lowered(7, 2)]
    #[case::the_setting_was_raised(2, 7)]
    fn format_options_carries_the_nesting_limit_of_the_stored_load(
        #[case] stored_limit: usize,
        #[case] setting_limit: usize,
    ) {
        let service = backend_with_settings(&serde_json::json!({"maxNestingDepth": setting_limit}));
        let uri = Url::parse("file:///test.yaml").unwrap();
        let stored = service.inner().document_store.lock().unwrap().open(
            uri.clone(),
            "a: 1\n".to_string(),
            ReadAs::at_limit(stored_limit),
        );

        let options = service.inner().format_options(&uri, &stored, 2);

        assert_eq!(options.max_nesting_depth, stored_limit);
    }

    /// The YAML version of the options is the one the stored text was loaded
    /// with: its modeline, else the setting at the time of the load, also
    /// while the setting holds another.
    #[rstest::rstest]
    #[case::the_setting_moved_to_1_1("a: yes\n", YamlVersion::V1_2, "1.1", YamlVersion::V1_2)]
    #[case::the_setting_moved_to_1_2("a: yes\n", YamlVersion::V1_1, "1.2", YamlVersion::V1_1)]
    #[case::the_modeline_of_the_text(
        "# yaml-language-server: $yamlVersion=1.1\na: yes\n",
        YamlVersion::V1_2,
        "1.2",
        YamlVersion::V1_1
    )]
    fn format_options_carries_the_yaml_version_of_the_stored_load(
        #[case] text: &str,
        #[case] loaded_under: YamlVersion,
        #[case] setting_now: &str,
        #[case] expected: YamlVersion,
    ) {
        let service = backend_with_settings(&serde_json::json!({ "yamlVersion": setting_now }));
        let uri = Url::parse("file:///test.yaml").unwrap();
        let stored = service.inner().document_store.lock().unwrap().open(
            uri.clone(),
            text.to_string(),
            ReadAs {
                max_nesting_depth: DEFAULT_MAX_NESTING_DEPTH,
                yaml_version: loaded_under,
            },
        );

        let options = service.inner().format_options(&uri, &stored, 2);

        assert_eq!(options.yaml_version, expected);
        assert_eq!(options.read_as(), stored.read_as());
    }

    #[tokio::test]
    async fn reparse_open_documents_publishes_nothing_once_the_limit_has_moved_on() {
        let service = backend_with_settings(&serde_json::json!({ "maxNestingDepth": 2 }));
        let backend = service.inner();
        let uri = Url::parse("file:///test/moved-on.yaml").unwrap();
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(
                uri.clone(),
                "a:\n  b:\n    c: 1\n".to_string(),
                ReadAs::at_limit(2),
            );
        }

        // A loop started for the limit 3 while the setting holds 2.
        backend.reparse_open_documents(ReadAs::at_limit(3)).await;

        assert_eq!(backend.get_diagnostics(uri.as_str()), None);
        let has_ast = backend
            .document_store
            .lock()
            .unwrap()
            .stored(&uri)
            .is_some_and(|stored| !stored.documents().is_empty());
        assert!(
            !has_ast,
            "the store keeps the load of the limit the setting holds"
        );
    }

    // The load is compared with the whole of what the settings say about
    // loading: a load made under another YAML version is as stale as one made
    // under another limit.
    #[rstest]
    #[case::same_version("1.2", YamlVersion::V1_2, true)]
    #[case::version_moved_on("1.1", YamlVersion::V1_2, false)]
    #[case::version_moved_back("1.2", YamlVersion::V1_1, false)]
    fn load_is_current_needs_the_yaml_version_of_the_load(
        #[case] setting: &str,
        #[case] loaded_with: YamlVersion,
        #[case] expected: bool,
    ) {
        let service = backend_with_settings(&serde_json::json!({ "yamlVersion": setting }));
        let backend = service.inner();
        let uri = Url::parse("file:///test/current-version.yaml").unwrap();
        let loaded = ReadAs {
            max_nesting_depth: DEFAULT_MAX_NESTING_DEPTH,
            yaml_version: loaded_with,
        };
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(uri.clone(), "a: yes\n".to_string(), loaded);
        }

        assert_eq!(backend.load_is_current(&uri, "a: yes\n", loaded), expected);
    }

    #[rstest]
    #[case::current(3, Some("a: 1\n"), true)]
    #[case::limit_moved_on(2, Some("a: 1\n"), false)]
    #[case::text_changed(3, Some("b: 2\n"), false)]
    #[case::document_closed(3, None, false)]
    fn load_is_current_needs_the_limit_and_the_text_of_the_load(
        #[case] setting: u64,
        #[case] stored: Option<&str>,
        #[case] expected: bool,
    ) {
        let service = backend_with_settings(&serde_json::json!({ "maxNestingDepth": setting }));
        let backend = service.inner();
        let uri = Url::parse("file:///test/current.yaml").unwrap();
        if let (Some(text), Ok(mut store)) = (stored, backend.document_store.lock()) {
            store.open(
                uri.clone(),
                text.to_string(),
                ReadAs::at_limit(DEFAULT_MAX_NESTING_DEPTH),
            );
        }

        // A load of the text "a: 1\n" at the limit 3.
        assert_eq!(
            backend.load_is_current(&uri, "a: 1\n", ReadAs::at_limit(3)),
            expected
        );
    }

    /// The key of the first entry of the first document's root mapping.
    fn first_root_key(
        documents: &[rlsp_yaml_parser::node::Document<rlsp_yaml_parser::Span>],
    ) -> Option<&str> {
        use rlsp_yaml_parser::node::Node;
        let Node::Mapping { entries, .. } = &documents.first()?.root else {
            return None;
        };
        let Node::Scalar { value, .. } = &entries.first()?.0 else {
            return None;
        };
        Some(value)
    }

    fn open_in_store(service: &tower_lsp::LspService<Backend>, uri: &Url, text: &str) {
        if let Ok(mut store) = service.inner().document_store.lock() {
            store.open(
                uri.clone(),
                text.to_string(),
                ReadAs::at_limit(DEFAULT_MAX_NESTING_DEPTH),
            );
        }
    }

    #[test]
    fn read_document_hands_out_the_text_and_the_documents_loaded_from_it() {
        let service = backend_with_settings(&serde_json::json!({}));
        let uri = Url::parse("file:///test/read.yaml").unwrap();
        open_in_store(&service, &uri, "name: value\n");

        let open = service.inner().read_document(&uri).unwrap();

        assert_eq!(open.text(), "name: value\n");
        assert_eq!(first_root_key(open.documents()), Some("name"));
    }

    #[test]
    fn read_document_shares_the_value_the_store_holds() {
        let service = backend_with_settings(&serde_json::json!({}));
        let uri = Url::parse("file:///test/read.yaml").unwrap();
        open_in_store(&service, &uri, "name: value\n");

        let open = service.inner().read_document(&uri).unwrap();

        let held = service
            .inner()
            .document_store
            .lock()
            .unwrap()
            .stored(&uri)
            .unwrap();
        assert!(Arc::ptr_eq(&open.stored, &held));
    }

    #[test]
    fn read_document_finds_nothing_for_a_document_that_is_not_open() {
        let service = backend_with_settings(&serde_json::json!({}));
        let uri = Url::parse("file:///test/never-opened.yaml").unwrap();

        assert!(service.inner().read_document(&uri).is_none());
    }

    #[test]
    fn read_document_hands_out_the_text_of_a_document_that_does_not_load() {
        let service = backend_with_settings(&serde_json::json!({}));
        let uri = Url::parse("file:///test/broken.yaml").unwrap();
        open_in_store(&service, &uri, "a: [\n");

        let open = service.inner().read_document(&uri).unwrap();

        assert_eq!(open.text(), "a: [\n");
        assert!(open.non_empty_documents().is_none());
    }

    #[test]
    fn read_document_hands_out_the_documents_of_the_latest_text() {
        let service = backend_with_settings(&serde_json::json!({}));
        let uri = Url::parse("file:///test/changed.yaml").unwrap();
        open_in_store(&service, &uri, "a: 1\n");
        if let Ok(mut store) = service.inner().document_store.lock() {
            store.change(
                &uri,
                "b: 2\n".to_string(),
                ReadAs::at_limit(DEFAULT_MAX_NESTING_DEPTH),
            );
        }

        let open = service.inner().read_document(&uri).unwrap();

        assert_eq!(open.text(), "b: 2\n");
        assert_eq!(first_root_key(open.documents()), Some("b"));
    }

    #[test]
    fn read_document_hands_out_a_converter_of_the_text() {
        let service = backend_with_settings(&serde_json::json!({}));
        let uri = Url::parse("file:///test/astral.yaml").unwrap();
        open_in_store(&service, &uri, "\u{1f600}: 1\n");

        let open = service.inner().read_document(&uri).unwrap();

        assert_eq!(
            open.converter.to_client(Position::new(0, 1)),
            Position::new(0, 2)
        );
    }

    #[test]
    fn read_document_builds_the_converter_from_the_latest_text() {
        let service = backend_with_settings(&serde_json::json!({}));
        let uri = Url::parse("file:///test/astral-changed.yaml").unwrap();
        open_in_store(&service, &uri, "\u{1f600}: 1\n");
        if let Ok(mut store) = service.inner().document_store.lock() {
            store.change(
                &uri,
                "a: 1\n".to_string(),
                ReadAs::at_limit(DEFAULT_MAX_NESTING_DEPTH),
            );
        }

        let open = service.inner().read_document(&uri).unwrap();

        assert_eq!(
            open.converter.to_client(Position::new(0, 1)),
            Position::new(0, 1)
        );
    }

    #[test]
    fn read_document_finds_nothing_when_the_store_lock_is_poisoned() {
        let service = backend_with_settings(&serde_json::json!({}));
        let uri = Url::parse("file:///test/read.yaml").unwrap();
        open_in_store(&service, &uri, "name: value\n");
        let backend = service.inner();
        std::thread::scope(|scope| {
            let poisoner = scope.spawn(|| {
                let _guard = backend.document_store.lock().unwrap();
                panic!("intentional panic to poison the store lock");
            });
            assert!(poisoner.join().is_err(), "thread should have panicked");
        });

        assert!(backend.read_document(&uri).is_none());
    }

    #[tokio::test]
    async fn reparse_open_documents_publishes_while_the_limit_is_current() {
        let service = backend_with_settings(&serde_json::json!({ "maxNestingDepth": 3 }));
        let backend = service.inner();
        let uri = Url::parse("file:///test/current.yaml").unwrap();
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(
                uri.clone(),
                "a:\n  b:\n    c: 1\n".to_string(),
                ReadAs::at_limit(2),
            );
        }

        backend.reparse_open_documents(ReadAs::at_limit(3)).await;

        assert_eq!(backend.get_diagnostics(uri.as_str()), Some(Vec::new()));
    }

    /// The codes of the diagnostics last computed for `uri`; `None` when
    /// none were computed.
    fn diagnostic_codes(backend: &Backend, uri: &Url) -> Option<Vec<String>> {
        backend.get_diagnostics(uri.as_str()).map(|diagnostics| {
            diagnostics
                .iter()
                .filter_map(|diagnostic| match &diagnostic.code {
                    Some(NumberOrString::String(code)) => Some(code.clone()),
                    Some(NumberOrString::Number(_)) | None => None,
                })
                .collect()
        })
    }

    fn owned(codes: &[&str]) -> Vec<String> {
        codes.iter().map(ToString::to_string).collect()
    }

    fn did_change_params(uri: &Url, text: &str) -> DidChangeTextDocumentParams {
        serde_json::from_value(serde_json::json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{ "text": text }]
        }))
        .unwrap()
    }

    fn did_open_params(uri: &Url, text: &str) -> DidOpenTextDocumentParams {
        serde_json::from_value(serde_json::json!({
            "textDocument": { "uri": uri, "languageId": "yaml", "version": 1, "text": text }
        }))
        .unwrap()
    }

    fn watched_files_event() -> DidChangeWatchedFilesParams {
        DidChangeWatchedFilesParams {
            changes: Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_change_of_a_document_that_was_never_opened_computes_no_diagnostics() {
        let service = backend_with_settings(&serde_json::json!({}));
        let backend = service.inner();
        let uri = Url::parse("file:///test/never-opened.yaml").unwrap();

        backend
            .did_change(did_change_params(&uri, "key: [bad"))
            .await;

        assert_eq!(backend.get_diagnostics(uri.as_str()), None);
        assert!(backend.get_document_text(uri.as_str()).is_none());
    }

    /// Three nested mappings stored with `stored_limit` while the setting
    /// holds `setting_limit`: the state between a change of the limit and the
    /// reload of the open documents. A watched-file event validates what the
    /// store holds; the reload then brings the diagnostics of the new limit.
    #[rstest]
    #[case::limit_lowered_below_the_depth(3, 2, &[], &["yamlSyntax"])]
    #[case::limit_raised_to_the_depth(2, 3, &["yamlSyntax"], &[])]
    #[tokio::test]
    async fn a_watched_file_event_during_a_pending_limit_change_validates_the_stored_load(
        #[case] stored_limit: usize,
        #[case] setting_limit: usize,
        #[case] during: &[&str],
        #[case] after_reload: &[&str],
    ) {
        let service =
            backend_with_settings(&serde_json::json!({ "maxNestingDepth": setting_limit }));
        let backend = service.inner();
        let uri = Url::parse("file:///test/pending-limit.yaml").unwrap();
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(
                uri.clone(),
                "a:\n  b:\n    c: 1\n".to_string(),
                ReadAs::at_limit(stored_limit),
            );
        }

        backend
            .did_change_watched_files(watched_files_event())
            .await;
        assert_eq!(diagnostic_codes(backend, &uri), Some(owned(during)));

        backend
            .reparse_open_documents(ReadAs::at_limit(setting_limit))
            .await;
        assert_eq!(diagnostic_codes(backend, &uri), Some(owned(after_reload)));
    }

    #[tokio::test]
    async fn open_and_change_compute_no_diagnostics_when_the_store_lock_is_poisoned() {
        let service = backend_with_settings(&serde_json::json!({}));
        let backend = service.inner();
        let uri = Url::parse("file:///test/poisoned.yaml").unwrap();
        std::thread::scope(|scope| {
            let poisoner = scope.spawn(|| {
                let _guard = backend.document_store.lock().unwrap();
                panic!("intentional panic to poison the store lock");
            });
            assert!(poisoner.join().is_err(), "thread should have panicked");
        });

        backend.did_open(did_open_params(&uri, "key: [bad")).await;
        backend
            .did_change(did_change_params(&uri, "key: [bad"))
            .await;
        backend
            .did_change_watched_files(watched_files_event())
            .await;

        assert_eq!(backend.get_diagnostics(uri.as_str()), None);
    }

    fn formatting_params(uri: &Url) -> DocumentFormattingParams {
        DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..FormattingOptions::default()
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
        }
    }

    /// The text a formatting request leaves of `text`; `None` without an edit.
    async fn formatted_text(backend: &Backend, uri: &Url, text: &str) -> Option<String> {
        let edits = LanguageServer::formatting(backend, formatting_params(uri))
            .await
            .unwrap()?;
        let [edit] = edits.as_slice() else {
            panic!("formatting answers with one edit: {edits:?}");
        };
        assert_eq!(edit.range.start, Position::new(0, 0));
        assert_eq!(edit.range.end.line as usize, text.lines().count());
        Some(edit.new_text.clone())
    }

    /// Three levels, not yet formatted: loads with a limit of 3, not with 2.
    const THREE_LEVELS_UNFORMATTED: &str = "a:\n  b:\n    c:   1\n";

    /// The formatter loads its output to put the blank lines back; an output
    /// that does not load gets none. So the blank line stays only when that
    /// load uses the limit of the stored load, not the lower one of the setting.
    #[tokio::test]
    async fn formatting_during_a_lowered_limit_formats_with_the_limit_of_the_stored_load() {
        let service = backend_with_settings(&serde_json::json!({ "maxNestingDepth": 2 }));
        let backend = service.inner();
        let uri = Url::parse("file:///test/pending-format.yaml").unwrap();
        let text = "x: 0\n\na:\n  b:\n    c:   1\n";
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(uri.clone(), text.to_string(), ReadAs::at_limit(3));
        }

        let formatted = formatted_text(backend, &uri, text).await;

        assert_eq!(formatted.as_deref(), Some("x: 0\n\na:\n  b:\n    c: 1\n"));
    }

    #[tokio::test]
    async fn formatting_during_a_raised_limit_gives_no_edit_for_a_stored_load_that_failed() {
        let service = backend_with_settings(&serde_json::json!({ "maxNestingDepth": 3 }));
        let backend = service.inner();
        let uri = Url::parse("file:///test/pending-format.yaml").unwrap();
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(
                uri.clone(),
                THREE_LEVELS_UNFORMATTED.to_string(),
                ReadAs::at_limit(2),
            );
        }

        assert_eq!(
            formatted_text(backend, &uri, THREE_LEVELS_UNFORMATTED).await,
            None
        );

        backend.reparse_open_documents(ReadAs::at_limit(3)).await;
        assert_eq!(
            formatted_text(backend, &uri, THREE_LEVELS_UNFORMATTED)
                .await
                .as_deref(),
            Some("a:\n  b:\n    c: 1\n")
        );
    }

    /// A text the events read but the loader refuses has comments and no
    /// documents. Formatting it as a text without documents would replace it
    /// with its comments.
    #[tokio::test]
    async fn formatting_leaves_a_text_alone_that_is_nested_deeper_than_the_limit() {
        let service = backend_with_settings(&serde_json::json!({ "maxNestingDepth": 2 }));
        let backend = service.inner();
        let uri = Url::parse("file:///test/too-deep.yaml").unwrap();
        let text = "# keep\na:\n  b:\n    c:   1\n";
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(uri.clone(), text.to_string(), ReadAs::at_limit(2));
        }

        assert_eq!(formatted_text(backend, &uri, text).await, None);
    }

    #[tokio::test]
    async fn formatting_that_changes_the_style_of_a_scalar_leaves_the_stored_documents_as_loaded() {
        let service = backend_with_settings(&serde_json::json!({}));
        let backend = service.inner();
        let uri = Url::parse("file:///test/indicator.yaml").unwrap();
        // The formatter prints a block scalar without content in double
        // quotes when a comment follows the document, on a copy of the stored
        // documents.
        let text = "--- |1-\n# c\n";
        let stored = backend.document_store.lock().unwrap().open(
            uri.clone(),
            text.to_string(),
            ReadAs::at_limit(DEFAULT_MAX_NESTING_DEPTH),
        );
        let stored_style = || {
            let rlsp_yaml_parser::node::Node::Scalar { style, .. } = &stored.documents()[0].root
            else {
                panic!("the root is a scalar");
            };
            *style
        };
        let style_as_loaded = stored_style();

        let first = formatted_text(backend, &uri, text).await;
        let second = formatted_text(backend, &uri, text).await;

        assert_eq!(first.as_deref(), Some("---\n\"\"\n# c\n"));
        assert_eq!(second, first);
        assert_eq!(stored_style(), style_as_loaded);
    }

    #[tokio::test]
    async fn a_code_action_checks_its_edit_with_the_limit_of_the_stored_load() {
        let service = backend_with_settings(&serde_json::json!({ "maxNestingDepth": 2 }));
        let backend = service.inner();
        let uri = Url::parse("file:///test/pending-action.yaml").unwrap();
        let text = "a:\n  b:\n    c: \"this is a long string that exceeds forty chars\"\n";
        if let Ok(mut store) = backend.document_store.lock() {
            store.open(uri.clone(), text.to_string(), ReadAs::at_limit(3));
        }
        let params: CodeActionParams = serde_json::from_value(serde_json::json!({
            "textDocument": { "uri": uri },
            "range": { "start": { "line": 2, "character": 8 }, "end": { "line": 2, "character": 8 } },
            "context": { "diagnostics": [] }
        }))
        .unwrap();

        let actions = LanguageServer::code_action(backend, params)
            .await
            .unwrap()
            .unwrap_or_default();

        // The edit puts the value three levels deep, as before. Checked with
        // the setting's limit it would not load, and the action would not be
        // offered: this client takes no disabled actions.
        let titles: Vec<&str> = actions
            .iter()
            .filter_map(|action| match action {
                tower_lsp::lsp_types::CodeActionOrCommand::CodeAction(action) => {
                    Some(action.title.as_str())
                }
                tower_lsp::lsp_types::CodeActionOrCommand::Command(_) => None,
            })
            .collect();
        assert!(
            titles.contains(&"Convert to block scalar (literal)"),
            "{titles:?}"
        );
    }

    #[test]
    fn settings_warnings_pins_the_text_of_an_out_of_range_nesting_depth() {
        assert_eq!(
            sole_warning(&serde_json::json!({"maxNestingDepth": 513})),
            "Setting maxNestingDepth must be a whole number from 1 to 512; \
             falling back to its default. Rejected value: 513"
        );
    }

    // ---- schema_failure_message ----

    fn fetch_failed(reason: &str) -> schema::SchemaError {
        schema::SchemaError::FetchFailed(reason.to_string())
    }

    #[test]
    fn schema_failure_message_names_url_and_error() {
        let message = schema_failure_message(
            "http://schema.invalid/schema.json",
            &fetch_failed("http status: 404"),
        );

        assert!(message.contains("http://schema.invalid/schema.json"));
        assert!(message.contains("Fetch failed: http status: 404"));
    }

    #[test]
    fn schema_failure_message_names_rejection_reason() {
        let error = schema::validate_and_normalize_url("http://localhost/schema.json")
            .expect_err("localhost must be rejected");

        let message = schema_failure_message("http://localhost/schema.json", &error);

        assert!(message.contains("http://localhost/schema.json"));
        assert!(message.contains("not permitted"));
    }

    #[rstest]
    #[case::parsed_budget(schema::SizeBudget::Parsed)]
    #[case::raw_budget(schema::SizeBudget::Raw)]
    fn schema_failure_message_says_the_schema_is_too_large(#[case] budget: schema::SizeBudget) {
        let message = schema_failure_message(
            "http://schema.invalid/schema.json",
            &schema::SchemaError::TooLarge(budget),
        );

        assert!(message.contains("http://schema.invalid/schema.json"));
        assert!(message.contains("too large"));
        assert!(!message.contains("size limit"));
    }

    /// The message builders that echo a schema URL, each given a URL only.
    fn failure_message(url: &str) -> String {
        schema_failure_message(url, &fetch_failed("http status: 404"))
    }

    #[rstest]
    #[case::schema_failure(failure_message)]
    #[case::validation_incomplete(validation_incomplete_message)]
    fn url_message_omits_userinfo_query_and_fragment(#[case] build: fn(&str) -> String) {
        let message = build("https://user:secret@example.com/s.json?token=abc#frag");

        assert!(message.contains("https://example.com/s.json"));
        for leaked in ["user", "secret", "token", "abc", "frag"] {
            assert!(!message.contains(leaked), "{leaked} leaked: {message}");
        }
    }

    #[rstest]
    #[case::schema_failure(failure_message)]
    #[case::validation_incomplete(validation_incomplete_message)]
    fn url_message_replaces_unparsable_url_with_placeholder(#[case] build: fn(&str) -> String) {
        let message = build("http://us er:pw@[bad");

        assert!(message.contains("<unparsable URL, 20 bytes>"));
        assert!(!message.contains("pw@"));
    }

    #[test]
    fn schema_failure_message_replaces_control_and_bidi_characters() {
        let message = schema_failure_message(
            "http://schema.invalid/s.json",
            &fetch_failed("a\nb\r\x1b[2Jc\u{85}d\u{2028}e\u{202e}f"),
        );

        assert_eq!(
            message,
            "Schema http://schema.invalid/s.json could not be applied: \
             Fetch failed: a?b??[2Jc?d?e?f"
        );
    }

    #[test]
    fn schema_failure_message_caps_url_length_on_a_character_boundary() {
        let url = format!("https://example.com/{}", "ä".repeat(300));

        let message = schema_failure_message(&url, &fetch_failed("x"));

        // Each `ä` is percent-encoded by the URL parser; the cap applies to
        // the normalised form.
        assert!(message.contains('…'), "{message}");
        assert!(message.chars().count() < 300, "{message}");
    }

    #[test]
    fn schema_failure_message_caps_total_length() {
        let message = schema_failure_message(
            "http://schema.invalid/s.json",
            &fetch_failed(&"ö".repeat(2000)),
        );

        assert_eq!(message.chars().count(), MAX_SCHEMA_LOG_CHARS + 1);
        assert!(message.ends_with('…'));
    }

    // ---- validation_incomplete_message ----

    #[test]
    fn validation_incomplete_message_names_url_and_says_incomplete() {
        let message = validation_incomplete_message("http://schema.invalid/schema.json");

        assert!(message.contains("http://schema.invalid/schema.json"));
        assert!(message.contains("incomplete"));
    }

    #[test]
    fn validation_incomplete_message_contains_no_unsafe_characters_for_hostile_urls() {
        for url in [
            "http://schema.invalid/a\nb\x1bc\u{202e}d\u{2028}e",
            "http://us er:pw@[bad\n\x1b\u{202e}",
        ] {
            let message = validation_incomplete_message(url);

            assert!(
                !message.chars().any(is_unsafe_log_char),
                "unsafe character in {message:?}"
            );
        }
    }
}
