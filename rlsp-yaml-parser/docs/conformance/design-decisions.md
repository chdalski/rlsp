# Design Decisions and Stricter-than-Spec Rationales

This file documents all Stricter-than-spec entries across Phase 1 (BNF) and Phase 2
(prose), and user design decisions confirmed post-Phase-2, the YAML 1.1 schema and the
loader option by which a `%YAML` directive chooses the schema. It also holds the §7
BNF-trace analysis cross-reference and the "should is non-mandatory" precedent.

---

## Stricter-than-spec Entries

### Phase 1: [59] / [60] / [61] — Trojan Source mitigation via hex numeric escapes

**Productions:** `ns-esc-8-bit` / `ns-esc-16-bit` / `ns-esc-32-bit`

**Spec behavior:** the BNF for `\x`, `\u`, `\U` escapes specifies only the hex-digit
count; it places no restriction on the decoded codepoint beyond it being a valid Unicode
scalar value.

**Parser behavior:** stricter. After decoding the hex digits, `decode_escape()` in
`src/chars.rs` rejects the decoded character if it falls outside `is_c_printable()` or
is a bidirectional control character (U+202A–U+202E, U+2066–U+2069, U+200F, U+061C).
Named escapes (`\0`, `\a`, `\n`, etc.) are exempt — only hex numeric escapes face this
check.

**Rationale:** Trojan Source attacks (CVE-2021-42574) exploit bidirectional control
characters to make malicious code appear visually innocuous. A YAML document read by an
LSP server may contain user-supplied strings that are then embedded in generated source
code or diagnostics. Rejecting bidi-control characters via numeric escapes at parse time
prevents that class of injection at the protocol boundary. The exemption for named
escapes follows the principle that explicit intent (`\n` = newline, `\0` = null) is less
ambiguous than opaque codepoints produced via `\u202E`.

**User decision (Phase 1):** keep as-is.

**Enforcement site:** `decode_escape()` in `src/chars.rs` — `is_c_printable()` predicate.

---

### Phase 1: [86] — Major-version-0 rejection

**Production:** `ns-yaml-directive`

**Spec behavior:** a 1.2 YAML processor must reject directives with a major version
higher than 1. The spec places no requirement on `major == 0`.

**Parser behavior:** stricter. `parse_yaml_directive()` in `src/event_iter/directives.rs`
checks `if major != 1` — this rejects both `major == 0` and `major >= 2`.

**Behavioral refinement (Phase 2):** only `major == 0` is blocked beyond what the spec
requires. `%YAML 1.0` is accepted — the check gates on `major != 1`, so minor = 0 is
not independently rejected. `%YAML 1.300` is rejected via the u8 digit overflow check
([87]), not this gate.

**Rationale:** no defined YAML 0.x version exists; accepting `%YAML 0.5` would be
meaningless at best and misleading at worst. The defensive rejection costs nothing —
there is no valid document that needs it.

**User decision (Phase 1):** keep as-is.

**Enforcement site:** `parse_yaml_directive()` in `src/event_iter/directives.rs`.

---

### Phase 1: [87] — Minor-version u8 digit overflow

**Production:** `ns-yaml-version`

**Spec behavior:** the BNF `ns-dec-digit+` admits any number of decimal digits for the
major and minor version components.

**Parser behavior:** stricter. `parse_yaml_directive()` uses `parse::<u8>()` for both
major and minor; values outside [0, 255] produce a parse error. `%YAML 1.300` is
rejected.

**Rationale:** no realistic YAML version exceeds 255 for either component. The `u8`
parse is a pragmatic limit that avoids unbounded version-number inputs. The cost is
negligible: no real YAML document uses a minor version above 255.

**User decision (Phase 1):** keep as-is.

**Enforcement site:** `parse::<u8>()` calls in `parse_yaml_directive()` in
`src/event_iter/directives.rs`.

---

### Phase 2: S3 — `MAX_DIRECTIVES_PER_DOC = 64`

**Spec behavior:** YAML 1.2.2 §6.8 has no per-document directive count limit. The spec
allows an arbitrary number of `%TAG` and `%YAML` directives before a document marker.

**Parser behavior:** stricter. `src/event_iter/directives.rs` hard-rejects when
`directive_count >= MAX_DIRECTIVES_PER_DOC` (64). The 65th directive in a single
document produces a parse error regardless of its type.

**Rationale:** DoS protection. A pathological document with thousands of `%TAG` directives
would force the parser to allocate and track an unbounded number of handle-to-prefix
mappings. The 64-entry limit bounds the per-document allocation at the parser level,
before the loader sees the events. 64 directives covers every realistic use case (a
document needing more than a handful of `%TAG` declarations is rare in practice).

**User decision (2026-05-05):** keep as-is. The DoS protection rationale is accepted;
the limit is not configurable via `LoaderOptions`.

**Enforcement site:** `src/event_iter/directives.rs` — `directive_count >= MAX_DIRECTIVES_PER_DOC`.

Constant definition: `src/limits.rs` — `pub const MAX_DIRECTIVES_PER_DOC: usize = 64`.

---

### Phase 2: S4 — Core schema leading-zero decimal rejection (ended)

**Spec behavior:** YAML 1.2.2 §10.3 Core schema int regex: `[-+]? [0-9]+`. The regex
permits leading zeros: `007`, `01`, `0123` all match and resolve to `!!int`.

**Parser behavior:** as the spec says. `CoreInt::of()` in `src/schema.rs`, the
definition behind `is_core_int()`, matches a decimal with leading zeros, and
`scalar_value()` gives its decimal value: `0644` is the integer 644.

**History:** the parser was stricter and resolved a leading-zero decimal to `!!str`,
for two reasons: a YAML 1.1 producer may have meant `007` as an octal number, and a
language server could hint at that from the string type. The user kept the departure on
2026-05-05.

**User decision (2026-12-20):** the departure ends. The server reads the spelling from
the node's text and needs no string type to hint at octal intent, and it explains the
spelling where the YAML versions or the schema disagree ("The Type of a Scalar" in
`rlsp-yaml/AGENTS.md`).

