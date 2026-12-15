# BNF Conformance — §6 Structural Productions

Source: `.ai/audit/2026-04-30-phase1-bnf/reconciliation-§6.md` (41 entries)

**Verdict tally (post-fix):** Strict-conformant: 37, Stricter-than-spec: 2, Not-applicable: 0

---

### [63] s-indent(n)

BNF: `s-indent(0) ::= <empty>` / `s-indent(n+1) ::= s-space s-indent(n)`

- **Verdict:** Strict-conformant
- **Spec (§6.1):** "In YAML block styles, structure is determined by indentation. To maintain portability, tab characters must not be used in indentation."
- **Implementation:** `ch == ' '` loop in `lines.rs` counts only leading space characters for `Line::indent`; tabs are excluded from the indent count
- **Tests:** `rlsp-yaml-parser/tests/smoke/block_scalars.rs`; `rlsp-yaml-parser/tests/smoke/mappings.rs`; `lines.rs` unit tests `indent_counts_only_leading_spaces`, `leading_tab_does_not_count_toward_indent`
- **Rationale:** The §6.1 prose normatively requires that tabs MUST NOT be used in indentation. The BNF + prose together require tab rejection; the implementation is Strict-conformant, not Stricter-than-spec.

### [64] s-indent-less-than(n)

BNF: `s-indent-less-than(1) ::= <empty>` / `s-indent-less-than(n+1) ::= s-space s-indent-less-than(n) | <empty>`

- **Verdict:** Strict-conformant
- **Spec (§6.1):** "A block style construct is terminated when encountering a line which is less indented than the construct."
- **Implementation:** for block scalars in `lexer/block.rs`: `detect_block_scalar_indent()` ends its read-ahead at a non-empty line with fewer spaces than the least indentation of the scalar, and the content loops of `try_consume_literal_block_scalar()` and `collect_folded_lines()` end the scalar at a non-empty line with fewer spaces than the content indentation
- **Tests:** `tests/conformance/block_scalar_indent.rs` (`nested_keep_before_a_less_indented_key`, `text_with_fewer_spaces_than_the_first_non_empty_line_is_outside_the_scalar`)

### [65] s-indent-less-or-equal(n)

BNF: `s-indent-less-or-equal(0) ::= <empty>` / `s-indent-less-or-equal(n+1) ::= s-space s-indent-less-or-equal(n) | <empty>`

- **Verdict:** Strict-conformant
- **Spec (§6.1):** "The productions use the notation `s-indent-less-than(n)` and `s-indent-less-or-equal(n)` to express this."
- **Implementation:** `is_content_line()` in `lexer/block.rs` uses `indent >= content_indent`; block sequence and mapping parsers apply `<= n` guards for termination
- **Tests:** `rlsp-yaml-parser/tests/smoke/block_scalars.rs`

### [66] s-separate-in-line

BNF: `s-separate-in-line ::= s-white+ | <start-of-line>`

