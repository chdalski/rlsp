# Changelog


## [0.16.0] - 2026-12-28

### Bug Fixes

- Offer document keys in order of first occurrence (df4d846)
- Restore blank lines from node and comment positions (9646825)
- Keep a plain key that ends in `:` plain before its `:` (0bfb452)
- Keep the comment on the `:` line of an empty value (e99af3f)
- Resolve semver to the patched 7.8.6 in the lockfile (d3a1c42)
- Hold new releases back for 72 hours, as Dependabot does (e450c29)
- Keep YAML 1.1 timestamps quoted by asking the parser (b3563cf)
- Read a YAML 1.1 timestamp by its page's pattern (4e4f099)
- Keep a YAML 1.1 warning from failing a tried schema (ad46f5b)
- Match a quick fix to its diagnostic's exact range (e77458b)
- Report embedded content on the string that holds it (31c6127)
- Check a key under propertyNames as the mode reads it (9a82a58)

### Documentation

- Record the rules on the type of a scalar (17cca5d)
- Show both ways to pass settings in Neovim (7301cd7)

### Features

- Print one space before a comment at the end of a line (8e9e42f)
- Count the rest of the line when a group fits (e8b8762)
- Print entries without a value as Prettier does (bec780b)
- Print explicit entries and key comments as Prettier (ee8dc55)
- Keep the forms three obsolete guards rewrote (cc33217)
- Keep quotes and choose their kind as Prettier does (2b47087)
- Keep tags as written and print the directives (6de7719)
- Lay out a broken flow collection as Prettier does (73f313f)
- Print a flow-collection key without ? while it fits (88f9b2e)
- Keep the written form of a single pair in a flow sequence (f2912db)
- Print document markers as written (f6f60f8)
- Drop ? on a flow key below a blank or comment line (33163e3)
- Print ? before a single-pair key of only properties (14485fb)
- Print an explicit entry without a value as `? key` alone (1ddb6f8)
- Start an explicit entry's block value on the `:` line (1b68bcb)
- Move properties and block header below a long key (3f3dfb1)
- Keep the comment of a key before properties or a block scalar (62e9dc6)
- Keep a key that is an indicator alone plain (39ccf9e)
- Print a flow key with own properties without `?` (2872058)
- Print `---`/`...` scalars plain off the line start (b3ef660)
- Print first comment of explicit block value on `:` line (4536300)
- Read scalar values in the parser and check numbers by value (c39469d)
- Read leading-zero decimals as integers and explain string sites (f423686)
- Read each document with the schema of its version (d4485b2)
- Hint at every spelling the YAML versions read differently (84aa68b)
- Colour a plain scalar by its reading (978709f)
- Offer the quoted-boolean action by the parser's reading (9e3a870)
- Remove the setting formatRemoveDuplicateKeys (cf80be5)
- Remove quotes and tags only where YAML 1.1 and 1.2 agree (e6abf0e)
- Compare mapping keys by type and value (412b933)
- Offer fixes that remove a duplicate key's entry (88a6795)
- Explain a key only YAML 1.2 takes for a duplicate (e194987)
- Warn on a large integer key and offer to quote it (c15ffb7)
- Offer quick fixes for YAML 1.1 hints on mapping keys (fa9af39)
- Check an alias key as the node it refers to (5bfd689)
- Give no YAML 1.1 hint on a key the schema names (7fb34a1)
- Report one YAML version diagnostic per scalar (362db3e)
- Name the server and its version in initialize (3304922)

### Performance

- Validate the stored load instead of loading again (3cd9b9a)
- Share the stored load with requests instead of copying it (48f65e2)
- Format open documents from the stored load (2dad804)

### Refactoring

- Give each duplicated formatter rule one function (90164cd)
- Give the formatter's print functions the source text (c2e8bab)
- Count duplicate keys without a seeded hash set (28f7fa0)
- Define the server's loader once in parser.rs (bee9f46)
- Name two server functions after what they do (4a82aba)
- Share the scalar lookup of the YAML 1.1 quick fixes (0e050d6)
- Share the key lookup and the collision check (c8eb17e)
- Ask one lookup whether a schema names a key (620f01f)

## [0.15.1] - 2026-12-15

### Bug Fixes

- Disable "to block style" inside a flow collection (6979d66)
- Take the site of "to block style" from the AST (cd4c909)
- Keep every comment in "to block style" (7514af7)
- Keep collection tags in both style conversions (3024a17)
- End the warning of a single flow pair at the pair (faf7239)
- End a syntax diagnostic at the end of its line (67de769)
- Mark the tag in unknownTag and tagTypeMismatch (34b00db)
- Link the URL alone in a block scalar (a31c0b4)
- Give no link to a URL written with hidden escapes (6c5290a)
- Let "Convert to block scalar" keep the value (87254bc)
- Let "Convert tabs to spaces" keep content and comments (d1331f8)
- Count a byte order mark in an error's column (ce01af6)
- Name no position in the message of a load error (b86ef10)