---

## Deviations from libfyaml

### [75] c-nb-comment-text — non-printable characters and length in comments

**Productions:** `c-nb-comment-text` ([75]: `"#" nb-char*`), `nb-char`, `c-printable` ([1]).

**libfyaml behavior** (`fy-tool --testsuite`, 0.9.6 and 1.0.0-rc2): accepts C0 controls, DEL,
C1 controls
and U+FFFE in a comment body at every position (`# \x01`, `a: v # \x01`, `a: "q" # \x01`,
`k: # \x01`, `- # \x01`, `a: | # \x01`, `--- # \x01`, `... # \x01`, `%YAML 1.2 # \x01`,
`[a, # \x01`), and accepts a comment of any length (5000 bytes). It rejects NUL, at the
stream level, before it reaches the scanner.
libfyaml 1.0.0-rc2 also accepts a byte order mark in a comment body (`# c\uFEFFd`,
`k: v # c\uFEFFd`).

**Parser behavior:** rejects every character outside `c-printable`, and the byte order
mark U+FEFF ([27] `nb-char` excludes it), in a comment body at
every position that reads a comment, NUL included (`InvalidCharacter`), and rejects a
comment body longer than `MAX_COMMENT_LEN` bytes (a syntax error at the `#`) at every
position. The spec allows only `nb-char` in a comment, and `nb-char` is `c-printable`
minus the line breaks and the byte order mark, so libfyaml is the wrong side on the
character set. The length limit is not in the spec; it is the parser's guard against
unbounded input, which the comment on its own line and the comment after a plain scalar in
a mapping value already had in part. A comment that the formatter moves to its own line
must still parse, so one rule holds for all positions: after a node or indicator (a quoted
scalar, `k:`, `-`, `?`, `:`, an anchor or tag, a block scalar header, the last line of a
multi-line plain scalar, a scalar on the `---` line, a flow collection line), after
`---` and `...`, and after a directive.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"non-printable", "c-printable", "control character", and "printable comment"): no issue
about non-printable characters in comments. The one hit for "non-printable" is about
anchor names.

**User decision (2026-10-30):** keep as-is. The parser stays strict per [75]; libfyaml
differs. The comment plan (`2026-10-30-formatter-keeps-every-comment`) extended the same
rule and one length limit to every position that reads a comment.

**Enforcement site:** `Lexer::comment_in_suffix()` and `Lexer::try_consume_comment()` in
`src/lexer/comment.rs`.

---

### [129], [130] ns-plain-safe(flow) — a `:` before a character that is no `ns-char`

**Productions:** `ns-plain-safe-in` ([129]: `ns-char - c-flow-indicator`), `ns-plain-char(c)`
([130]: `c-mapping-value` only before `ns-plain-safe(c)`), `ns-char` ([34]).

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): reads a `:` before a control
byte, DEL, a C1 control other than U+0085, or the byte order mark as content of a flow
plain scalar: `[a:\x01b]`, `[a:\uFEFFb]`, `[a:\x7Fb]`, `[a:\u0080b]` load a scalar
`a:` plus that character plus `b`, and `{a:\x01b: 1}` loads the key `a:\x01b`.

**Parser behavior:** rejects them. A flow plain scalar ends before such a `:`, and the flow
collection reports the `:` as an invalid character (`invalid character ':' inside flow
collection`, at the `:`). The spec allows a `:` inside a plain scalar only before an
`ns-plain-safe(c)` character, and control bytes, DEL, C1 controls other than U+0085 and the
byte order mark are no `ns-char` ([34], [1]), so libfyaml is the wrong side on the
character set.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"plain scalar colon flow", "control character plain scalar", and "c-printable"): no issue
about this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `ns_plain_safe_flow()` and `scan_plain_line_flow()` in
`src/lexer/plain.rs`.

---

### [147] c-ns-flow-map-separate-value — a value glued to the `:` of a plain or alias key

**Productions:** `c-ns-flow-map-separate-value(n,c)` ([147]: after the `:`, a separation
before the node, or an empty node), reached from `ns-flow-map-yaml-key-entry` ([145]) and
`ns-flow-pair-yaml-key-entry` ([152]) for a key that is an `ns-flow-yaml-node` ([159]: an
alias, plain content, or properties alone). Only a JSON-like key ([157], [160]) takes
`c-ns-flow-map-adjacent-value` ([148], [149], [153]).

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): loads `[a:[b]]`, `{a:[b]}`,
`x: [a:[b]]`, `x: [*a :b]`, and `{*a :b}` as a pair of the key and the glued value.

**Parser behavior:** rejects them. After a plain scalar or an alias, a `:` is a value
indicator only before a blank, a tab, a line end, `,`, `]`, or `}`. A `:` before `[` or
`{` is reported as `invalid character ':' inside flow collection`; `:b` after an alias
starts a plain scalar, which lacks its comma (`missing comma in flow sequence`, `missing
comma in flow mapping`). After the `:` of a plain key the value would be empty ([147]),
and the node that follows lacks the `,` that [138] and [141] require.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"adjacent value", "JSON-like key", "flow mapping colon", and "alias key flow"): no issue
about this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `json_like_node_before()` and `pair_key_takes_adjacent_value()` in
`src/event_iter/flow.rs`.

---

### [154], [155], [193] — an implicit key of more than 1024 characters

**Productions:** `ns-s-implicit-yaml-key(c)` ([154]) and `c-s-implicit-json-key(c)` ([155]),
both "At most 1024 characters altogether"; §7.4.3: "the `:` indicator must appear at most
1024 Unicode characters beyond the start of the key".

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): loads `[<1100 characters>: v]`
and a pair whose key is a flow sequence of 1200 characters. It also loads a block mapping
whose implicit key has 1100 characters, which [193] limits in the same way (§8.2.2).