- **Verdict:** Strict-conformant
- **Spec (§6.2):** "Outside indentation and scalar content, YAML uses white space characters for separation between tokens within a line."
- **Implementation:** `trim_start_matches([' ', '\t'])` in `lexer/quoted.rs`; `find([' ', '\t'])` in `event_iter/directives.rs`. A tab after a token on its line is separation, before the `,`, `]`, `}`, `:` or `#` that follows (`["q"\t, b]`, `{"q"\t: b}`, `[x]\t: 2`): the tab checks at the start of a line in `handle_flow_collection()` (`event_iter/flow.rs`) and in `step_in_document()` (`event_iter/step.rs`) skip the rest of a physical line the parser handed back after a token (`is_next_line_synthetic()`), and `is_value_indicator_line()` and `consume_explicit_value_line()` (`event_iter/block/mapping.rs`) read such a rest through `indicator_indent_char()`, so a tab before the `:` of a flow collection key does not stop the entry. A tab at the start of a physical line stays an error ([69], §6.1)
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs`; `rlsp-yaml-parser/tests/smoke/comments.rs`; `rlsp-yaml-parser/tests/error_reporting.rs` (`a_tab_after_a_token_separates_it_from_what_follows`, `a_tab_between_tokens_acts_as_a_space`, `a_tab_that_starts_a_line_or_follows_a_block_indicator_stays_an_error`)

### [67] s-line-prefix(n,c)

BNF: `s-line-prefix(n,BLOCK-OUT) ::= s-block-line-prefix(n)` / `s-line-prefix(n,BLOCK-IN) ::= s-block-line-prefix(n)` / `s-line-prefix(n,FLOW-OUT) ::= s-flow-line-prefix(n)` / `s-line-prefix(n,FLOW-IN) ::= s-flow-line-prefix(n)`

- **Verdict:** Strict-conformant
- **Spec (§6.3):** "Inside scalar content, each line begins with a non-content line prefix. This prefix always includes the indentation."
- **Implementation:** Block context: continuation lines validated against block indent in `lexer/block.rs`. Flow context: `trim_start_matches([' ', '\t'])` in `lexer/quoted.rs`
- **Tests:** `rlsp-yaml-parser/tests/smoke/block_scalars.rs`; `rlsp-yaml-parser/tests/smoke/quoted_scalars.rs`

### [68] s-block-line-prefix(n)

BNF: `s-block-line-prefix(n) ::= s-indent(n)`

- **Verdict:** Strict-conformant
- **Spec (§6.3):** "Inside scalar content, each line begins with a non-content line prefix. This prefix always includes the indentation."
- **Implementation:** `try_consume_literal_block_scalar()` in `lexer/block.rs` validates that each non-empty content line has `indent >= content_indent`
- **Tests:** `rlsp-yaml-parser/tests/smoke/block_scalars.rs`

### [69] s-flow-line-prefix(n)

BNF: `s-flow-line-prefix(n) ::= s-indent(n) s-separate-in-line?`

- **Verdict:** Strict-conformant
- **Spec (§6.3):** "For flow scalar styles it additionally includes all leading white space, which may contain tab characters."
- **Implementation:** `enforce_flow_line_prefix()` in `lexer/quoted.rs` — checks that the first `n` bytes of a continuation line are spaces (enforcing `s-indent(n)`), then strips any additional `s-separate-in-line` whitespace. Tabs in the `s-indent(n)` portion cause a parse error.
- **Tests:** `rlsp-yaml-parser/tests/smoke/quoted_scalars.rs`; `rlsp-yaml-parser/tests/conformance/flow_line_prefix.rs`
- **Note:** Previously Lenient — `trim_start_matches([' ', '\t'])` accepted tabs in the indent portion. Fixed in commit `1ed7c94` (`fix(rlsp-yaml-parser): enforce s-indent(n) on quoted scalar continuation lines`).
- **Block context:** the `s-separate-in-line?` after the indentation of a node's line may hold tabs, so `trimmed` in `step_in_document()` (`event_iter/step.rs`) starts the tag, anchor or alias at its indicator (`-\n  \t!t a`); libfyaml rejects such a line, see `design-decisions.md`. A block entry or a mapping key after that tab is an error, since its indentation is `s-indent(n)` alone ([183], [187])

### [70] l-empty(n,c)

BNF: `l-empty(n,c) ::= ( s-line-prefix(n,c) | s-indent-less-than(n) ) b-as-line-feed`

- **Verdict:** Strict-conformant
- **Spec (§6.4):** "An empty line line consists of the non-content prefix followed by a line break."
- **Implementation:** `skip_empty_lines()` in `lexer.rs`; blank continuation lines in `lexer/quoted.rs` push literal `'\n'` into the value. `s-indent-less-than(n)` takes spaces only, so a line of spaces alone is an empty line at any indentation (`Line::holds_only_spaces()` in `lines.rs`), and a white-space line with a tab is one only after the indentation a text line needs (`s-line-prefix(n,c)`). The double-quoted and the single-quoted reader in `lexer/quoted.rs` give such a line the indentation check of a text line (`k: "a`, a tab line, `  b"` is "continuation line does not have enough indentation" at the tab line); `collect_plain_continuations()` in `lexer/plain.rs` ends the scalar before it where a text line would not continue the scalar (`k:`, `  j: a`, a tab line, `    b` is an error; libfyaml loads it, see "[70] l-empty" in `design-decisions.md`); `detect_block_scalar_indent()` in `lexer/block.rs` counts only spaces-only lines as empty, and `next_block_scalar_line()` ends a literal or folded scalar before a white-space line with a tab below its content indentation (`- |`, `  a`, a line of a space and a tab, `  b` is "unexpected indented content after a complete node" at `  b`, as in libfyaml). Between a block scalar and the next entry the parser skips such a line as a blank line, as libfyaml does, though [167] and [169] have no place for it there. The kept deviations of the readers' checks are unchanged: a single-quoted line at its parent's column, a tab-led plain line under a mapping at column 0
- **Tests:** `rlsp-yaml-parser/tests/smoke/quoted_scalars.rs`; `rlsp-yaml-parser/tests/smoke/block_scalars.rs`; `rlsp-yaml-parser/tests/conformance/flow_scalar_tab_line.rs`; `rlsp-yaml-parser/tests/conformance/block_scalar_tab_line.rs`

### [71] b-l-trimmed(n,c)

BNF: `b-l-trimmed(n,c) ::= b-non-content l-empty(n,c)+`

- **Verdict:** Strict-conformant
- **Spec (§6.5):** "If a line break is followed by an empty line, it is trimmed; the first line break is discarded and the rest are retained as content."
- **Implementation:** `collect_double_quoted_continuations()` in `lexer/quoted.rs` — blank lines accumulated in `pending_blanks`; when a non-blank line follows, N blank lines produce N literal newlines (originating break discarded, empty-line breaks retained); the continuation of a plain scalar in a flow collection does the same with `blank_lines_before` in `read_flow_collection()` (`event_iter/flow.rs`)
- **Tests:** `rlsp-yaml-parser/tests/smoke/quoted_scalars.rs`

### [72] b-as-space

BNF: `b-as-space ::= b-break`

- **Verdict:** Strict-conformant
- **Spec (§6.5):** "Otherwise (the following line is not empty), the line break is converted to a single space (x20)."
- **Implementation:** `owned.push(' ')` in `lexer/quoted.rs` when `pending_blanks == 0` and `line_continuation` is false; same for single-quoted continuation folds; a flow plain scalar continuation with no blank line before it pushes the space in `read_flow_collection()` (`event_iter/flow.rs`)
- **Tests:** `rlsp-yaml-parser/tests/smoke/quoted_scalars.rs`

### [73] b-l-folded(n,c)

BNF: `b-l-folded(n,c) ::= b-l-trimmed(n,c) | b-as-space`

- **Verdict:** Strict-conformant
- **Spec (§6.5):** "A folded non-empty line may end with either of the above line breaks."
- **Implementation:** `collect_double_quoted_continuations()` in `lexer/quoted.rs` — `pending_blanks` counter selects between `b-l-trimmed` (N>0) and `b-as-space` (N==0) on each fold boundary; same logic for single-quoted scalars
- **Tests:** `rlsp-yaml-parser/tests/smoke/quoted_scalars.rs`

### [74] s-flow-folded(n)

BNF: `s-flow-folded(n) ::= s-separate-in-line? b-l-folded(n,FLOW-IN) s-flow-line-prefix(n)`

- **Verdict:** Strict-conformant
- **Spec (§6.5):** "Folding in flow styles provides more relaxed semantics. Once all such spaces have been discarded, all line breaks are folded without exception."
- **Implementation:** `try_consume_single_quoted()` / `try_consume_double_quoted()` in `lexer/quoted.rs` — trailing whitespace trimmed from each partial line before fold; leading whitespace trimmed from each continuation line; fold space or newline inserted between. The continuation of a plain scalar in a flow collection folds in `read_flow_collection()` (`event_iter/flow.rs`): one line break to a space, n blank lines (`blank_lines_before`) to n line feeds, leading whitespace of the continuation line skipped by the whitespace loop, trailing whitespace excluded by `scan_plain_line_flow()`
- **Tests:** `rlsp-yaml-parser/tests/smoke/quoted_scalars.rs`; flow plain scalars: `rlsp-yaml-parser/tests/smoke/flow_collections.rs` (`a_flow_plain_scalar_folds_blank_lines_to_line_feeds`, `a_flow_plain_scalar_over_blank_lines_equals_libfyaml`)

### [75] c-nb-comment-text

BNF: `c-nb-comment-text ::= c-comment nb-char*`

- **Verdict:** Strict-conformant
- **Spec (§6.6):** "An explicit comment is marked by a `#` indicator. Comments must be separated from other tokens by white space characters."
- **Implementation:** `try_consume_comment()` in `lexer/comment.rs` for a comment on its own line, and `comment_in_suffix()` in the same file for a comment after a node or indicator. `comment_in_suffix()` is the one reader of such a comment: the plain scalar first line and continuation lines (`lexer/plain.rs`), a quoted scalar's tail (`take_block_quoted_tail()` in `event_iter/base.rs`), a block scalar header (`keep_header_comment()` in `lexer/block.rs`), the rest of the line after `-` (`consume_sequence_dash()`), `?`, `:` and a key's `:` (`consume_mapping_entry()`, `consume_explicit_value_line()` in `event_iter/block/mapping.rs`), after an anchor or tag property (the standalone-property branches in `event_iter/step.rs`), a scalar on the `---` line (read by `try_consume_plain_scalar()` as on any line), the `---` and `...` lines, a directive line (`consume_preamble_between_docs()` in `event_iter/directives.rs`) and a flow collection line (`event_iter/flow.rs`). The text is everything after `#`; every site rejects a character that is no `nb-char` ([27]) with `InvalidCharacter` at the character — one outside c-printable, or the byte order mark U+FEFF (`find_non_nb_char()` in `chars.rs`) — NUL with its own message, and a body longer than `MAX_COMMENT_LEN` with a syntax error
- **Tests:** `rlsp-yaml-parser/tests/smoke/comments.rs` (Group H: one event per position, in source order, with its span); `rlsp-yaml-parser/tests/conformance/comment_events.rs` (every `#` that starts a comment in the yaml-test-suite is a `Comment` event); `comment.rs` unit tests `happy_path_text` and the `suffix_*` tests; `rlsp-yaml-parser/tests/error_reporting.rs` `invalid_character_in_a_comment_is_one_error_at_its_position` and `comment_over_the_length_limit_is_an_error_at_every_position`; `rlsp-yaml-parser/tests/conformance/bom_in_text.rs` (a byte order mark in a comment)
- **Deviation from libfyaml:** libfyaml accepts non-printable characters, a byte order mark, and over-long comments; see `design-decisions.md`