### Features

- Keep flow collections with comments in flow style (6ae0d49)

### Performance

- Scan small collections for the selected sibling (5f4d1ed)
- Resolve each key offset once in semantic tokens (aa2948f)
- Read comment tokens from the loaded documents (1ddea49)

### Refactoring

- Share one span containment check (b091fc7)
- Share the frame of the two flow renderers (68c72fa)
- Merge the two flow-to-block converters (25e113d)
- Read "to flow style" comments from the AST (5b47648)
- Build a disabled code action in one place (2a93777)

## [0.15.0] - 2026-12-09

### Bug Fixes

- End multi-line plain spans at last content (5937894)
- End a plain scalar at a comment line (0b75337)
- Keep broken flow collections valid and their quotes (768434b)
- Emit every comment as an event (b86edbc)
- Print document-level comments from the AST (ce024d1)
- Print comments at every node position (5617720)
- Print a flow collection holding a comment as block (5b04cdf)
- Keep comments of removed duplicate keys (023a225)
- Fold only own-line comments (74371ba)
- Keep the data of a file through format_yaml (8064dfd)
- Pin that no comment is lost and fix data losses (1be1e63)
- Read a plain scalar after --- like any root (1ea032e)
- Report a % line inside a document as an error (d3f7e03)
- Let a bare - look past comment lines (dc1b539)
- Keep flow plain scalar text over lines (029f917)
- Keep every anchor and tag on its node (4497ce4)
- Read flow plain continuation lines as text (c991232)
- Drop formatter workarounds for parser misreads (5900899)
- Keep an explicit key's state in its mapping (b0747db)
- Reject a block sequence entry after a tag (354013d)
- Print collection keys with explicit entries in block form (893e823)
- Keep the loader's stack frames small (3aba3e3)
- Keep the formatter's stack frames small (a458393)
- Count embedded content toward the validation depth (f215ab6)
- Drive the server on a thread with an 8 MiB stack (0611e90)
- Override glob onto patched major 14 (e6965c5)
- Range unused-anchor diagnostics over the &name token (05b81a2)
- End multi-line quoted scalar spans at the closing quote (da7e3d8)
- Keep trailing blanks out of converted block scalars (00163eb)
- Report document colors at their place in the source (23babbd)
- Read modelines and suppressions by source lines (b3a54fc)
- Read source lines in context code actions (9bff48d)
- Replace the changed region in range formatting (15747c3)
- Match one character with ? in SchemaStore patterns (82a3c6e)
- Cut long names in validator messages at a char boundary (aaaf2c7)
- Read whole documents for unused anchors and their fix (57fb865)
- Read whole documents in the remaining validators (6def47d)
- Drop selection ranges that miss their position (2f3f178)
- Return one selection range per requested position (8c34222)
- Cover the whole key in duplicate-key diagnostics (bb75cb4)
- Never turn a comment into block-scalar content (a5b4f89)
- Read modelines and suppression comments after a BOM (212d88e)
- Escape names and defaults in the all-required snippet (6464297)
- Index unused anchors once per code-action request (018209b)
- Select the sibling that holds the position first (6ae16ca)
- Cover the source text of a URL with its document link (d49403c)
- Give every block scalar value its indicator token (4ff4c6e)
- Give every block scalar key its indicator token (562087e)
- End structural folds on the last line of their last leaf (d8b2313)
- Keep the text around a block-to-flow conversion (6b1d84e)
- Emit the events queued before an error first (b17cbd7)
- Emit a flow collection's events before its error (7c71228)
- Read only the blanks before an anchor in its quick fix (5a72d8a)
- Span a flow single pair from its key to its end (1054502)
- Keep alias expansion to the nesting depth limit (c1fa939)
- Put positions after a flow line after its break (1b5428b)
- Keep the indent of a line after its BOM (8db7cac)
- Reject a block collection on a value's line (c372663)
- Yield an empty scalar for a document without a node (2464dd6)
- Keep the empty lines after an escaped line break (5edd3c6)
- Detect block scalar indentation from first non-empty line (0be22f5)
- Reject a mapping value at its mapping's column (ac411d6)
- Answer only code actions of the requested kinds (47f31a3)
- Offer code actions only to clients that can read them (bddb9de)