**Parser behavior:** rejects them at the first character of the key (`implicit flow key
exceeds 1024 Unicode characters`; for the block key, the message of the block mapping).
The entries of a flow mapping ([145], [148]) carry no limit in the specification, and both
parsers load `{<1100 characters>: v}`.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"1024", "implicit key length", "simple key", and "key too long"): no issue about this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** the `:` branch of `read_flow_collection()` in
`src/event_iter/flow.rs`; `consume_mapping_entry()` in `src/event_iter/block/mapping.rs` for
the block key.

---

### [69] s-flow-line-prefix — a tab between the indentation and a property or alias

**Productions:** `s-flow-line-prefix(n)` ([69]: `s-indent(n) s-separate-in-line?`),
`s-separate-in-line` ([66]: `s-white+ | <start-of-line>`), `c-ns-properties` ([96]),
`c-ns-alias-node` ([104]).

**libfyaml behavior** (`fy-tool --testsuite`, 0.9.6 and 1.0.0-rc2): rejects a property or
alias on its own
line when white space with a tab follows the indentation spaces (`-\n  \t!t a`,
`k:\n  \t&a x`, `-\n  \t*a`) with "plain scalar cannot start with '!'" (`'&'`, `'*'`). The
same tab after the dash (`- \t!t a`) is accepted.

**Parser behavior:** accepts. The line prefix of a node is the indentation spaces and then
optional white space, tabs included, so the tag, anchor or alias starts at its indicator
and the tab is separation. Before the fix the tab stayed in the line content the property
scanners started from: the tag read as `"\t!t"` and the anchor as `"&a"`, which no output
form can repeat. A tab as the first character of the line stays an error (§6.1: tabs are
not indentation), except before a flow collection delimiter.

**User decision:** keep accepting it; the specification decides, not libfyaml. [69] allows
white space after the indentation, and [66] counts a tab as white space.

**Enforcement site:** `trimmed` in `EventIter::step_in_document()` in
`src/event_iter/step.rs`, which the tag, anchor and alias branches read.

---

### [82] l-directive — a `%` line inside a document

**Productions:** `c-directive` in `c-indicator` ([22]), `l-directive` ([82]),
`ns-plain-first` ([126]), `l-directive-document` ([209]), `l-yaml-stream` ([211]).

**libfyaml behavior** (`fy-tool --testsuite`, 0.9.6 and 1.0.0-rc2): warns
"Unsupported directive" and skips
a `%` line wherever it starts a line inside a document: below the marker (`---` then `%a`,
with or without a node after it), below a tag (`---`, `!t`, `%a`), below a key (`a:` then
`%b`), after a mapping entry (`a: 1` then `%b`), after a marker-line scalar and comment
(`--- x # c` then `%y`), below a marker comment (`--- # c` then `%a`), and before a second
document (`---`, `%a`, `---`, `x`). The line is gone from the events, with no error.

**Parser behavior:** a syntax error at the `%`. A directive is valid only before `---`
([209], and [211] after a `...`), and `%` is an indicator ([22]) that no plain scalar starts
with ([126]), so a `%` that starts a line inside a document is neither a directive nor a
node. Skipping it would delete its text when the formatter rewrites the file. `%` stays
content where a scalar holds it: a continuation line of a plain scalar (`--- x` then `%y`
is the scalar `x %y`, as in libfyaml), a line of a block or quoted scalar (`--- |` then
`%a`), and the directive lines above `---` or after `...` are unchanged. `--- x # c` then
`%y` is an error as well: the comment ends the scalar, so the `%y` line starts a node
(libfyaml skips it).

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"directive", "unsupported directive", "percent line", and "%TAG inside document"): no issue
about a directive line inside a document. The open issue 511 reports that an unknown
directive is dropped without a token, so it needs no `---` after it.

**Decision:** an error, not libfyaml's warning and skip; recorded in the approved plan
`2026-11-01-parser-keeps-the-data`.

**Enforcement site:** `is_reserved_plain_start()` in `src/lexer/plain.rs`, called by
`try_consume_scalar()` in `src/event_iter/base.rs`; the dispatcher's last branch in
`src/event_iter/step.rs` reports any other unclaimed line as an error.

---

### [1] c-printable — a non-printable character in a plain scalar

**Productions:** `c-printable` ([1]), `nb-char` ([27]), `ns-char` ([34]), `ns-plain-first` ([126]),
`ns-plain-char` ([130]).

**libfyaml behavior** (`fy-tool --testsuite`, 0.9.6 and 1.0.0-rc2): accepts C0 controls
(except NUL), DEL,
C1 controls and the byte order mark as text of a plain scalar, at the start of a line and
inside it: `\x07zz` and `key: val\x07ue` give the scalar with the character in it, as do the
indented forms (`  \x07zz`, `---` then `  \x07zz`, `a:` then `  \x7fzz`, `  \uFEFFzz`). It
rejects NUL, at the stream level.

**Parser behavior:** an error for every character outside `c-printable`, and for the byte
order mark ([27], [34]), in a plain scalar that is not an implicit key, wherever it stands,
NUL included. U+FEFF is inside `c-printable`, but `nb-char` and `ns-char` exclude it, so a
plain scalar cannot hold it. The spec admits no such character in a scalar, so libfyaml is the wrong side on the character set,
the same as for comments (see the [75] entry). The column-0 and mid-scalar forms already
behaved this way. The indented forms (`  \x07zz`, `a:` then `  \x7fzz`, `---` then
` \t\uFEFFzz`) used to be consumed without an event or an error, so the text vanished from a
formatted file; they now report "invalid character U+XXXX in document" at the character.
An implicit key (`\x07b: 2`, `a:` then `  \x07b: 2`, `- \0b: 1`) still takes the character
into the key without an error, as before; its text is kept, so nothing is lost, but it is
not yet checked against [1]. That gap is open (see the user decision below). `- \0b: 1`
differs from libfyaml too, which rejects NUL while the parser loads it.

The byte order mark is an error in every text that takes `nb-char` ([27]) or `ns-char`
([34]): in a plain scalar on its first line and on a continuation line
(`a: b`, then `  c\uFEFFd`), in a line of a literal or folded block scalar ([171]
`l-nb-literal-text`, [175] `s-nb-folded-text`: `k: |`, then `  a\uFEFFb`), and in a comment
([75], see its entry). libfyaml 1.0.0-rc2 loads all of them with the mark in the value, or
in the comment it drops. A quoted scalar takes `nb-json` ([2]) and keeps the mark in both
parsers.