### [76] b-comment

BNF: `b-comment ::= b-non-content | <end-of-input>`

- **Verdict:** Strict-conformant
- **Spec (§6.6):** "To ensure JSON compatibility, YAML processors must allow for the omission of the final comment line break of the input stream."
- **Implementation:** `lexer/comment.rs` — consumed line content returned up to but not including the terminator; end-of-input handled by `LineBuffer` returning `BreakType::Eof`
- **Tests:** `rlsp-yaml-parser/tests/smoke/comments.rs`

### [77] s-b-comment

BNF: `s-b-comment ::= ( s-separate-in-line c-nb-comment-text? )? b-comment`

- **Verdict:** Strict-conformant
- **Spec (§6.6):** "Comments must be separated from other tokens by white space characters."
- **Implementation:** `comment_in_suffix()` in `lexer/comment.rs` — the `#` of a comment after a node or indicator must open the suffix or follow a space or tab; see [75] for the sites that call it. `try_consume_plain_scalar()` stores the comment after a scalar on the `---` line, as it does for any plain scalar, so the `Comment` event follows the scalar's event; `take_block_quoted_tail()` in `event_iter/base.rs` rejects a `#` that directly follows the closing quote of a quoted scalar; `parse_block_header()` in `lexer/block.rs` rejects a `#` that directly follows a block scalar indicator; `parse_yaml_directive()` in `event_iter/directives.rs` — trailing content after YAML version checked for empty or `#` prefix
- **Tests:** `rlsp-yaml-parser/tests/smoke/comments.rs`; `rlsp-yaml-parser/tests/smoke/directives.rs`
- **Rationale:** Audit B initially flagged a lenient case in the reader of a scalar on the `---` line (since replaced by the general plain scalar reader), but investigation showed the plain-scanner's behavior — treating `#` without preceding whitespace as part of the scalar — is correct per spec. The `hash_without_preceding_space_is_content` test confirms this.