### Documentation

- Name the dev container's blind spot in the canary doc (5034b71)

### Features

- Store every comment event in the AST (1b9521f)
- Take the formatter's nesting limit as an option (af15406)
- Lower the default nesting limit to 256 (259dbe3)
- Add the maxNestingDepth server setting (8e1edbc)
- Publish diagnostics and code actions in UTF-16 columns (4ce74e5)
- Read and answer request positions in UTF-16 columns (2767171)
- Answer whole-document requests in UTF-16 columns (836fe1a)
- Offer block-to-flow disabled when a comment is inside (c8a9078)
- Offer block-to-flow disabled when a block scalar is inside (29e0201)

### Refactoring

- Assemble node comments and colon with one helper (e48c355)
- Build the server's format options in one place (39082bb)
- Read the stored AST in code actions and colors (3f479ec)
- Read the three modeline keys through one reader (1436cf6)
- Match file globs over characters (4fc47b5)
- Share the anchor and alias walk of references and rename (a181581)
- Read open documents through one function (571fcca)
- Read a scalar's source text through one reader (767a92f)
- Share one fold helper and one last-line rule (9040345)

## [0.14.0] - 2026-10-29

### Bug Fixes

- Build the Zed crate on Zed's registry toolchain 1.90 (e4ba67e)
- Load remote schemas regardless of Content-Type (2eef668)
- Parse each $ref target once and share it (37ac848)
- Accept only Kubernetes names in the schema URL (20de495)
- Build the schema repository's file names, skip custom resources (eb69e88)
- Fall back to master for an invalid kubernetesVersion (2fb309b)
- Remove the msal-node and serialize-javascript advisories (f47baf1)
- Mark array items with a typed schema path segment (b8006be)
- Take sibling item keys from the cursor's sequence (3a35128)
- Place propertyNames and dependentSchemas diagnostics (200b9c9)
- Keep valid settings when one setting has a wrong type (5ad75b8)
- Give false one representation under every keyword (7a9cff2)
- Stop sending settings nested under rlsp-yaml (db90792)
- Tie the settings listener to its client's lifetime (a971ebf)

### Features

- Log why a declared schema could not be applied (ec36d70)
- Validate every composition branch within a step budget (ac66bd9)
- Log a Warning when schema validation stops early (56e45d6)
- Complete keys from every composition branch (187812b)
- Reject a schema whose parse exceeds its memory budget (be46586)
- Resolve hover schema docs through the shared resolver (1fcf15f)
- Find array items through composition branches (fc49073)
- Resolve schema keys through patternProperties and additionalProperties (6716a89)
- Resolve array items by their position (1d7b56f)
- Keep boolean false sub-schemas in their place (8ce3c16)
- Accept yaml-language-server forms for schemas (963a198)
- Match the settings schema to the server and add hover, completion, maxItemsComputed (ae88812)
- Add schema glob benchmark, expose catalog parsing (9a4c706)
- Match SchemaStore patterns by the upstream rules (dddf36f)

### Performance

- Compile SchemaStore globs once and share the catalog (cf073fb)
- Match schema globs without allocating, reject early (252d01f)

### Refactoring

- Route validation probes through one helper (4702cb8)
- Share parsed schemas through ParsedSchema (0b0d3f4)
- Carry per-parse state in a SchemaParser struct (79e8aad)
- Stop parsing definitions/$defs into the schema tree (25221c4)
- Follow schema reference nodes in every consumer (8db1cc3)
- Cache remote documents raw and parse only targets (dc62373)
- Store settings through one method (22eb5f3)
- Move schema path resolver into the schema layer (10bc9d1)
- Move the pattern compiler and cache into schema (acd644e)
- Give item path segments their index (a9e5cbd)
- Move Settings into its own settings module (85103eb)
- Build FilePatterns without the settings bounds (236ad52)
- Remove the plain glob mode (93db671)

## [0.13.1] - 2026-10-11

### Bug Fixes