The same reading makes libfyaml differ on a BOM before the `---` of the next document
([211] `l-yaml-stream`: a `c-byte-order-mark` and an `l-explicit-document` may follow a
document without a `...`). The parser ends the open document there: `a`, then a BOM before
`---`, then `b` is two documents. libfyaml 1.0.0-rc2 takes the BOM and the dashes as text of
the scalar `a` (one document), and reports an error after a mapping (`a: 1`, then the BOM
before `---`). The same holds after a literal or folded block scalar at the root (`--- |`,
`a`, then the BOM before `---`, then `b`): the parser ends the scalar before the BOM line
and loads two documents, and libfyaml 1.0.0-rc2 takes the BOM line and every line after it
into the scalar.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"non-printable", "c-printable", "control character", and "printable"): no issue about
accepting non-printable characters in a plain scalar; the hits cover anchor names and the
text length of a folded block scalar.

**User decision (2026-11-01):** keep the error. The parser stays strict per [1]; libfyaml
differs. The decision covers a non-printable character at the start of a line and inside a
plain scalar that is not an implicit key. The implicit-key gap above is not decided: it is
open and goes to the user.

**Enforcement site:** the last branch of `EventIter::step_in_document()` in
`src/event_iter/step.rs` (indented first character); `Lexer::try_consume_plain_scalar()`
(first line) and `Lexer::collect_plain_continuations()` (continuation lines) in
`src/lexer/plain.rs`, through `find_non_c_printable()`.

---

### [194] c-l-block-map-implicit-value — a block collection on the line of a `:`

**Productions:** `c-l-block-map-implicit-value(n)` ([194]), `s-l+block-node(n,c)` ([196]),
`s-l+flow-in-block(n)` ([197]: only `s-l-comments` follow a flow node),
`s-l+block-collection(n,c)` ([200]: `s-l-comments` before the sequence or mapping),
`c-ns-properties` ([96]), `ns-plain-first(c)` ([126]: `?b` is a plain scalar).

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): reads a `:` line without
a key as an entry with an empty key and accepts a block collection that starts on the same
line: `: - b` is `{null: [b]}`, `a:` then `: - b` is `{a: null, null: [b]}`; so are `[x]:`
then `: - a`, `a:` then `: b: c` (`{a: null, null: {b: c}}`), `a:` then `: : v` (`{a: null,
null: {null: v}}`), `: ? b`, `: [x]: 2`, `: *z : 2`, `: &x q: v` and
`: !t "q": 2` (a node that is the key of a mapping of its own, with or without
properties). It reads a property line below a nested entry with an empty key as the empty
value's property (`*a :`, ` :`, ` &y` is `{*a: {null: &y null}}`). With a key before the
`:` it rejects all of these: `a: - b`, `a: b: c`, `a: ? b`, `a: [x]: 2`, `a: *z : 2`,
`a: &x q: v`; and it accepts `a: : v` (`{a: {null: v}}`). With an alias or a flow
collection as the key it rejects a block collection on the `:` line the same way
(`*a : - v`, `[a]: k: v`, `[a]: [q]: v`, `*a : ? v`, `[a]: &x [b]: v`, `[a]: x:`) and
accepts a `:` as the start of the value (`*a : : b`, `[a]: : b`, `[a]: :`), as it does
after a plain key.