### [78] l-comment

BNF: `l-comment ::= s-separate-in-line c-nb-comment-text? b-comment`

- **Verdict:** Strict-conformant
- **Spec (§6.6):** "Outside scalar content, comments may appear on a line of their own, independent of the indentation level. Note that outside scalar content, a line containing only white space characters is taken to be a comment line."
- **Implementation:** `lexer/comment.rs` — `trim_start_matches([' ', '\t'])` followed by `starts_with('#')`; `is_blank_not_comment()` in `lexer.rs` distinguishes blank-but-not-comment lines from comment lines
- **Tests:** `rlsp-yaml-parser/tests/smoke/comments.rs`

### [79] s-l-comments

BNF: `s-l-comments ::= ( s-b-comment | <start-of-line> ) l-comment*`

- **Verdict:** Strict-conformant
- **Spec (§6.6):** "In most cases, when a line may end with a comment, YAML allows it to be followed by additional comment lines. The only exception is a comment ending a block scalar header."
- **Implementation:** `consume_preamble_between_docs()` in `event_iter/directives.rs` — loops consuming blank and comment lines; `skip_and_collect_comments_in_doc()` does the same inside a document; block scalar header explicitly stops at the comment on its header line (enforced in `lexer/block.rs`)
- **Tests:** `rlsp-yaml-parser/tests/smoke/comments.rs`

### [80] s-separate(n,c)

BNF: `s-separate(n,BLOCK-OUT) ::= s-separate-lines(n)` / `s-separate(n,BLOCK-IN) ::= s-separate-lines(n)` / `s-separate(n,FLOW-OUT) ::= s-separate-lines(n)` / `s-separate(n,FLOW-IN) ::= s-separate-lines(n)` / `s-separate(n,BLOCK-KEY) ::= s-separate-in-line` / `s-separate(n,FLOW-KEY) ::= s-separate-in-line`

- **Verdict:** Strict-conformant
- **Spec (§6.7):** "Implicit keys are restricted to a single line. In all other cases, YAML allows tokens to be separated by multi-line (possibly empty) comments."
- **Implementation:** Block context: `skip_and_collect_comments_in_doc()` in `event_iter/directives.rs` — multi-line comment separation. Flow/key context: single-line whitespace separation in `event_iter/flow.rs`
- **Tests:** `rlsp-yaml-parser/tests/smoke/comments.rs`; `rlsp-yaml-parser/tests/smoke/flow_collections.rs`

### [81] s-separate-lines(n)

BNF: `s-separate-lines(n) ::= ( s-l-comments s-flow-line-prefix(n) ) | s-separate-in-line`

- **Verdict:** Strict-conformant
- **Spec (§6.7):** "Note that structures following multi-line comment separation must be properly indented, even though there is no such restriction on the separation comment lines themselves."
- **Implementation:** `consume_preamble_between_docs()` in `event_iter/directives.rs` — comment-then-indent path; inline whitespace path for single-line separation in `lexer.rs`
- **Tests:** `rlsp-yaml-parser/tests/smoke/comments.rs`

### [82] l-directive

BNF: `l-directive ::= c-directive ( ns-yaml-directive | ns-tag-directive | ns-reserved-directive ) s-l-comments`