- Patch brace-expansion and fast-uri npm advisories (5cd73a0)
- Patch 10 dependabot advisories via pnpm overrides (bb11c34)
- Patch js-yaml !!omap DoS via pnpm override ([#50](https://github.com/chdalski/rlsp/pull/50)) (d0f059e)
- Bump brace-expansion@5 override to patch DoS advisories (9577b30)
- Resolve overrides.test.ts type errors and CRLF bug (1d1f702)
- Raise engines.vscode to ^1.125.0 to match @types/vscode (994a9c9)
- Pin @types/vscode to engine to restore VSIX packaging (abc8675)
- Restore brace-expansion@2 override and vet guard by major (ab7809d)
- Resolve Rust 1.98.1 compiler and clippy findings (1eca8c3)
- Floor advisory overrides at patched versions and guard them (1fb6bc9)

### Documentation

- Document plugin and add marketplace catalog (e7300b8)
- Fix data-dir id in Task 2 verification steps (bc11ced)
- Document post-install session restart in README (7d836a2)
- Document plugin update mechanism (d368b7b)
- State each override-guard rationale once in the header (13e1f6e)

### Features

- Add plugin skeleton and PATH-binary LSP wiring (ba828c3)
- Auto-provision rlsp-yaml via SessionStart hook (653b91c)

### Refactoring

- Convert plugin to bring-your-own-binary (a7a937c)
- Merge duplicated guard predicates and aggregators (b7de904)
- Group guard helpers with the suites that prove them (6b7ea1a)

## [0.13.0] - 2026-06-08

### Bug Fixes

- Omit unset formatPrintWidth from LSP settings (a558adf)
- Patch tmp/qs/uuid Dependabot alerts in lockfile (b388a06)

### Documentation

- Document formatEnable setting and external formatter interop (abb664f)

### Features

- Add formatEnable setting to gate LSP formatting handlers (b61430c)
- Add .editorconfig parser module and cache (666b902)
- Integrate .editorconfig into format handlers and watcher (1478a35)
- Add formatRespectEditorconfig opt-out and docs (032e5b3)

### Refactoring

- Rename lsp_lifecycle.rs to lsp_lifecycle/main.rs (570fb7f)
- Extract shared LSP test helpers into helpers.rs (c4eadb9)
- Extract per-capability LSP test modules (3465ae3)
- Extract configuration and schema-routing test modules (07511a9)
- Extract validators_integration test module (d9f8a56)
- Extract formatting_integration test module (3ab2cdd)
- Rename corpus_invariants.rs to corpus_invariants/main.rs (d002edd)
- Extract corpus_invariants shared utilities (9ff51d1)
- Extract I1-I4 invariant test modules (13934e5)
- Extract I5, I6, I8, I9 invariant test modules (c605197)
- Extract I10 and I11 invariant test modules (3e943e8)
- Move residual unit tests from corpus_invariants main.rs to shared (1025fa4)
- Extract custom_tag and anchors validator submodules (37ac44b)
- Extract flow_style and key_ordering submodules (b7ad482)
- Extract duplicate_keys and yaml11_compat validator submodules (2fc45f2)
- Extract custom_tags_validation submodule (9b28abd)
- Extract options and scalar_render formatter submodules (db2b7c8)
- Extract dedup formatter submodule (ace5ac8)
- Extract sequence_render and mapping_render formatter submodules (683d9f3)
- Extract comment_preservation and content_tracking formatter submodules (a9c684c)
- Extract node_to_doc formatter submodule (4e08660)
- Extract context and support schema_validation submodules (c37dda0)
- Extract type_validation schema_validation submodule (8e942c3)
- Extract composition schema_validation submodule (ae453bd)
- Extract array_constraints schema_validation submodule (9afc2b2)
- Extract scalar_constraints schema_validation submodule (f6bb764)
- Extract mapping_constraints submodule from schema_validation (da28b7c)
- Finish dispatcher-only schema_validation parent (d777108)
- Strip stale numeric test markers (c194494)
- Extract formatting and support submodules from completion.rs (d2077de)
- Extract cursor_location submodule from completion.rs (6777776)
- Extract navigation submodule from completion.rs (803905d)
- Extract completion_items and completion_drivers submodules (39e8a06)
- Extract schema_completions submodule from completion.rs (d64ee4a)

## [0.12.1] - 2026-05-13

### Bug Fixes

- Pin patched fast-uri and serialize-javascript via pnpm overrides (b909efd)

### Documentation

- Document Zed extension across project docs (57171ee)
- Document Zed multi-LSP coexistence (4e0c30e)

## [0.12.0] - 2026-05-13

### Bug Fixes

- Strengthen idempotent fixture assertion to format(input) == input (f1830cf)
- Add bracket spacing to code-action flow mapping fixtures (b85330c)

### Features

- Mark error types non_exhaustive (90e5b7c)
- Map InvalidCharacter errors to distinct LSP diagnostic code (ce9f439)
- Block-to-flow handles nested collections (5dfb268)
- Extend string_to_block_scalar to sequence items (af42644)
- Add "Convert to block scalar (folded)" code action (b65a661)
- Suppress block-to-flow action under enforce-block policy (8e12e69)
- Add detail text and label-key heuristic to document symbols (6258d06)
- Support non-mapping roots and multi-doc wrappers in document symbols (c2a631e)
- Add custom tag type annotations with tagTypeMismatch diagnostic (19790bb)

## [0.11.0] - 2026-05-05

### Bug Fixes

- Clear properties from cloned scalar in string_to_block_scalar (6e3abf3)
- Preserve node properties across cursor-driven code actions (daf3d21)
- Add position fields to LoadError variants (4f4a840)

### Features

- Plumb YamlFormatOptions through code_actions dispatch (79a95fc)

### Refactoring

- Drop block_to_flow's hardcoded long-line warning (2e7f088)
- Extract shared integration-test helpers to tests/common (3098cd3)
- Resolve flow-style severity at the validator (cd95297)
- Resolve duplicate-key severity at the validator (bca67ff)

## [0.10.1] - 2026-04-27

### Bug Fixes

- Revert manual version bumps — release-plz manages versions (b96bedc)

### Performance

- Borrow constant tag URIs from resolver (3f15780)
- Box rare per-node metadata behind Option<Box<NodeMeta>> (d853605)
- Replace Span Pos pair with u32 byte offsets, add LineIndex (716771f)

## Bug Fixes

- Suppress resolver-injected tags on empty scalars (34bcc58)
- Drop use_tabs formatter option that violates YAML 1.2 §6.1 (6f5e075)

## Documentation

- Remove internal-refactor entries from feature-log (d00d48a)
- Add formatIndentSequences to configuration and feature log (90c4b1c)
- Move tab_to_spaces retrofit note to module doc comment (9c21f9b)

## Features

- Add JSON and Failsafe schema resolution variants (60c095c)
- Add formatIndentSequences setting (7f1b161)
- Add formatIndentSequences setting (fb84f02)

## Refactoring

- Migrate type-inference callsites to tag-URI comparisons (8ecdeb5)
- Remove dead type-classification functions from scalar_helpers (e8139ef)
- Hoist module-scope use/mod to header per import-placement rule (698263d)
- Hoist fn-body use statements per import-placement rule (f984301)
- Reorder sub-module use/mod headers per import-placement rule (543cd93)

## Bug Fixes

- Add complete_at corpus invariant and cap structural completions (aef054d)

## Documentation

- Document formatPreserveQuotes option (e2ad316)
- Add corpus-invariants WORKLIST and feature-log entry (1b9ffbb)
- Add feature-log entry for string_to_block_scalar AST retrofit (52b2002)
- Clarify feature-log.md is user-facing only (1feb3df)
- Move feature-log agent guidance to hidden HTML comment (9860187)

## Features

- Add preserve_quotes formatter option plumbing (b844105)
- Honor preserveQuotes in scalar emission (5a6677a)
- Add format_subtree public API to formatter (8dfe0e0)
- Rewrite flow-to-block code actions via AST + format_subtree (957c80f)
- Rewrite block_to_flow via AST + format_subtree (173f838)
- Expose anchor_loc span on AST nodes (0ca3083)
- Propagate tag_loc through AST nodes (a7870c9)
- Add AST cursor-context substrate for complete_at (1f93709)

## Performance

- Cache boundary-audit regexes with LazyLock (4b81a87)

## Refactoring

- Retrofit validate_flow_style to consume AST (9c5a6e1)
- Retire quote_flow_item and cover block_to_flow defect classes (b752319)
- Retrofit string_to_block_scalar to AST + format_subtree (370b8c4)
- Retrofit quoted_bool_to_unquoted to AST + format_subtree (c423caa)
- Retrofit yaml11_bool_actions and schema_yaml11_bool_type_actions to AST + format_subtree (5a7d793)
- Retrofit yaml11_octal_actions to AST + format_subtree (a7ab9ff)
- Retrofit delete_unused_anchor to AST + format_subtree (e2fde09)
- Retrofit validate_unused_anchors to AST-only (0848168)
- Retrofit custom-tags and key-ordering validators to AST (2733893)
- Retrofit validate_schema to AST-only position lookup (eab7e32)
- Retrofit hover_at to AST span-containment walk (d3a0d79)
- Retrofit navigation/references.rs to AST walk (947d07b)
- Retrofit rename to AST span-containment walk (1f607c5)
- Retrofit document_symbols to AST-only (5b85651)
- Retrofit selection_ranges to AST-only (c7094eb)
- Retrofit find_document_links to AST-only walk (90eecea)
- Retrofit find_colors to AST-only walk (273628c)
- Retrofit format_on_type to AST-only indentation (56c2771)
- Retrofit folding_ranges to AST + Event::Comment (82d76da)
- Retrofit semantic_tokens to AST + Event::Comment (4f71961)
- Retrofit complete_at to AST-first cursor location (011b79e)
- Consolidate test helpers into shared test_utils module (00a8e38)
- Split code_actions.rs into per-action submodules (99da38b)
- Parameterize repetitive schema_validation tests with rstest (6820481)
- Parameterize schema URL validation tests (8431d9a)

## Bug Fixes

- Rewrite while_let_loop sites and remove trailing commas (60202c2)

## Performance

- Wrap leading_comments in Option<Vec<String>> (e812232)

## Bug Fixes

- Indent block scalar content lines in formatter (0b31477)
- Preserve anchor definitions in formatter output (5309f84)
- Restrict single_quote option to values only (7390155)
- Preserve custom tags on mapping and sequence nodes (c45d048)
- Preserve leading comments in nested block mappings (168c0e3)
- Move fixture CLAUDE.md out of formatter glob path (a0e93aa)
- Preserve double-quoting for scalars with control characters (987aa89)
- Preserve quoting for whitespace-bounded and quote-starting scalars (25b1130)
- Fix anchor and tag placement on block collections (04d3fc0)
- Use key_needs_space_before_colon in flow mappings (WZ62) (c2ea92d)
- Handle multiline plain scalars and whitespace-only block lines (fe9fe80)
- Fall back to quoted for spaces-only block scalars (67d3087)
- Broaden block scalar whitespace guard for mixed space+tab lines (7df1712)
- Handle tags and quoted scalars inline after document start marker (620bdd9)
- Fix explicit key and empty key loader bugs (a8dff3b)
- Fix anchor/alias loader bugs for conformance cases (9552340)
- Eliminate all loader conformance failures (d4b6602)
- Remove formatter workaround and fix all remaining conformance failures (96c0a57)

## Documentation

- Add setting-interaction coverage guidance for fixtures (41bde3c)
- Add idempotency-only fixture convention (3b62fb8)

## Features

- Add CollectionStyle to AST mapping and sequence nodes (728d182)
- Add flow-style rendering to the formatter (20004bb)
- Add flowStyle severity and formatEnforceBlockStyle settings (73d38db)
- Expose flow-style settings in VS Code extension and docs (875e216)
- Add configurable duplicateKeys severity setting (efb3ab4)
- Add formatRemoveDuplicateKeys setting and dedup pre-pass (b6f52b1)
- Expose duplicate key settings in VS Code extension (4a24e16)
- Add block scalar indentation indicator and folded blank-line preservation (826d008)
- Add explicit key syntax support to the formatter (459f43a)
- Surface document marker flags in AST (4740d10)
- Add interacting-settings fixtures, wire bracket_spacing, and update docs (1c2e974)

## Bug Fixes

- Update dev dependencies to resolve 3 high/medium Dependabot alerts (40d4678)
- Align engines.vscode with @types/vscode ^1.115.0 (4032830)
- Update major-version dev dependencies (dcaecc7)

## Documentation

- Document YAML 1.1 compatibility diagnostics (b7357cc)

## Features

- Declare workspace extension kind and untrusted workspace capabilities (f4a5786)
- Add YAML 1.1 boolean/octal detection and compatibility diagnostics (a7a47a6)
- Add quick fixes for YAML 1.1 booleans and octals (2a0130d)
- Add schema-aware severity escalation for YAML 1.1 values (ac0716d)
- Expose yamlVersion and validate settings (15b92fa)

## Refactoring

- Parameterize schema.rs modeline extraction tests with rstest (d608e6f)
- Parameterize schema_validation.rs tests with rstest (f969e21)
- Parameterize validators.rs tests with rstest (f3b8444)
- Parameterize formatter.rs tests with rstest (77b2033)
- Parameterize completion.rs + hover.rs tests with rstest (6a918bc)
- Parameterize document_links, rename, references tests with rstest (deffa03)
- Parameterize code_actions, semantic_tokens, symbols tests with rstest (71c5c2f)
- Parameterize remaining small test modules with rstest (930cf21)
- Extract format validators into schema_validation/formats.rs (dcdd239)
- Extract association functions from schema.rs into schema/association.rs (f45b206)
- Promote clippy::panic to workspace-level deny (37e66c0)
- Replace #[allow] with #[expect(reason)] and enforce via workspace lints (b248fca)
- Extract PlainScalarKind enum and classify_plain_scalar (6569e1c)
- Group flat source files into domain-based modules (52f0ce1)
- Convert schema modules from mod.rs to named files (722405d)

## Bug Fixes

- Add binary existence check and skip test when binary present (bb1179b)
- Decode quoted block mapping keys and attach trailing comments (620720f)

## Documentation

- Retrofit AI Note across all crate READMEs and list all crates in root (0bf9706)

## Features

- Replace PEG parser with streaming implementation (cc5c9a5)

## Bug Fixes

- Upgrade lodash to fix CVE-2026-4800 and CVE-2026-2950 (1f0cb2a)
- Fix false duplicate-key diagnostics for sibling mappings (e5e5cd8)
- Suppress flow-style warnings for empty collections (f34a305)
- Preserve blank lines between mapping entries (aeed0a5)
- Strip unnecessary quotes from Representation variants (e8e5e6b)
- Fix code action conversion bugs (3737c50)
- Prevent double-quoting of already-quoted items in block-to-flow conversion (44514c1)
- Use full container spans and simplify selection range logic (4694575)
- Restore alias key duplicate detection and add edge case tests (74e2fed)

## Documentation

- Document yamlVersion setting and modeline (9fdd6fb)
- Document diagnostic suppression comments (470cc12)
- Document feature toggles and maxItemsComputed settings (199f589)

## Features

- Add integration test infrastructure (b4c3f17)
- Add integration test suite (f9fa0cc)
- Switch formatter to early_parse(false) for style preservation (022d9d2)
- Add yamlVersion setting and modeline support (67e1401)
- Version-aware quoting in formatter (b514adc)
- Add diagnostic suppression comment parser (63daa76)
- Integrate diagnostic suppression with pipeline (26fb7c7)
- Add validate, hover, and completion feature toggles (9ce8e80)
- Add maxItemsComputed setting for symbols and folding (2c45fa0)
- Add rlsp-yaml-parser dependency and migrate entry points (a4af8bc)
- Migrate symbols, hover, and completion to rlsp-yaml-parser (8b0d3d9)
- Migrate validators, schema, and schema_validation to rlsp-yaml-parser (906ce2e)
- Migrate selection.rs and formatter.rs to rlsp-yaml-parser (6dce350)
- Wire up contentSchema validation (a26559b)
- Replace raw-text comment workaround with AST-based comments (c640283)

## Refactoring

- Use fmt::Write instead of push_str+format in tests (df9b991)
- Replace text-scanning duplicate key detection with AST-based approach (600fbcf)

## Bug Fixes

- Standardize diagnostic message format (44ceffe)
- Standardize validator, parser, and schema error messages (f262004)
- Use platform-aware paths in server test assertions (774d849)

## Documentation

- Update plan progress — Task 5 complete (37500fa)
- Add VS Code extension references to project documentation (357ac25)
- Add extension CLAUDE.md with project conventions (a323470)
- Mark plan complete, generalize CLAUDE.md pnpm guidance (470028b)

## Features

- Wire remote $ref resolution into server (632f66e)

## Refactoring

- Move extension to rlsp-yaml/editors/code/ (db8ae1a)
- Rename editors/code to integrations/vscode (ed25b7c)
- Remove dead code from schema.rs (16a071a)

## Features

- Add Criterion benchmark infrastructure (78a03cd)
- Add Tier 1 hot-path benchmarks (79e74e6)
- Add Tier 2 user-perceivable latency benchmarks (279b156)
- Add Tier 3 architectural insight benchmarks (e0170ac)

## Refactoring

- Replace linear scans with pre-built key index (15e783d)

## Documentation

- Remove hardcoded test count from readme (cfb6fbb)

## Refactoring

- Replace expect/unwrap with safe alternatives and allow test lints (7092dcd)
- Fix 88 clippy violations in test code (ac8b43f)

## Documentation

- Restructure documentation into three-tier layout (ee94187)

## Bug Fixes

- Fix cargo fmt line-wrapping in content tests (2f8ebb4)

## Documentation

- Add plan for schema resolution and format validation (db14873)
- Mark schema resolution and format plan complete (db671a9)
- Add Helix and Zed editor setup to configuration (c0ddf40)
- Document minProperties/maxProperties and additionalItems in feature log (2c09807)

## Features

- Detect JSON Schema draft from $schema URI (e82de4b)
- Resolve $id / id base URI and thread through sub-schema parsing (f36c93b)
- Thread ParseContext through all sub-schema parsing for remote $ref (3d10310)
- Validate format keyword with 15 format validators (05dbcd7)
- Add IDN/IRI format validators (075e74d)
- Validate contentEncoding and contentMediaType keywords (9716140)
- Default Kubernetes schema version to master (c0b7367)
- Add minProperties/maxProperties object validation (1963542)
- Add additionalItems validation for Draft-04/07 tuple arrays (6bcfef4)

## Bug Fixes

- Harden regex compilation against ReDoS (13d62b5)

## Documentation

- Reformat feature-log and add schema/color gaps (38d8624)
- Mark all JSON Schema keywords as completed (f86a742)

## Features

- Add scalar constraint validation (42d392b)
- Add not keyword validation (baeeef8)
- Add patternProperties validation (dca6cdc)
- Add array constraint validation (24ed3c4)
- Add propertyNames validation (5712efc)
- Add dependencies/dependentRequired/dependentSchemas (352eec8)
- Add if/then/else conditional validation (6fbecf1)
- Add contains/minContains/maxContains validation (2f0e3ee)
- Add prefixItems / Draft-04 tuple validation (d5a20e8)
- Add $anchor/$dynamicRef/$dynamicAnchor resolution (693cd37)
- Add unevaluatedProperties/unevaluatedItems (a1427b7)
- Add $vocabulary parsing and check_vocabulary (5c95a0f)
- Add color provider for YAML value color detection (7c91ff9)

## Refactoring

- Simplify fits() by removing dead break-mode branches (5219f94)

## Bug Fixes

- Add connect and global timeouts to HTTP agent (968462b)
- Add rename length cap and close IPv6 SSRF gaps (c658003)
- Add README and version dep for crates.io publishing (c3d0429)

## Documentation

- Document kubernetesVersion setting and mark K8s feature complete (630e0d9)
- Document schemaStore setting and mark feature complete (6450d8e)
- Document formatting feature and settings (8663af8)
- Document range formatting support (3602630)
- Document httpProxy setting and mark proxy support complete (c1da0f7)
- Add HTTP timeout limits to Schema Fetching section (bcac04a)

## Features

- Add Kubernetes resource detection and schema URL construction (77c4298)
- Wire Kubernetes auto-detection into parse_and_publish (9232a96)
- Add SchemaStore catalog fetch, parse, and matching (34d135a)
- Integrate SchemaStore catalog as fourth schema fallback (128583f)
- Add YAML formatter AST walker (1e14890)
- Preserve YAML comments through formatting (2afd833)
- Add LSP formatting handler and settings (874ffa5)
- Add document range formatting support (579b0ca)
- Add HTTP proxy support for schema fetching (cb99e67)

## Bug Fixes

- Add connect and global timeouts to HTTP agent (968462b)
- Add rename length cap and close IPv6 SSRF gaps (c658003)

## Documentation

- Document kubernetesVersion setting and mark K8s feature complete (630e0d9)
- Document schemaStore setting and mark feature complete (6450d8e)
- Document formatting feature and settings (8663af8)
- Document range formatting support (3602630)
- Document httpProxy setting and mark proxy support complete (c1da0f7)
- Add HTTP timeout limits to Schema Fetching section (bcac04a)

## Features

- Add Kubernetes resource detection and schema URL construction (77c4298)
- Wire Kubernetes auto-detection into parse_and_publish (9232a96)
- Add SchemaStore catalog fetch, parse, and matching (34d135a)
- Integrate SchemaStore catalog as fourth schema fallback (128583f)
- Add YAML formatter AST walker (1e14890)
- Preserve YAML comments through formatting (2afd833)
- Add LSP formatting handler and settings (874ffa5)
- Add document range formatting support (579b0ca)
- Add HTTP proxy support for schema fetching (cb99e67)

## Bug Fixes

- Add connect and global timeouts to HTTP agent (968462b)
- Add rename length cap and close IPv6 SSRF gaps (c658003)

## Documentation

- Document kubernetesVersion setting and mark K8s feature complete (630e0d9)
- Document schemaStore setting and mark feature complete (6450d8e)
- Document formatting feature and settings (8663af8)
- Document range formatting support (3602630)
- Document httpProxy setting and mark proxy support complete (c1da0f7)
- Add HTTP timeout limits to Schema Fetching section (bcac04a)

## Features

- Add Kubernetes resource detection and schema URL construction (77c4298)
- Wire Kubernetes auto-detection into parse_and_publish (9232a96)
- Add SchemaStore catalog fetch, parse, and matching (34d135a)
- Integrate SchemaStore catalog as fourth schema fallback (128583f)
- Add YAML formatter AST walker (1e14890)
- Preserve YAML comments through formatting (2afd833)
- Add LSP formatting handler and settings (874ffa5)
- Add document range formatting support (579b0ca)
- Add HTTP proxy support for schema fetching (cb99e67)

## Bug Fixes

- Correct GitHub username cdalski → chdalski in all URLs (b91abd7)