**Parser behavior:** a syntax error, with or without a key before the `:`, for a block
collection that starts on the line of the `:`: `a: - b`, `: - b`, `a: b: c`, `: : v`,
`a: ? b`, `: ? b`, `a: [x] : 2`, `a: [x]: 2`, `a: {b: c}: d`, `a: *z : v`, `: [x]: 2`,
`a: &x q: v`, `a: !t [q]: v` and `a: &x ? v` ("block node cannot appear as inline value;
use a new line or a flow node", at the start of the value, its first property included).
The same holds where the key is an alias or a flow collection: `*a : - v`, `[a]: - v`,
`*a : k: v`, `[a]: k: v`, `[a]: [q]: v`, `*a : ? v`, `*a : : b`, `[a]: : b` and
`[a]: :` are errors, as `a: - v` and `a: : b` are, although libfyaml loads the last
three.
A property line at a column the value cannot take (`*a :`, ` :`, ` &y`) is an error too
("node property is not indented enough for this context"). The spec reads the `:` line
without a key as an implicit entry ([192] with `e-node` as key, [194]), whose value is an
`s-l+block-node`: a block sequence or mapping there needs `s-l-comments` first ([200]), so
it starts on a line below the `:`, as after `a:` with a key; a flow node as the value
([197]) is followed by comments only, so `[x]` or `*z` before a `:` makes the line a
mapping entry, not a value. Before this change, a `:` line after an empty value made the
inputs above load with the wrong pairing (`a:` then `: - b` was `{a: [b]}`, `*a :`,
` :`, ` &y` was `{*a: &y null}`); now `a:` is `a: null` and the `:` line is an entry of its
own, as in libfyaml, and the error is the spec's reading of the block collection. Before
the check below, `a: [x] : 2`, `a: &x q: v` and `a: ? b` loaded (`{a: {[x]: 2}}`, ...)
because `find_value_indicator_offset()` answers `None` for a text that starts with `[`,
`{`, `*`, `&` or `!`, and nothing looked for a `?`.

**The check:** `starts_block_collection()` in `src/event_iter/line_mapping.rs` decides, for
the text after the `:` of an entry, whether it starts a block collection. It is true for
a `-` followed by a blank, a tab or the line end, and, after the node properties
(`skip_properties()`), for a `?` followed by a blank, a tab or the line end; and for a
first node that is followed by a value indicator: an alias (`*a`) or a flow collection
closed on the line (`after_first_node()`), then blanks and tabs, then `:` followed by a
blank, a tab or the line end; a plain or quoted scalar with a value indicator in it
(`find_value_indicator_offset()`). A `-` after properties (`a: !t - b`) is left to the
property branches in `step.rs`, which report it with their own message; a first node
followed by anything else (`a: [x] y`, `a: *z x`, `a: [x]]`, `a: [x]:2`) stays with the
flow and alias handlers; a flow collection that is not closed on the line is a multi-line
value. The `:` after `? a` (`? a` then `: b: 2`, `: [x]: 2`, `: - b`) is the explicit value
of [189], whose compact node may start on its line ([199] `s-l+block-indented`); the check
does not apply there. The same text after the `:` of an alias or flow-collection key
(`*a : - v`, `[a]: k: v`) is checked in `consume_explicit_value_line()` before the line is
consumed, for the `:` that `consume_own_key_indicator()` reads; the `:` of an explicit
key or of an empty key goes through the same function marked as the explicit one, and the
check does not run for the explicit key's value. A flow key whose `:` has no blank after it
(`[x]:2`) is not a value indicator: the flow handler reports it as text after the
collection before any of this runs.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"block sequence same line", "compact mapping value indicator", "empty key", "invalid nested
block mapping", "null key colon", and "explicit value indicator"): no issue about a block
collection on the line of a `:`; the one hit for "empty key" is about test failures on
Alpine Linux.

**User decision:** keep the error; the specification decides, not libfyaml. `: [x]: 2` and
`: ? b` are errors here by [192], [194] and [200], although libfyaml 1.0.0-rc2 loads them
(with an empty key, every node start the check covers is the same case: `: [x]: 2`,
`: *z : 2`, `: &x q: v`, `: ? b`). Likewise `*a : : b`, `[a]: : b` and `[a]: :` are errors
here by [194] and [200] (a `:` after a `:` starts a mapping entry of its own, which needs
a line of its own), as `a: : b` is, although libfyaml 1.0.0-rc2 loads them.

**Enforcement site:** the `value_error` of `ConsumedMapping::ImplicitKey` in
`consume_mapping_entry()` in `src/event_iter/block/mapping.rs` (block collection after
the `:`, decided by `starts_block_collection()`); `consume_own_key_indicator()` and
`handle_mapping_entry()` in the same file (the `:` line of an empty key is an entry of
its own); `consume_explicit_value_line()` in the same file, for the `:` of an alias or
flow-collection key (`ColonOwner::ImplicitKey`).

### [126], [142] — a `?` alone in a flow collection

**Productions:** `ns-plain-first(c)` ([126]: a `?` starts a plain scalar only before an
`ns-plain-safe(c)` character), `ns-flow-map-entry` ([142]) and `ns-flow-pair` ([150]): an
explicit entry is `"?" s-separate(n,c)` and then the entry.

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): loads `{?}` as a mapping with the
key `?` and an empty value, and `[?]` as a sequence with the scalar `?`.

**Parser behavior:** rejects both (`invalid character '?' inside flow collection`, at the
`?`). Before `}` or `]` the `?` starts no plain scalar, since a flow indicator is no
`ns-plain-safe(c)` character in a flow collection ([129]), and no explicit entry, since
no separation follows it. `{? }` and `[? ]` load in both parsers.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"question mark", "explicit key", and "flow"): no issue about this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `read_flow_collection()` in `src/event_iter/flow.rs`.

---

### [185], [195] — a tab between a `-` and a block mapping on its line

**Productions:** `s-l+block-indented(n,c)` ([185]: `s-indent(m)` and then a compact
sequence or mapping, or `s-l+block-node`, or an empty node), `ns-l-compact-mapping(n)`
([195]), `s-indent(n)` ([63]: spaces only).

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): loads `- \ta: 1` and `-\ta: 1`
as a sequence with the mapping `{a: 1}`.

**Parser behavior:** rejects both (`tab character is not valid block indentation`). A
block mapping on the line of the `-` is a compact mapping, which follows `s-indent(m)`,
so only spaces may stand between the dash and its first key. With a tab there, the rest
of the line must be a flow node ([197]), and `a: 1` is none. A tab before a scalar
(`- \ta`) is separation and loads in both parsers.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"tab", "tabs", and "indentation"): no issue about this input. The closed issue 2
asks for an option that accepts tabs as indentation.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `handle_sequence_entry()` in `src/event_iter/block/sequence.rs`;
`handle_mapping_entry()` in `src/event_iter/block/mapping.rs` for the same tab after
`?` and `:`.

---

### [190], [191], [197] — a tab in the separation after `?` or `:` of an explicit entry

**Productions:** `c-l-block-map-explicit-key(n)` ([190]) and
`l-block-map-explicit-value(n)` ([191]) take `s-l+block-indented`, whose flow node
follows `s-separate(n+1,c)` ([197]); `s-separate-in-line` ([66]) is `s-white+`, so it
may hold tabs.

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): reports "Indentation used tabs
for ':' indicator" for `? \ta` followed by `: \tb`. It loads `? \ta` alone.

**Parser behavior:** loads the mapping `{a: b}`. The blank and the tab after the `:` are
separation before the scalar `b`, as they are after the `?`.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"tab", "tabs", and "explicit key"): no issue about this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `handle_mapping_entry()` in `src/event_iter/block/mapping.rs`.

---

### [146], [148] — a flow mapping key that is a flow collection over several lines

**Productions:** `c-ns-flow-map-json-key-entry(n,c)` ([146]: `c-flow-json-node(n,c)` and
then the value), `c-ns-flow-map-adjacent-value(n,c)` ([148]). Only the implicit key of a
single pair in a flow sequence ([153], [155]) and of a block mapping ([193]) is limited
to one line.

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): reports "missing comma in flow
mapping" for `{ [a,` followed by ` b] : v }`, and for a flow mapping as the key.

**Parser behavior:** loads a mapping whose key is the sequence `[a, b]`. The key of a
flow mapping entry is read in the context of the mapping, not in a key context, so it
may span lines like any other flow node.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"implicit key", "multi-line key", and "missing comma in flow mapping"): no issue about
this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this. The single pair in a flow sequence (`[ [a,`
followed by ` b] : v ]`), which loads here too, waits for the user's decision
(`.ai/backlog.md`).