- **Verdict:** Strict-conformant
- **Spec (§6.8):** "Directives are instructions to the YAML processor. There is no way to define private directives. Directives are a presentation detail and must not be used to convey content information."
- **Implementation:** `parse_directive()` in `event_iter/directives.rs` — dispatches on directive name; `is_directive_line()` in `lexer.rs`; a directive is valid only before `---` or after `...`, so a `%` that starts a line inside a document is a syntax error (`try_consume_scalar()` in `event_iter/base.rs`, see `design-decisions.md`; libfyaml skips the line with a warning); the `s-l-comments` part: `consume_preamble_between_docs()` reads the comment on the directive line with `comment_in_suffix()` and queues it as an `Event::Comment`, for `%YAML`, `%TAG` and reserved directives alike; the white space before the line break ([77] `s-b-comment`, [66] `s-white`: spaces and tabs) belongs to the directive line with or without a comment, so `%YAML 1.2 ` with a space or tab at its end loads — the parameter checks test the parameters and skip the white space around them
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs`; `rlsp-yaml-parser/tests/smoke/comments.rs` (cases `yaml_directive`, `tag_directive`, `reserved_directive`); `rlsp-yaml-parser/tests/conformance/yaml_directive.rs` (white space at the end of the line); `rlsp-yaml-parser/tests/smoke/scalars.rs` (`percent_at_the_start_of_a_line_in_a_document_is_an_error`, `percent_error_points_at_the_percent`)

### [83] ns-reserved-directive

BNF: `ns-reserved-directive ::= ns-directive-name ( s-separate-in-line ns-directive-parameter )*`

- **Verdict:** Strict-conformant
- **Spec (§6.8):** "A YAML processor should ignore unknown directives with an appropriate warning."
- **Implementation:** Unknown directive names silently increment `directive_count` and return `Ok(())` in `event_iter/directives.rs` — no warning emitted (spec says "should", not "must")
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs`
- **Rationale:** Audit A's concern about body-shape validation of unknown directives is captured at [1] c-printable (non-printable-in-body); [83]'s "ignore" behavior is spec-permitted for unknown directives.

### [84] ns-directive-name

BNF: `ns-directive-name ::= ns-char+`

- **Verdict:** Strict-conformant
- **Spec (§6.8):** "Each directive is specified on a separate non-indented line starting with the `%` indicator, followed by the directive name."
- **Implementation:** `parse_directive()` in `event_iter/directives.rs` — `find([' ', '\t'])` extracts the name, and the function checks each of its characters against `is_ns_char`
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs`
- **Note:** Previously Lenient — directive name was extracted by whitespace split without per-character validation. Fixed in commit `51cdfdd` (`fix(rlsp-yaml-parser): validate directive names and parameters against ns-char`).

### [85] ns-directive-parameter

BNF: `ns-directive-parameter ::= ns-char+`

- **Verdict:** Strict-conformant
- **Spec (§6.8):** "Each directive is specified on a separate non-indented line starting with the `%` indicator, followed by the directive name and a list of parameters."
- **Implementation:** each directive checks the characters of its parameters against `is_ns_char`, in `event_iter/directives.rs`: `parse_yaml_directive()` for `%YAML` (the parameters are the text before a comment, split at spaces and tabs), `parse_tag_directive()` for `%TAG`, and `parse_directive()` for a reserved directive
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs`; `rlsp-yaml-parser/tests/conformance/yaml_directive.rs`
- **Note:** Previously Lenient — same root cause as [84]. Fixed in commit `51cdfdd`.

### [86] ns-yaml-directive

BNF: `ns-yaml-directive ::= "YAML" s-separate-in-line ns-yaml-version`

- **Verdict:** Stricter-than-spec
- **Spec (§6.8.1):** "A version 1.2 YAML processor must accept documents with an explicit `%YAML 1.2` directive, as well as documents lacking a `YAML` directive."
- **Implementation:** `parse_yaml_directive()` in `event_iter/directives.rs` — `if major != 1` rejects both `major == 0` and `major >= 2`
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs`
- **Rationale:** Defensive rejection of `major == 0` (no defined YAML 0.x exists). The spec only mandates rejection of higher major versions; rejecting `major == 0` is conservatism beyond spec.

### [87] ns-yaml-version

BNF: `ns-yaml-version ::= ns-dec-digit+ '.' ns-dec-digit+`

- **Verdict:** Stricter-than-spec
- **Spec (§6.8.1):** "A version 1.2 YAML processor must also accept documents with an explicit `%YAML 1.1` directive."
- **Implementation:** `parse_yaml_directive()` in `event_iter/directives.rs` — `parse::<u8>()` limits major and minor to [0, 255]; `%YAML 1.300` would fail the minor-version parse
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs`
- **Rationale:** The BNF `ns-dec-digit+` admits any number of decimal digits. The `u8` parse is a pragmatic limit — no realistic YAML version exceeds 255 — but is technically stricter than the BNF.

### [88] ns-tag-directive

BNF: `ns-tag-directive ::= "TAG" s-separate-in-line c-tag-handle s-separate-in-line ns-tag-prefix`

- **Verdict:** Strict-conformant
- **Spec (§6.8.2):** "The `TAG` directive establishes a tag shorthand notation for specifying node tags."
- **Implementation:** `parse_tag_directive()` in `event_iter/directives.rs` — splits on whitespace for handle and prefix, validates handle via `is_valid_tag_handle()`, stores in `directive_scope.tag_handles`
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs`; `rlsp-yaml-parser/tests/smoke/tags.rs`

### [89] c-tag-handle

BNF: `c-tag-handle ::= c-named-tag-handle | c-secondary-tag-handle | c-primary-tag-handle`

- **Verdict:** Strict-conformant
- **Spec (§6.8.2.1):** "The tag handle exactly matches the prefix of the affected tag shorthand. There are three tag handle variants."
- **Implementation:** `is_valid_tag_handle()` in `event_iter/properties.rs` — recognises `!`, `!!`, and `!word-chars!` forms
- **Tests:** `rlsp-yaml-parser/tests/smoke/tags.rs`; `properties.rs` unit tests `is_valid_tag_handle_*`

### [90] c-primary-tag-handle

BNF: `c-primary-tag-handle ::= '!'`

- **Verdict:** Strict-conformant
- **Spec (§6.8.2.1):** "The primary tag handle is a single `!` character."
- **Implementation:** `"!" => true` branch in `is_valid_tag_handle()` in `event_iter/properties.rs`
- **Tests:** `properties.rs` unit test `is_valid_tag_handle_primary`

### [91] c-secondary-tag-handle

BNF: `c-secondary-tag-handle ::= "!!"`

- **Verdict:** Strict-conformant
- **Spec (§6.8.2.1):** "The secondary tag handle is written as `!!`."
- **Implementation:** `"!!" => true` branch in `is_valid_tag_handle()` in `event_iter/properties.rs`; `resolve_tag()` in `event_iter/directive_scope.rs` expands `!!suffix` using default prefix `"tag:yaml.org,2002:"`
- **Tests:** `properties.rs` unit test `is_valid_tag_handle_secondary`

### [92] c-named-tag-handle

BNF: `c-named-tag-handle ::= c-tag ns-word-char+ c-tag`

- **Verdict:** Strict-conformant
- **Spec (§6.8.2.1):** "A named tag handle surrounds a non-empty name with `!` characters. A handle name must not be used in a tag shorthand unless an explicit `TAG` directive has associated some prefix with it."
- **Implementation:** `is_valid_tag_handle()` in `event_iter/properties.rs` — inner word validated with `.is_ascii_alphanumeric() || c == '-'`; underscore in handle names is rejected
- **Tests:** `properties.rs` unit tests `is_valid_tag_handle_named_with_hyphen`, `is_valid_tag_handle_rejects_named_with_underscore`; `directives.rs` Group N integration tests

### [93] ns-tag-prefix

BNF: `ns-tag-prefix ::= c-ns-local-tag-prefix | ns-global-tag-prefix`

- **Verdict:** Strict-conformant
- **Spec (§6.8.2.2):** "There are two tag prefix variants."
- **Implementation:** `validate_tag_prefix()` in `event_iter/directives.rs` — dispatches on leading byte to select local vs global form, validates all bytes against `is_ns_uri_char_single()` or `%HH` percent-encoded sequences
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs` Group P (P-1 through P-10)
- **Note:** Previously Lenient — prefix validation rejected only ASCII control chars and DEL, not the full `ns-uri-char` constraints. Fixed in commit `4a6d2ee` (`fix(rlsp-yaml-parser): validate tag prefix against ns-uri-char and reject empty shorthand suffix`).

### [94] c-ns-local-tag-prefix

BNF: `c-ns-local-tag-prefix ::= c-tag ns-uri-char*`

- **Verdict:** Strict-conformant
- **Spec (§6.8.2.2):** "If the prefix begins with a `!` character, shorthands using the handle are expanded to a local tag."
- **Implementation:** `validate_tag_prefix()` in `event_iter/directives.rs` — accepts `!` as the leading c-tag byte, then validates all subsequent bytes as `ns-uri-char` or `%HH`
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs` P-3 (`tag_prefix_local_starting_with_bang_is_accepted`)
- **Note:** Previously Lenient — same root cause as [93]. Fixed in commit `4a6d2ee`.

### [95] ns-global-tag-prefix

BNF: `ns-global-tag-prefix ::= ns-tag-char ns-uri-char*`

- **Verdict:** Strict-conformant
- **Spec (§6.8.2.2):** "If the prefix begins with a character other than `!`, it must be a valid URI prefix, and should contain at least the scheme."
- **Implementation:** `validate_tag_prefix()` in `event_iter/directives.rs` — requires `is_ns_tag_char_single()` on the first byte for global prefixes, then validates remaining bytes as `ns-uri-char` or `%HH`
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs` P-1, P-2, P-4, P-5, P-9, P-10
- **Note:** Previously Lenient — same root cause as [93]. Fixed in commit `4a6d2ee`.