**Enforcement site:** `read_flow_collection()` in `src/event_iter/flow.rs`.

---

### [69] s-flow-line-prefix — a flow collection line at the column of its block mapping

**Productions:** `s-flow-line-prefix(n)` ([69]: `s-indent(n)` and optional separation),
reached from `s-flow-folded(n)` ([74]) and `s-separate-lines(n)` ([81]); the value of a
block mapping at indentation `n` is a flow node at `n+1` ([197]).

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): loads `k: [a` followed by `b]`
at column 0 as the sequence with the scalar `a b`.

**Parser behavior:** rejects it (`flow collection continuation line is not indented
enough`, at the line). Every later line of a flow collection in a block mapping value
starts with at least one space more than the mapping's indentation. `k: [a` followed by
` b]` loads in both parsers.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"flow", "indentation", and "flow collection indent"): no issue about this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `read_flow_collection()` in `src/event_iter/flow.rs`.

---

### [200], [207] — a `:` after the `---` marker

**Productions:** `l-bare-document` ([207]: `s-l+block-node(-1,block-in)`),
`s-l+block-collection(n,c)` ([200]: `s-l-comments` before the block mapping, so a line
break first), `s-l+flow-in-block(n)` ([197]).

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): loads `--- :` as a mapping
with an empty key and an empty value, `--- : a` as a mapping with an empty key and the
value `a`, and `--- :` followed by a tab and `x` likewise.

**Parser behavior:** rejects them (`invalid content after document-start marker '---'`,
at the `:`). A block mapping cannot start on the marker line, and a `:` followed by a
blank or the end of the line starts no flow node ([126]). `--- - a`, `--- ? a` and
`--- x: 1` are errors in both parsers.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"document start", "directives end marker mapping", and "explicit key"): no issue about
this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `handle_marker_inline()` in `src/lexer.rs`.

---

### [201], [185] — an empty last entry of a sequence at its key's column

**Productions:** `seq-space(n,c)` ([201]: a block sequence that is a block mapping value
may start at the mapping's column), `s-l+block-indented(n,c)` ([185]: an entry may be an
empty node).

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): reports "did not find expected
node content" for `a:` followed by `-` at column 0 when the input ends after that dash,
also after an earlier entry (`a:`, `- b`, `-`). It loads the sequence when an entry or a
key follows the dash (`a:`, `-`, `- b`; `a:`, `-`, `b: 1`), when the dash is indented
(`a:`, ` -`), and at the root (`-`).

**Parser behavior:** loads `a:` followed by `-` as the mapping whose value is a sequence
with one empty entry, as in the other positions.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"empty sequence entry", "block sequence", and "did not find expected node content"): no
issue about this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `handle_sequence_entry()` in `src/event_iter/block/sequence.rs`.

---

### [70] l-empty — a line with a tab below the indentation of a plain scalar

**Productions:** `l-empty(n,c)` ([70]: `( s-line-prefix(n,c) | s-indent-less-than(n) )
b-as-line-feed`), `s-indent-less-than(n)` ([65]: spaces only), `s-flow-folded(n)` ([74]).

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): loads `k:`, `  j: a`, a line of a
space and a tab (or a tab alone), `    b` as `{k: {j: "a\nb"}}`: the white-space line is an
empty line of the plain scalar. It rejects the double-quoted and the single-quoted forms
(`k:`, `  j: "a`, a line of a space and a tab, `    b"`).

**Parser behavior:** a white-space line with a tab is no empty line below the indentation of
a text line of the scalar, so the plain scalar `a` ends before it, and `    b` is "unexpected
indented content after a complete node". The quoted forms are "continuation line does not
have enough indentation" at the tab line, as in libfyaml.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for "tab
blank line", "tab indentation plain scalar", "s-indent-less-than", and "empty line tab"): no
issue about this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `collect_plain_continuations()` in `src/lexer/plain.rs`, with
`Line::holds_only_spaces()` in `src/lines.rs`.

---

### [93], [95], [39] — a tag prefix that ends in a `,`

**Productions:** `ns-tag-directive` ([88]), `ns-tag-prefix` ([93]), `ns-global-tag-prefix`
([95]: `ns-tag-char ns-uri-char*`), `ns-uri-char` ([39]: holds `,`).

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): reports "garbage after tag
directive" for `%TAG ! tag:x,`.

**Parser behavior:** takes the directive. With it, the tag `!a` resolves to `tag:x,a`.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"%TAG", "directive", and "garbage after tag directive"): no issue about this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `parse_tag_directive()` in `src/event_iter/directives.rs`.

---

### [96], [161] — an anchor glued to a flow collection

**Productions:** `c-ns-properties(n,c)` ([96]), `ns-flow-node(n,c)` ([161]:
`c-ns-properties(n,c) ( s-separate(n,c) ns-flow-content(n,c) | e-scalar )`), reached from
`s-l+flow-in-block(n)` ([197]) for a node in block context; `ns-anchor-char` ([102]) excludes
the flow indicators.

**libfyaml behavior** (`fy-tool --testsuite`, 1.0.0-rc2): ends an anchor name at `[` or `{`
and loads the flow collection after it as the anchored node: `&a[x]`, `&a{a: 1}`,
`k: &a[x]`, `- &a[x]`, `? &a[x]`, `!t &a[x]`, `[&a[x]]`, `{&a[x]: 1}` and `{&a{b: 1}: 2}`
load. It rejects a tag glued to its content (`!t[x]`, `!t"x"`: "invalid tag terminator") and
an anchor glued to a control character (`&a\x01 x`).

**Parser behavior:** rejects them with "anchor must be separated from node content by
whitespace" at the first character after the anchor. [161] puts `s-separate` between the properties and the content, so a
node whose content starts right after its anchor has no production; anchor and tag follow one
rule, as libfyaml already applies it to the tag.

**libfyaml issue tracker** (<https://github.com/pantoniou/libfyaml/issues>, searched for
"anchor separated", "anchor whitespace", "anchor flow sequence", "anchor bracket", and
"anchor followed by"): no issue about this.

**User decision:** the plan `2026-11-27-parser-conformance-bug-fixes` decided that the
specification, not libfyaml, settles this.

**Enforcement site:** `separates_property()` in `src/event_iter/properties.rs`, called by
the anchor branches of `step_in_document()` in `src/event_iter/step.rs` and of the flow
parser in `src/event_iter/flow.rs`; tests in
`tests/conformance/property_separation.rs`.

---

## Departures of the Loaded Tree

### §3.2.2.2 Anchors and Aliases — the loaded tree keeps anchor names

**Spec behavior:** "anchor names are a serialization detail and are discarded once
composing is completed" (§3.2.2.2). The representation graph holds no anchor names.

**Loader behavior:** the tree that `load()` returns keeps the anchor name on every node
that carries one, in both load modes. In `LoadMode::Resolved` the copy that stands in
the place of an alias keeps the anchor of its node too: `a: &x 1\nb: *x\n` loads `b`
as `1` with the anchor `x`, so one anchor name can stand on several nodes of the tree.

**Rationale:** the tree is not the representation graph. It keeps what the text holds
— styles, comments, document markers and anchor names — so that the language server
and the formatter can write a document back as it was read. The resolved mode copies
the anchored node as it is. A consumer that needs the graph ignores `Node::anchor()`.

**Tests:** the yaml-test-suite sweep of `tests/conformance/loader.rs` compares the
anchor of every node in both load modes;
`the_sweep_compares_a_resolved_tree_with_the_expanded_model` in the same file loads the
example above in `LoadMode::Resolved` and fails when the copy loses its anchor.

### §3.2.1 Representation Graph — resolved mode rejects a collection that contains itself