### [96] c-ns-properties(n,c)

BNF: `c-ns-properties(n,c) ::= ( c-ns-tag-property ( s-separate(n,c) c-ns-anchor-property )? ) | ( c-ns-anchor-property ( s-separate(n,c) c-ns-tag-property )? )`

- **Verdict:** Strict-conformant
- **Spec (§6.9):** "Each node may have two optional properties, anchor and tag, in addition to its content. Either or both may be omitted."
- **Implementation:** `pending_tag` and `pending_anchor` fields in `event_iter/` accumulate both properties in either order; both emitted before the node event. A property that the next property displaced (`a: &y !!str`) waits in the `pending_collection_*` fields; every node takes its properties through `take_node_meta()` in `event_iter/base.rs`, which takes the pending and the displaced ones and empties both, so no property outlives its node (empty nodes use `emit_empty_scalar()`; in `a: &y` followed by `&k : v` the standalone `&y` goes to the empty value of `a` and the inline `&k` to the empty key of the next entry). A node has at most one anchor: the anchor arm of `step_in_document()` (`event_iter/step.rs`) reports a second anchor line for a node that already has one, also when the first stands in the `pending_collection_*` slot (`a: &a !t` followed by `  &b zz`); only a second line that is a key (`is_implicit_key_line()` in `event_iter/line_mapping.rs`: `&zz` followed by `&a4 !!str k: v` or `&w [y]: v`, `&a4 !!map` followed by `&a5 !!str key5: value4`) has properties of its own, and a line that holds only properties, a plain scalar, a flow collection, an alias or a block scalar header (`&zz` followed by `&a4 !!map`, `&a4 !!str x`, `&q1 [y]`, `&q1 {y: z}`, `&q1 *al`, `&q1 |`) is the node of the older anchor too. A node has at most one tag: the tag arm reports a second tag line for a node whose tag is pending or sits in the `pending_collection_tag` slot (`a: !t &a` followed by `  !zz`, `---`, `!t &a`, `!zz`), unless the second line is a key, whose tag is the key's (`!t &a` followed by `!zz [y]: v`). The properties above such a key line (standalone, or displaced into the slots by the key's own property) belong to the block mapping the key opens, through `take_block_mapping_meta()` in `event_iter/base.rs`, for a plain key and for a flow-collection key that has properties of its own alike (`&p1` followed by `!q1 [y]: v` is a mapping `&p1` with the key `!q1 [y]`); above a flow-collection key without properties of its own (`&a` followed by `[a]: b`) they stay on the key, which is open on `.ai/backlog.md`. `emit_root_properties_as_empty_scalar()` in `event_iter/base.rs` gives the properties still pending at `---` and `...` to an empty root node of the document they end (`&x` above `---` is that document's root), so they never carry into the next document. In a flow collection, the comma and the closing `]` or `}` do the same for properties that stand where a node would (`[ !!str ]`, `{ k: &a }`, `{ !t , b: 1 }`) in `event_iter/flow.rs`, and `close_seq_spaces_sequence()` in `event_iter/block/mapping.rs` does it for the last item of a sequence that sits at the column of its key (`k:\n- !!str\nb: 1`) A comment after a property that has no node on its line (`a: &x # c`, `!t # c`) is queued by the standalone-property branches of the tag and anchor arms of `step_in_document()` (`event_iter/step.rs`) with `queue_suffix_comment()`. A property is separated from what follows it ([161]: `s-separate` before the content): `separates_property()` in `event_iter/properties.rs` holds when the line ends or a space or a tab follows, and inside a flow collection also before `,`, `]` or `}`, which end an empty node. The anchor and the tag branch of `step_in_document()` (`event_iter/step.rs`) and of the flow parser (`event_iter/flow.rs`) and `glued_property_end()` (`event_iter/line_mapping.rs`, for an anchor on the `---` line) all use it: `&a[x]` is the error "anchor must be separated from node content by whitespace", `!t"x"` and `!foo<bar val` the error "tag must be separated from node content by whitespace", both at the first character after the property (in a flow collection still at the property); `[!<x>]` is an empty node with the tag `x`
- **Tests:** `rlsp-yaml-parser/tests/smoke/tags.rs`; `rlsp-yaml-parser/tests/smoke/anchors_and_aliases.rs`; `rlsp-yaml-parser/tests/conformance/property_separation.rs`; `rlsp-yaml-parser/tests/error_reporting.rs` (Group H); `rlsp-yaml-parser/tests/conformance/libfyaml_events.rs` (two anchors or two tags on one node, against `fy-tool` 0.9.6)

### [97] c-ns-tag-property

BNF: `c-ns-tag-property ::= c-verbatim-tag | c-ns-shorthand-tag | c-non-specific-tag`

- **Verdict:** Strict-conformant
- **Spec (§6.9.1):** "The tag property identifies the type of the native data structure presented by the node."
- **Implementation:** `scan_tag()` in `event_iter/properties.rs` — dispatches on character after `!`: `<` → verbatim, `!` → secondary/primary shorthand, tag-chars → named/secondary shorthand, empty/non-tag → non-specific
- **Tests:** `rlsp-yaml-parser/tests/smoke/tags.rs`

### [98] c-verbatim-tag

BNF: `c-verbatim-tag ::= "!<" ns-uri-char+ '>'`

- **Verdict:** Strict-conformant
- **Spec (§6.9.1):** "A tag may be written verbatim by surrounding it with the `<` and `>` characters. A verbatim tag must either begin with a `!` (a local tag) or be a valid URI (a global tag)."
- **Implementation:** `scan_tag()` in `event_iter/properties.rs` — `strip_prefix('<')` branch validates URI body byte-by-byte against `is_ns_uri_char_single()` and `%HH` sequences; empty URI rejected; verbatim tag admissibility (local or valid global URI) enforced
- **Tests:** `rlsp-yaml-parser/tests/smoke/tags.rs`; `properties.rs` unit tests `scan_tag_verbatim_*`

### [99] c-ns-shorthand-tag

BNF: `c-ns-shorthand-tag ::= c-tag-handle ns-tag-char+`

- **Verdict:** Strict-conformant
- **Spec (§6.9.1):** "A tag shorthand consists of a valid tag handle followed by a non-empty suffix."
- **Implementation:** `scan_tag()` in `event_iter/properties.rs` — primary `!!suffix` branch rejects `suffix_bytes == 0`; named `!handle!suffix` branch rejects `named_handle_suffix_bytes == 0`; both return error `"shorthand tag requires a non-empty suffix"`
- **Tests:** `rlsp-yaml-parser/tests/smoke/directives.rs` P-6, P-7, P-8; `rlsp-yaml-parser/tests/smoke/tags.rs` `primary_handle_empty_suffix_returns_error`; `properties.rs` unit tests `scan_tag_secondary_handle_no_suffix`, `scan_tag_named_handle_with_empty_suffix`
- **Note:** Previously Lenient — `!!` alone and `!handle!` (without suffix) were accepted. Fixed in commit `4a6d2ee`.

### [100] c-non-specific-tag

BNF: `c-non-specific-tag ::= '!'`

- **Verdict:** Strict-conformant
- **Spec (§6.9.1):** "If a node has no tag property, it is assigned a non-specific tag that needs to be resolved to a specific one."
- **Implementation:** `scan_tag()` in `event_iter/properties.rs` — when `scan_tag_suffix` returns 0 and content does not start with `<` or `!`, the tag is the bare `!` one-byte slice. The loader resolves it by kind in `apply_schema_to_node()` (`loader.rs`): a scalar to `!!str`, a collection to `!!seq` or `!!map`; the node keeps `tag_loc`, the one-byte span of the `!`, which tells it from a resolver-injected tag
- **Tests:** `rlsp-yaml-parser/tests/smoke/tags.rs`; `properties.rs` unit tests `scan_tag_non_specific_*`; `rlsp-yaml-parser/tests/loader.rs` (`non_specific_tag_on_a_collection_keeps_its_span_and_resolves_by_kind`)

### [101] c-ns-anchor-property

BNF: `c-ns-anchor-property ::= c-anchor ns-anchor-name`

- **Verdict:** Strict-conformant
- **Spec (§6.9.2):** "An anchor is denoted by the `&` indicator. It marks a node for future reference."
- **Implementation:** `scan_anchor_name()` in `event_iter/properties.rs` — called after `&` indicator; scans `ns-anchor-char` characters until whitespace, flow indicator, or end
- **Tests:** `rlsp-yaml-parser/tests/smoke/anchors_and_aliases.rs`

### [102] ns-anchor-char

BNF: `ns-anchor-char ::= ns-char - c-flow-indicator`

- **Verdict:** Strict-conformant
- **Spec (§6.9.2):** "Anchor names must not contain the `[`, `]`, `{`, `}` and `,` characters."
- **Implementation:** `is_ns_anchor_char()` in `chars.rs` — `ns-char` range excluding `c-flow-indicator` characters
- **Tests:** `chars.rs` unit tests `ns_anchor_char_accepts`, `ns_anchor_char_rejects_flow_indicators`, `ns_anchor_char_rejects`

### [103] ns-anchor-name

BNF: `ns-anchor-name ::= ns-anchor-char+`

- **Verdict:** Strict-conformant
- **Spec (§6.9.2):** "An anchored node need not be referenced by any alias nodes; in particular, it is valid for all nodes to be anchored."
- **Implementation:** `scan_anchor_name()` in `event_iter/properties.rs` — `.take_while(|&(_, ch)| is_ns_anchor_char(ch))` scans one or more `ns-anchor-char`; empty result → error
- **Tests:** `rlsp-yaml-parser/tests/smoke/anchors_and_aliases.rs`; `properties.rs` unit tests `scan_anchor_name_*`