**Spec behavior:** "the YAML graph may include cycles" (§3.2.1). A sequence "could even
contain itself", and a mapping "could even contain itself as a key or a value". So
`&a [*a]` is valid YAML: the alias refers to the sequence it stands in (§7.1, "the most
recent preceding node having the same anchor").

**Loader behavior:** `LoadMode::Lossless`, which `load()` uses, loads such a document
and keeps the alias as a `Node::Alias`. `LoadMode::Resolved` returns
`LoadError::CircularAlias` with the name and the position of the alias.

**Rationale:** resolved mode replaces every alias by a copy of its node. The tree owns
its nodes, so it cannot hold a node inside itself, and a copy of a node that contains
itself has no end. A caller that must read such a document loads it in lossless mode.

**Tests:** `an_alias_inside_its_own_node_is_a_circular_alias_in_resolved_mode` and
`lossless_mode_keeps_an_alias_inside_its_own_node` in
`rlsp-yaml-parser/tests/robustness.rs`.

---

## YAML 1.1 Schema

`Schema::Yaml11` types the plain scalars of a document as YAML 1.1 does. It is no part of
YAML 1.2.2: its sources are the YAML 1.1 type pages, [int](https://yaml.org/type/int.html),
[float](https://yaml.org/type/float.html), [bool](https://yaml.org/type/bool.html),
[null](https://yaml.org/type/null.html) and
[timestamp](https://yaml.org/type/timestamp.html). The pattern of each page decides, as
"The Type of a Scalar" in `rlsp-yaml-parser/AGENTS.md` says. The schema types plain
scalars only; the syntax of the document is YAML 1.2.2. The enforcement site is
`resolve_yaml11_plain()` in `src/schema.rs`, with `Yaml11Int::of` and `Yaml11Float::of`
as the one definition of each row; the tests are `tests/yaml11_schema.rs`.

**What follows from the patterns as written**

- `22:22` is the base-60 integer 1342, and `1:30.5` the base-60 float 90.5.
- `y`, `Y`, `n` and `N` are booleans.
- `0b_` and `0x_` match their rows without a digit: the scalar is an integer, and
  `scalar_value()` gives it no value (`ScalarValue::Int(None)`), as it does for an
  integer outside the range of `i64`.
- `0899`, `0o17` and `1e3` match no row and are strings.
- `2001-12-14 21:59:43.10 -5`, an example of the timestamp page, is a string: the
  pattern takes blanks before `Z` alone, not before an offset. An example decides
  nothing, and the compared programs do not agree on it (table below).
- A timestamp resolves to `tag:yaml.org,2002:timestamp`. Its value is its text
  (`ScalarValue::Str`): no date is computed, and no calendar is consulted
  (`2001-13-45` is a timestamp).
- The pages for the value key `=` and the merge key `<<` are not read: both are strings,
  and no merge takes place. `=` marks a default value inside a mapping and has no reading
  as a scalar value of its own; `<<` is a key, and a key is the text as written.

**Departures from the patterns**

A form departs from its page where the pattern takes it and no compared program reads a
value of the page's type from it (the first two rows), or where the pattern does not take
it and every compared program does (the last row).

| Text | Pattern of the page | This schema | Reason |
|------|---------------------|-------------|--------|
| More than one dot (`1.2.3`) | float (`\.[0-9.]*`) | string | No number; user decision of 2026-12-20 |
| A dot without a digit (`.`, `-.`, `+.`, `.e+5`) | float | string | No number; read by the pattern, every `context: .` would be a float; user decision of 2026-12-20 |
| `_` in the fraction of a decimal float (`685.230_15e+03`) | no match | float 685230.15 | Every compared program reads a float: PyYAML 6.0.2, libfyaml 1.0.0-rc2, go-yaml 2.4.0 and 3.0.1, `yaml` 2.9.1, js-yaml 5.6.1; user decision of 2026-12-21 |

Blanks before a numeric time zone are no departure: PyYAML 6.0.2, `yaml` 2.9.1 and
js-yaml 5.6.1 read a timestamp from `2001-12-14 21:59:43.10 -5`, while libfyaml
1.0.0-rc2 and go-yaml 2.4.0 and 3.0.1 read a string, so the pattern decides (user
decision of 2026-12-21).

**Compared programs** (2026-12-21 and 2026-12-22; they are compared, they decide nothing):

| Text | PyYAML 6.0.2 | libfyaml 1.0.0-rc2 | go-yaml 2.4.0 and 3.0.1 | `yaml` 2.9.1 and js-yaml 5.6.1 | This schema |
|------|--------------|--------------------|-------------------------|--------------------------------|-------------|
| `685.230_15e+03` | float 685230.15 | float 685230.15 | float 685230.15 | float 685230.15 | float 685230.15 |
| `2001-12-14 21:59:43.10 -5` | timestamp | string | string | timestamp | string |

PyYAML with `safe_load` and libfyaml with `fy-tool --generic --schema yaml1.1` were also
compared on these texts:

| Text | PyYAML 6.0.2 `safe_load` | libfyaml 1.0.0-rc2 `fy-tool --generic --schema yaml1.1` | This schema |
|------|--------------------------|--------------------------------------|-------------|
| `1.2.3` | string | string | string |
| `.` | string | string | string |
| `0_` | 0 | 0 | 0 |
| `0b_` | error (no digit) | 0 | integer without a value |
| `22:22` | 1342 | string | 1342 |
| `0899` | string | string | string |
| `y` | string | boolean | boolean |

### The `%YAML` directive chooses the schema (loader option)

**Spec behavior:** three clauses speak against a directive that changes the types of a
document.

- §6.8: "Directives are a presentation detail and must not be used to convey content
  information."
- §3.3.2: "Note that resolution must not consider presentation details such as comments,
  indentation and node style."
- §6.8.1: "Hence a version 1.2 processor should process version 1.1 documents as if they
  were version 1.2, giving a warning on points of incompatibility (handling of non-ASCII
  line breaks, as described above)."

**Loader behavior:** by default the loader follows them: every document is resolved with
the schema of `LoaderOptions::schema`, whatever its directive says, and `parse_events()`
knows no schema at all. The default stays conformant. With the option
`LoaderOptions::schema_from_yaml_directive` (off by default), the `%YAML` directive of a
document chooses the schema of that document: a version below 1.2 chooses
`Schema::Yaml11`, version 1.2 or higher `Schema::Core`. The directive replaces the
loader's schema for its document, a stricter one such as `Schema::Json` included. A
document without a directive keeps the loader's schema. `Document::schema` records the
schema a document was resolved with. The option changes the types of plain scalars only:
the syntax is YAML 1.2.2 for every document.

**Rationale:** user decision of 2026-12-20. An author who writes `%YAML 1.1` says which
reader the document is for, and that reader takes `yes` for a boolean and `0644` for
420. A language server that reports the types of YAML 1.2 for such a document reports
what none of its readers sees. The option is the one place where the directive reaches
the types; a caller that wants the reading of the specification leaves it off.

**Implementation site:** `LoadState::schema_of_document()` in `src/loader.rs`.

**Tests:** `each_document_is_resolved_with_the_schema_of_its_directive`,
`the_declared_version_chooses_the_schema`,
`without_the_option_a_directive_chooses_nothing` and
`a_directive_replaces_the_json_schema_of_the_loader` in `tests/yaml11_schema.rs`.

---

## "Should is non-mandatory" Precedent

**Established at:** Phase 1, `[83] ns-reserved-directive` (see
[bnf-§6.md](bnf-§6.md)).

**Rule:** when the YAML spec uses "should" (RFC 2119 meaning: recommended, not mandatory),
the parser's silence is Strict-conformant. The implementation need not emit a warning or
take the recommended action.

**Application across Phase 2:** this precedent settled three §6.8 cases where the spec
says "should":

- §6.8.1: `%YAML 1.3` processed — "should be processed with an appropriate warning." The
  parser stores `version: (1, 3)` in `DocumentStart` and parses with 1.2 rules. Consumers
  may emit their own warning by reading `DocumentStart.version`.
- §6.8.1: `%YAML 1.1` processed — "a version 1.2 processor should process version 1.1
  documents as if they were version 1.2, giving a warning on points of incompatibility
  (handling of non-ASCII line breaks, as described above)." The parser stores
  `version: (1, 1)` and applies 1.2 rules uniformly, without the warning. Same consumer
  opt-in as above. The loader option of "The `%YAML` directive chooses the schema" above
  departs from this clause when a caller turns it on.
- §6.8: Unknown directive ignored — "should ignore unknown directives with an appropriate
  warning." Silent ignore per [83] precedent.

**Architectural note:** the parser has no `Event::Warning` variant or warning collector.
The event stream is `Result<(Event, Span), Error>` — success or error, no middle path.
The three "should warn" sites above are the most visible consequence. A future design
enhancement could add a warning side-channel (e.g., a `warnings: Vec<Warning>` field on
the `ParseEventIter`), which would benefit LSP consumers in particular.

---

## BNF-trace Analysis: §7.3.x vs §7.4.2 Implicit Keys

The full analysis is in `[110] nb-double-text(n,c)` in [bnf-§7.md](bnf-§7.md). Summary
for cross-reference:

The spec prose in §7.3.1, §7.3.2, §7.3.3 says "scalars are restricted to a single line
when contained inside an implicit key." This is a terminology trap — the formal meaning
is encoded in the BNF context labels, not the prose:

- `BLOCK-KEY` and `FLOW-KEY` are the formal "implicit key" contexts. Scalars in these
  contexts are restricted to a single line.
- `FLOW-IN` means "inside a flow collection but not formally an implicit key." Multi-line
  scalars are permitted in `FLOW-IN`.

The spec cross-reference at §7.4.2 `ns-flow-pair` uses `FLOW-KEY` for JSON-style keys,
confirming the single-line restriction applies to JSON-style implicit keys. The parser
applies the context label correctly: `try_consume_double_quoted()` in `lexer/quoted.rs`
enforces single-line in `BLOCK-KEY` and `FLOW-KEY` contexts; multi-line is permitted in
`FLOW-OUT` / `FLOW-IN`. This matches the BNF, not the potentially-misleading prose
summary.
