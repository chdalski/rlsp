<!-- SPDX-License-Identifier: MIT -->

# rlsp-yaml-parser Architecture

This document describes the internal design of `rlsp-yaml-parser` for
contributors and AI agents working on the codebase. It explains the
processing pipeline, how the pieces fit together, and the key design
decisions behind them.

## Table of Contents

1. [Streaming architecture](#streaming-architecture)
2. [Processing pipeline](#processing-pipeline)
3. [Line buffer (`src/lines.rs`)](#line-buffer)
4. [Lexer (`src/lexer/`)](#lexer)
5. [Event iterator (`src/event_iter/`)](#event-iterator)
6. [Loader (`src/loader/`)](#loader)
7. [AST types (`src/node.rs`)](#ast-types)
8. [Position and span tracking (`src/pos.rs`)](#position-and-span-tracking)
9. [Security limits (`src/limits.rs`)](#security-limits)
10. [Key design decisions and trade-offs](#key-design-decisions-and-trade-offs)

---

## Streaming architecture

The parser is a streaming event iterator. It processes the input one line at
a time and yields one `(Event, Span)` pair per call to `Iterator::next`. It
never reads ahead of what is needed to produce the current event, so the first
event is available after inspecting exactly one line of input — O(1) first-event
latency regardless of document size.

**Why events instead of a tree?**

A tree representation requires scanning the entire document before any caller
can act on it. For a language server that displays diagnostics as the user
types, latency to the first structural signal matters more than throughput for
large files. An event stream lets the server start reacting after receiving the
first few events — typically after just a few hundred nanoseconds, well before
a multi-megabyte document is fully parsed.

Callers that need a full tree use the loader (see [Loader](#loader)), which
consumes the event stream and builds an AST. Callers that only need to scan
structure (e.g., to locate a key without caring about the value) can stop
iteration early and discard the rest.

**Zero-copy where possible.** Most `Event` variants borrow directly from the
input `&'input str`. Scalars that require transformation (line folding in block
scalars, escape decoding in double-quoted scalars) use `Cow<'input, str>` —
`Cow::Borrowed` for the common untransformed case, `Cow::Owned` only when
a new string must be built.

---

## Processing pipeline

```
input: &str
  │
  ▼
LineBuffer (src/lines.rs)
  │  splits raw bytes into Line structs with indent/pos/break-type
  │
  ▼
Lexer (src/lexer/, src/lexer.rs)
  │  wraps LineBuffer; classifies lines and implements per-style
  │  scalar scanners (plain, single-quoted, double-quoted, literal, folded)
  │
  ▼
EventIter (src/lib.rs + src/event_iter/)
  │  state machine: BeforeStream → BetweenDocs ⇄ InDocument → Done
  │  drives the Lexer; produces Event + Span items
  │  public entry point: parse_events(input) → impl Iterator<…>
  │
  ▼  (optional — callers that only want events stop here)
Loader (src/loader/, src/loader.rs)
  │  consumes the event stream
  │  builds Vec<Document<Span>> AST
  │  stores every comment on a node or in a Document comment field
  │  resolves or preserves aliases depending on LoadMode
  │
  ▼
Vec<Document<Span>>  (src/node.rs)
```

---

## Line buffer

**File:** `src/lines.rs`

`LineBuffer` is the lowest layer. It wraps a `&'input str` and slices it into
`Line` values one at a time. Each `Line` carries:

- `content` — the line text excluding its terminator, as a `&'input str` slice
- `indent` — the number of leading space characters (tabs are not counted;
  they are a YAML syntax error in indentation context and are rejected by the
  lexer)
- `pos` — the `Pos` of the first byte of the line
- `break_type` — `Lf`, `Cr`, `CrLf`, or `Eof`

`LineBuffer` keeps exactly one line primed in an internal slot (`VecDeque`
with capacity 1). The `peek_next_line()` method returns the primed line without
consuming it; `consume_line()` removes it and primes the next. This single-line
lookahead is sufficient for the state machine to decide what to do next without
scanning further.

No line is read before the state machine needs it — this is what makes
first-event latency O(1).

---

## Lexer

**Files:** `src/lexer.rs`, `src/lexer/block.rs`, `src/lexer/comment.rs`,
`src/lexer/plain.rs`, `src/lexer/quoted.rs`

`Lexer` wraps `LineBuffer` and provides line-classification and scalar-scanning
primitives. The `EventIter` state machine calls into `Lexer` rather than
operating on `LineBuffer` directly, so the grammar logic stays clean.

### Classification methods

The lexer exposes boolean predicates used by the state machine before
consuming anything:

- `is_directives_end()` — the next line is `---`
- `is_document_end()` — the next line is `...`
- `is_comment_line()` — the next line starts with `#` (after optional leading spaces)
- `is_directive_line()` — the next line starts with `%`
- `at_eof()` — no more lines remain
- `has_content()` — the next line has non-whitespace content

### Scalar scanners

Each YAML scalar style has its own scanning method:

| Method | Style |
|--------|-------|
| `try_consume_plain_scalar(parent_indent)` | Plain (unquoted) |
| `try_consume_single_quoted(parent_indent)` | Single-quoted `'…'` |
| `try_consume_double_quoted(parent_indent)` | Double-quoted `"…"` |
| `try_consume_literal_block_scalar(parent_indent)` | Literal block `\|` |
| `try_consume_folded_block_scalar(parent_indent)` | Folded block `>` |

`parent_indent` is an `Option<usize>` in every scanner: the indent of the
innermost open block collection, or `None` for the document's root node (and for
a key or flow context with no block to enforce). The root node has no parent, so
its continuation lines may start at any column and the content lines of a block
scalar may start at column 0; those of a scalar inside a collection must be
indented past it.

Each scanner returns `Option<Result<(Cow<'input, str>, …), Error>>`: `None`
when the current position is not a valid start for that style, `Err` for a
malformed input, `Ok` for a successfully scanned value.

### Side-channel fields

The lexer uses a few `Option` fields as side channels for information that
needs to be passed from a scanner to its caller without a complicated return
type:

- `trailing_comment` — the `# comment` found on the line of a scalar (plain,
  quoted tail, last plain continuation line, block scalar header) or of an
  indicator (`k:`, `?`); drained by the state machine after it emits that
  event. Comments after `-`, `:`, an anchor or a tag, a directive and in a flow
  collection go straight to the event queue
- `pending_multiline_tail` — content following the closing quote of a
  multiline quoted scalar; used by the flow parser to continue processing
  `,`, `]`, `}` that appear after the closing quote
- `plain_scalar_suffix_error` — an error detected in the suffix after a plain
  scalar (e.g. a NUL byte), reported after the scalar event rather than
  instead of it
- `marker_inline_error` — an error produced when a marker line carries content
  that cannot start the document's root node; taken immediately after
  `consume_marker_line`

---

## Event iterator

**Files:** `src/lib.rs` (outer struct and `Iterator` impl), `src/event_iter.rs`
(re-exports), `src/event_iter/` (implementation split across sub-modules)

`EventIter` is the struct that implements `Iterator<Item = Result<(Event, Span), Error>>`.
It owns the `Lexer` and all parser state. `parse_events(input)` constructs an
`EventIter` and returns it as an opaque `impl Iterator`.

### Top-level state machine

`IterState` has four variants:

| State | Description |
|-------|-------------|
| `BeforeStream` | Initial state; emits `StreamStart` and transitions to `BetweenDocs` |
| `BetweenDocs` | Between documents: consumes blank lines, comments, and directives; detects `---` or bare content |
| `InDocument` | Inside a document: consumes lines until a boundary marker or EOF |
| `Done` | Terminal state after `StreamEnd` or a fatal error (the error itself may still be waiting for the queue to drain) |

`Iterator::next` is a tight loop:

1. Drain the event queue (`VecDeque<(Event, Span)>`) if non-empty.
2. Return the held error, if there is one (see below). This is the one exit
   of every error: here `next` sets the error's line and column to the ones
   of its byte offset in the text (`line_column_at`, `src/pos.rs`), so the
   column counts a byte order mark before the error on its line.
3. Call the appropriate step function for the current state.
4. If the step returns `StepResult::Continue`, loop; if it returns
   `StepResult::Yield(Ok(event))`, return `event`.  A
   `StepResult::Yield(Err(error))` ends the stream: `next` holds the error in
   `pending_error`, sets the state to `Done`, and loops.

The queue exists because a single parse step can produce multiple consecutive
events — for example, opening a sequence emits `SequenceStart` before the
first item, and dedenting out of several nested collections emits multiple
`SequenceEnd`/`MappingEnd` events at once.

### BetweenDocs step (`src/event_iter/directives.rs`)

`step_between_docs` calls `consume_preamble_between_docs`, which loops
over:
- blank lines (silently consumed)
- comment lines (pushed to the event queue as `Event::Comment`)
- directive lines (`%YAML`, `%TAG`, or reserved; accumulated into
  `self.directive_scope`; the comment on the line is pushed as `Event::Comment`)

When a `---` marker or bare document content is detected, the state transitions
to `InDocument` and a `DocumentStart` event is emitted with the version and
tag-directive information collected in `directive_scope`.

`directive_scope` is reset at each document boundary. The `DirectiveScope`
struct (`src/event_iter/directive_scope.rs`) holds `%YAML` version, custom
`%TAG` handle-to-prefix mappings, and a directive counter (used for the
`MAX_DIRECTIVES_PER_DOC` limit). Tag resolution happens through
`DirectiveScope::resolve_tag`, which expands `!!suffix` to the yaml.org
namespace and custom `!handle!suffix` forms via registered prefixes.

### InDocument step (`src/event_iter/step.rs`)

`step_in_document` is the main dispatcher. Each call:

1. Calls `skip_and_collect_comments_in_doc` to skip blank lines and queue any
   comment events.
2. Checks for tab-indented lines (rejected per YAML 1.2 §6.1).
3. Checks for document-boundary markers (`---`, `...`) or EOF to close all
   open collections and emit `DocumentEnd`.
4. Peeks at the next line and dispatches to the appropriate handler based on
   the leading byte(s): `#` (comment), `*` (alias), `&` (anchor), `!` (tag),
   `-` (sequence entry), `?`/`:` (explicit mapping key/value), flow collection
   delimiters, or scalar content.

### Collection stack (`src/event_iter/state.rs`)

Open block collections are tracked on `coll_stack: Vec<CollectionEntry>`.

`CollectionEntry` has two variants:

- `Sequence(indent_col, has_had_item)` — an open block sequence
- `Mapping(indent_col, MappingPhase, has_had_value)` — an open block mapping
  with a phase that says what it expects next:
  - `Key` — a key; no `?` is open
  - `ExplicitKey` — a `?` is consumed and its node is not complete: the
    content of the key, or the end of the entry that gives the key an empty node
  - `AfterExplicitKey` — the explicit key is complete: the `:` indicator, the
    next key (the value is empty) or a dedent
  - `Value` — a value; the key's `:` is consumed

  The phase belongs to the mapping of the `?`, not to the parser, so a `?` that
  a nested mapping consumes leaves the outer `?` as it is, and when the nested
  mapping closes (a dedent, `---`, `...` or the end of the input) the outer
  mapping moves from `ExplicitKey` to `AfterExplicitKey`.  A mapping that closes
  in `ExplicitKey` phase gets an empty key and an empty value.

A sequence item, mapping value, or explicit key holds exactly one node.
`finished_node_indent()` reports the indent above which the innermost
collection cannot take more content because its current node is complete;
`step_in_document` raises a syntax error for any non-synthetic line indented
past it, before dispatching on the line's first byte.

Flow, alias, anchor and tag lines are handled by arms that return before the
dedent and validity code for scalars runs.  `step_in_document` therefore calls
`check_node_line_position()` for them first: it closes the collections the line
dedents out of (`close_deeper_collections()`), then rejects the line when no
node may start there — at a sequence's column, past a complete node, or, unless
`is_implicit_key_line()` shows an implicit key, at a mapping's column or right
after a complete explicit key.  `is_implicit_key_line()` counts an ambiguous line
as a key so a valid key is never rejected.

A key that starts with an alias or a flow collection is not seen by
`peek_mapping_entry`, so it cannot go through `handle_mapping_entry`.  The alias
arm (once it sees the `:`) and the end of `read_flow_collection` (once the
closing bracket is followed by `:`) call `settle_before_key()` instead: it closes
a sequence at the mapping's column, emits the empty scalars of a bare `?` and of
a key without a value, and tells the caller whether a block mapping must still be
opened at that indent.

`close_collections_at_or_above` marks the root node complete when it closes the
last open collection, whatever column that collection started at; the alias arm
of `step_in_document` does the same for an alias that is the whole root (`*a`).
Any further content is rejected by the root-node guard in `step_in_document`.

A `-` entry (`handle_sequence_entry`) depends on the innermost mapping.  In
`ExplicitKey` phase it opens a sequence at the mapping's column or deeper, the
content of the key (`?` then `- a`).  In `Value` phase it opens the value, at the
mapping's column or deeper (the `seq-spaces` rule).  In `Key` phase it opens a
sequence only deeper than the mapping, and an error follows when the mapping
already has an entry.  In `AfterExplicitKey` phase, and in `Key` phase with a
complete value, the entry is an error: a mapping holds one node per key.  The
flow and alias handlers reject a second node after the collection or alias on
the same line (only a comment or the `:` of an implicit key may follow).

When a new line is less-indented than the top of the stack, collections are
closed via `close_collections_at_or_above(threshold, pos)`, which pops entries
and pushes `SequenceEnd`/`MappingEnd` events until the stack depth matches the
new indent. `close_all_collections` handles document-end closure.

The stack depth is bounded by `MAX_COLLECTION_DEPTH` (512). This limit is
checked at push time; exceeding it returns an `Error`.

### Pending anchor and tag

Properties (anchors and tags) precede the node they annotate. After scanning
`&name` or `!tag`, the parser stores the result in `pending_anchor` or
`pending_tag`. These are consumed and attached to the next `Scalar`,
`SequenceStart`, or `MappingStart` event by `try_consume_scalar` and the
collection-open handlers.

`PendingAnchor` carries the anchor name and its source `Span` (from `&` through
the last byte of the name). When consumed, the name is placed in the event's
`anchor` field and the span in the event's `anchor_loc: Option<Span>` field.
The invariant `event.anchor.is_some() == event.anchor_loc.is_some()` holds for
`Event::Scalar`, `Event::MappingStart`, and `Event::SequenceStart`. The loader
threads `anchor_loc` through to the corresponding AST node field, maintaining
the same invariant at the AST level: `node.anchor().is_some() == node.anchor_loc().is_some()`.

`PendingTag` carries the resolved tag string and its source `Span` (from `!`
through the last byte of the tag token). When consumed, the tag string is placed
in the event's `tag` field and the span in the event's `tag_loc: Option<Span>`
field. The invariant `event.tag.is_some() == event.tag_loc.is_some()` holds for
`Event::Scalar`, `Event::MappingStart`, and `Event::SequenceStart`. The loader
threads `tag_loc` through to the corresponding AST node field, maintaining the
same invariant at the AST level: `node.tag().is_some() == node.tag_loc().is_some()`.

`PendingAnchor` and `PendingTag` are enums with two variants — `Standalone`
(the property was on its own line, applies to the next node of any type) and
`Inline` (the property was inline with key content, applies to the key scalar
rather than the enclosing mapping). This distinction is necessary to correctly
handle cases like `&anchor key: value` vs `&anchor\n- item`.

**Displacement promotion path.** When two properties appear on the same line
(`&anchor !tag`) the first is `Inline` (because content follows) and the second
is `Standalone`. To ensure both reach the collection, the tag scanner's
`Standalone` branch checks whether `pending_anchor` is `Inline` and, if so,
moves it to `pending_collection_anchor` / `pending_collection_anchor_loc`.
The anchor scanner's `Standalone` branch performs the symmetric check for
`pending_tag`. This is the same displacement mechanism used by the `Inline`
branches when a later anchor or tag follows key content — it just fires one
step earlier, at the property-scanning stage rather than at inline-key
detection time.

### Block collection handlers (`src/event_iter/block/`)

`src/event_iter/block.rs` re-exports `mapping` and `sequence` sub-modules.
These contain the methods that handle sequence entry lines (`- item`) and
mapping entry lines (`key: value` or `? key`). They call
`close_collections_at_or_above` before opening or advancing collections, and
call `try_consume_scalar` to scan the inline value if present.

### Flow collection handler (`src/event_iter/flow.rs`)

Flow collections (`[…]`, `{…}`) are fully parsed in a single call to
`handle_flow_collection` before returning. Unlike block collections, they do
not leave an entry on `coll_stack`. The combined depth limit (block + flow) is
enforced inside `handle_flow_collection` by summing the block stack length with
a local flow-frame count.

### Line mapping helpers (`src/event_iter/line_mapping.rs`)

Utility functions for inspecting a single line of text to detect mapping
indicators (`key: value` patterns), used by the mapping handlers to classify
lines without consuming them.

### Properties scanner (`src/event_iter/properties.rs`)

`scan_anchor_name` and `scan_tag` extract anchor names and tag strings from a
line slice, enforcing `MAX_ANCHOR_NAME_BYTES` and `MAX_TAG_LEN` limits. Tag
resolution via `DirectiveScope::resolve_tag` is called inside `scan_tag`.

---

## Loader

**Files:** `src/loader.rs`, `src/loader/comments.rs`, `src/loader/reloc.rs`,
`src/loader/stream.rs`

The loader consumes the event stream from `parse_events` and builds a
`Vec<Document<Span>>`. It is optional — callers that only need the raw event
stream skip it.

### Entry points

| Entry point | Description |
|-------------|-------------|
| `load(input)` | Convenience function: lossless mode, default limits |
| `LoaderBuilder::new()…build().load(input)` | Configurable |
| `Loader::load(input)` | Lower-level; requires a constructed `Loader` |

### Load modes (`LoadMode`)

- **Lossless** (default): alias references are preserved as `Node::Alias`
  nodes. No expansion occurs. Safe for untrusted input without any expansion
  limit because no tree growth happens.
- **Resolved**: aliases are expanded inline by deep-cloning the anchor's
  subtree into the alias site. Subject to the `max_expanded_nodes` limit and
  to `max_nesting_depth`, counted from the depth of the alias site. The
expansion carries none of the anchor's comments: `register_anchor` stores a
deep copy without comments (`clone_without_comments`) in `anchor_map`, so the
definition site keeps them and an expansion neither copies them nor costs more
for an anchor with many comments. The comments of the alias site are attached
to the expanded node afterwards.

The language server uses lossless mode. Resolved mode is available for callers
that need a fully materialised document.

### Internal state (`LoadState`)

`LoadState` holds:

- `anchor_map: HashMap<String, AnchorTarget>` — what each anchor name of the
  current document refers to at the point the loader has reached (cleared
  between documents). `AnchorTarget::Open` marks a mapping or sequence that
  has started and not ended. `AnchorTarget::Complete` holds a complete node:
  in Resolved mode a clone for expansion, in Lossless mode an `empty_scalar()`
  placeholder (Lossless `resolve_alias` never reads the map)
- `anchor_count: usize` — count of distinct anchor names of which a node has
  completed (checked against `max_anchors`)
- `depth: usize` — current nesting depth (incremented on Begin events,
  decremented on End events; checked against `max_nesting_depth`)
- `expanded_nodes: usize` — running count of nodes produced by alias expansion
  in resolved mode (checked against `max_expanded_nodes`)

### Document parsing loop

`LoadState::run` reads `StreamStart`, then loops over `DocumentStart` events,
calling `reset_for_document` (clears anchor map, resets counts) at the start of
each document. Inside each document it calls `parse_node` recursively.

`parse_node` builds a node in place: the caller passes a slot that holds an
empty scalar, and the node replaces it. The slot is the root of the document or
an entry of the parent's vector, so a collection grows in its parent and the
recursion holds references, not nodes. `parse_node` is a small dispatcher over
helpers that do the work:

- `begin_node` matches on the next event and starts the node in the slot. It
  reports whether children follow:
  - `Scalar` → `Node::Scalar` (with schema resolution and anchor registration),
    complete
  - `MappingStart` / `SequenceStart` → an empty `Node::Mapping` or
    `Node::Sequence` that carries the event's span, tag, and anchor; increments
    depth and checks it against the limit; children follow
  - `Alias` → delegates to `resolve_alias`, complete
  - `Comment` → a comment run at a mapping value position: moves the whole run
    into `pending_leading` and calls `begin_node` once for the value that
    follows (see "Comment attachment strategy")
  - Structural boundary events (e.g. `StreamEnd`) → leaves the empty scalar in
    the slot
- For a collection, `parse_entries` or `parse_items` loops until the end event.
  `next_entry` decides, per round, between another key or item and the end, and
  collects the comments that lead to it; `finish_key`, `finish_value`, and
  `finish_item` attach the comments around the loaded node.
- `finish_collection` consumes the end event, extends the node's span to it,
  decrements depth, and then applies the schema and registers the anchor, as
  for a scalar. The collection's anchor name is bound earlier, where the
  collection starts (`open_anchor`), so an alias inside the collection finds
  it still open.

Inside the recursion, errors are boxed (`LoadError` is many words large) and
`run` unboxes them.

### Anchor and alias resolution

**Binding.** An alias refers to the node that has its anchor and started most
recently before it (YAML 1.2.2 §7.1, §3.2.2.2). So `begin_node` binds the
anchor name of a mapping or sequence where it starts: `open_anchor` stores
`AnchorTarget::Open` under the name, after the nesting check and without an
error of its own. A scalar starts and ends in one step and needs no such
entry.

**Registration.** When a node with an anchor is complete, `register_anchor` is
called with a borrow of the node. It counts the name toward `max_anchors`
unless a node of that name completed before: the `Open` entry carries that
fact in its `counted` flag across a collection that takes the name again. In
Resolved mode it counts the node toward `max_expanded_nodes` and stores a clone
as `AnchorTarget::Complete`. In Lossless mode it stores an `empty_scalar()`
placeholder — `resolve_alias` in Lossless mode never reads the map. A
collection stores nothing when the entry is no longer its own `Open`: a node
that started later, inside it, took the name and keeps it (`&a [&a x]`). The
map is cleared between documents so anchors from one document do not bleed
into the next.

**Lossless resolution.** `resolve_alias` in lossless mode returns a
`Node::Alias` node with the anchor name. No map lookup occurs.

**Resolved expansion.** In resolved mode, `resolve_alias` looks up the anchor
name through `alias_target`. No entry is `LoadError::UndefinedAlias`. An
`Open` entry means that the alias stands inside the node it names
(`&a [*a]`): the tree cannot hold a node inside itself, so this is
`LoadError::CircularAlias` at the alias, before anything is copied or counted.
A `Complete` entry is cloned and passed to `expand_node`, which increments
`expanded_nodes` before recursing into children. After expansion, `reloc`
re-stamps the result with the alias site's span so positions remain correct.

A stored node holds no alias, because every alias is expanded at its site
before its node is stored. The `Alias` arm of `expand_node` and its
`in_progress` set are a defense for a map that would hold one.

### Comment attachment strategy

Comments are emitted as `Event::Comment` items in the event stream. The loader
converts these to strings and attaches them to adjacent AST nodes.

**Leading comments.** Before parsing each mapping key or sequence item, the
loader drains all preceding `Comment` events via `consume_leading_comments_at`,
which returns each comment with the byte offset where it starts. The comments
are passed to `attach_leading_comments`, which writes them into the next node's
`leading_comments` field. A comment after the `-` or `?` indicator (`- # c`) is
such a preceding comment too.

**Comments below the properties of an empty node.** A tag or an anchor with no
node (`- !!str`, `? &x`) is a node that ends with its properties. The parser
emits its empty scalar where the next token starts, after the comment lines that
stand below the properties, so those lines are among the comments drained before
it. `LoadState::split_comments_after_empty_node` splits them by line: the comments
on the properties' own line stay with the node, the comments on later lines go
to `pending_leading` and so to the next item or key, or to the document's
`end_comments` when none follows.

**Comments between a key and its value.** Keys, sequence items, and the
document root drain their leading comments in a loop, so a `Comment` event
reaches `begin_node` only at a mapping value position (`key:\n  # c\n  value`).
The `Comment` arm moves the whole run into `LoadState::pending_leading` — it
takes the first comment, drains the rest with `consume_leading_comments`, and
calls `begin_node` once. The recursive call never sees another `Comment`, so
the stack use does not grow with the number of comments. The node that follows
the run decides who inherits it: a nested collection (block or flow) hands the
run to its first entry or item; a scalar, empty value, or alias leaves it for
the next key of the same mapping, or for the parent collection's next entry
when the mapping ends there. When nothing follows (the mapping and document
end after the value), the document takes the run as its `end_comments`. The
comment on the `:` line of an explicit key (`? k\n: # c\n  v`) is in such a
run: its event equals that of an own-line comment between the key and the
value. One comment of a run goes elsewhere: when the run's first comment stands
after other text on its line (the `:` of an explicit entry, or the anchor or
tag of the value) and the value is an empty scalar, that comment is the
value's `trailing_comment` (`LoadState::read_value_comments`, with
`LineIndex::only_blanks_before`). An empty scalar has no text to hold the
comment, and its `:` or properties stand on the comment's line. A later comment
of the run stays in the run, so the comments keep their order.

**Comments on a node's line.** After parsing a mapping key, a mapping value, a
sequence item, or the document root, the loader peeks at the event stream via
`attach_line_comment` (`attach_key_line_comment` for a key). A comment is the
node's `trailing_comment` if it is on the node's line: the line its text ends
on, or, for a block scalar, whose span ends after its content, the header line.
A span that ends at the start of a line ends on the line before: a block
collection's span runs through the line break of its last line, so the comment on
the next item's dash line is not the collection's. A node without text, an empty
scalar, has no line. An empty key is the exception: it sits on the line of its
`:`, so the comment after the `:` is its own. An empty value whose `:` or
properties stand on a line after its key's takes the comment after them from
the run between key and value (above). So a key owns the comment that
follows it on its line (`k: # c`, `a: &x # c`, `a: !t # c`), and a block scalar
owns its header comment (`| # c`). A comment on a different line is left in the
stream to be picked up as a leading comment of the next node.

**Comments around the document.** Every other comment is in one of four
`Document` fields, in source order:

| Field | Comments |
|-------|----------|
| `prefix_comments` | before `---`, or before the content of an implicit document; this includes the comments on `%YAML` and `%TAG` lines and the comments after a preceding document's `...` |
| `comments` | after `---`, before the root |
| `end_comments` | after the root, before `...`, the next `---`, or the end of input; this includes the run that no node inherited |
| `after_end_comments` | after the last `...`, when no document follows |

The loader collects the comment events between documents and hands them to the
next `DocumentStart` as `prefix_comments`; what is left at the end of the
stream goes to the last document's `after_end_comments`. A stream that holds
only comments loads as zero documents, so its comments are not in the AST.

**Comment positions.** The AST stores the text of a comment, not its position.
A document holds the positions apart from the texts: `comment_spans()` returns
the span of every comment the document owns — those of its four fields and of
its nodes — in source order. The loader's event stream (`EventStream` in
`src/loader/stream.rs`) records the span of each comment event that the loader
takes from it. `LoadState::run` moves the recorded spans into a document when it
pushes it, and those left at the end of the stream into the last document, so
the spans follow the partition of the table above and each is stored once.
Alias expansion copies nodes and therefore no spans.

---

## AST types

**File:** `src/node.rs`

`Node<Loc>` is the core AST type, parameterized by its location type (typically
`Loc = Span`). The loader produces `Vec<Document<Span>>`.

```
Document<Span>
  root: Node<Span>
  version: Option<(u8, u8)>       -- from %YAML directive
  tags: Vec<(String, String)>     -- from %TAG directives (handle, prefix)
  prefix_comments: Vec<String>    -- before `---` or the implicit content
  comments: Vec<String>           -- after `---`, before the root
  end_comments: Vec<String>       -- after the root, before `...`, `---` or the end
  after_end_comments: Vec<String> -- after the last `...`
  explicit_start: bool            -- true when document was introduced with `---`
  explicit_end: bool              -- true when document was closed with `...`
  comment_spans(): &[Span]        -- where each comment of the document stands

Node<Span>  =  Scalar { value, style, anchor, anchor_loc: Option<Span>, tag, tag_loc: Option<Span>, loc, leading_comments: Option<Vec<String>>, trailing_comment }
             | Mapping { entries: Vec<(Node, Node)>, anchor, anchor_loc: Option<Span>, tag, tag_loc: Option<Span>, loc, … }
             | Sequence { items: Vec<Node>, anchor, anchor_loc: Option<Span>, tag, tag_loc: Option<Span>, loc, … }
             | Alias { name, loc, … }   -- lossless mode only
```

`Node::Alias` is produced only in lossless mode. In resolved mode, aliases are
expanded and no `Alias` nodes appear in the output.

---

## Position and span tracking

**File:** `src/pos.rs`

`Pos` records a position within the input:

- `byte_offset` — 0-based byte offset from the start of the input
- `line` — 1-based line number
- `column` — 0-based codepoint column within the current line

`Pos::advance(ch)` returns a new `Pos` advanced past one character. For `'\n'`
it increments `line` and resets `column`; for other characters it increments
`column` by 1 and `byte_offset` by `ch.len_utf8()`.

`column_at(line_content, byte_offset_in_line)` computes a codepoint column
with an ASCII fast path: if the prefix is pure ASCII, the column equals the
byte offset (1 byte = 1 codepoint). Non-ASCII input falls back to
`chars().count()`.

The parser works with columns that do not count a byte order mark at the
start of a line: such a column is also the indentation of the rest of the
line, and the mark is no part of the indentation. The `Pos` of an error that
the parser returns is different. Its line and column are computed from its
byte offset where the error leaves the event stream, as `LineIndex` counts
them for spans, and its column counts the mark.

`Span` is a half-open `[start, end)` range of `Pos` values covering the input
bytes that contributed to an event or AST node. Zero-width spans (equal start
and end) are used for synthetic events (`StreamStart`, `StreamEnd`) and for
empty scalars generated when a document has no root node.

---

## Security limits

**File:** `src/limits.rs`

All limits are constants enforced during parsing; exceeding any returns an
`Error` or `LoadError`, never a panic.

### Parser limits (enforced by `EventIter`)

| Constant | Default | Enforced at |
|----------|---------|-------------|
| `MAX_COLLECTION_DEPTH` | 512 | `coll_stack.push` in `EventIter` |
| `MAX_ANCHOR_NAME_BYTES` | 1 024 B | `scan_anchor_name` in `properties.rs` |
| `MAX_TAG_LEN` | 4 096 B | `scan_tag` in `properties.rs` |
| `MAX_COMMENT_LEN` | 4 096 B | `try_consume_comment` in `lexer/comment.rs` |
| `MAX_DIRECTIVES_PER_DOC` | 64 | `parse_directive` in `directives.rs` |
| `MAX_TAG_HANDLE_BYTES` | 256 B | `parse_tag_directive` in `directives.rs` |
| `MAX_RESOLVED_TAG_LEN` | 4 096 B | `DirectiveScope::resolve_tag` |
| `MAX_SCALAR_LEN` | 1 048 576 B (1 MiB) | `try_consume_single_quoted` and `scan_double_quoted_line` in `lexer/quoted.rs`; accumulated length also checked in `collect_double_quoted_continuations` |

`MAX_COLLECTION_DEPTH` is a unified limit over both sequences and mappings. A
separate per-type limit would allow nesting 512 sequences inside 512 mappings
(total depth 1 024); the unified limit keeps the bound tight.

### Loader limits (enforced by `LoadState`)

| Option | Default | Guards against |
|--------|---------|----------------|
| `max_nesting_depth` | 256 | Stack exhaustion from deeply nested collections, including the tree that alias expansion builds in resolved mode |
| `max_anchors` | 10 000 | Unbounded anchor-map memory growth |
| `max_expanded_nodes` | 1 000 000 | Alias bombs (Billion Laughs); resolved mode only |

Loader limits are configurable via `LoaderBuilder` or `LoaderOptions`. Parser
limits are fixed constants — they guard against CPU exhaustion during scanning,
which must be bounded before any user-controlled configuration can be applied.

---

## Key design decisions and trade-offs

### Spec-faithfulness vs raw speed

The parser is designed to pass the full YAML Test Suite (368/368 test cases).
This means it implements edge cases that faster, less-faithful parsers skip:
explicit keys (`? key`), directive handling, all block-scalar chomping modes,
multi-document streams, alias/anchor scoping per document, etc. The cost is
slightly higher per-event overhead compared to a parser that skips those paths.

For the LSP use case, spec-faithfulness matters more than raw throughput —
incorrect diagnostics are worse than slightly slower correct ones.

### Zero-copy by default

`Event` values borrow from the input `&'input str` wherever possible. The
`Cow<'input, str>` type on scalar values means:
- Plain scalars, verbatim tags, comment text, and anchor names are
  `Cow::Borrowed` with no allocation.
- Double-quoted scalars with escape sequences, and folded/literal block scalars
  that require line-break normalization, are `Cow::Owned`.

The loader always converts to `String` (owned) because AST nodes must outlive
the input string.

### Line-oriented processing

The parser operates one line at a time, not one character at a time. Block
context in YAML is governed by indentation, and indentation is a per-line
property. Processing by line avoids re-scanning for indentation on every
character and simplifies the state machine: at the start of each step, the
current line's indent and content are known without additional scanning.

Flow context (inside `[…]` or `{…}`) requires character-level scanning within
a line; the flow handler runs character-by-character within the bounds of the
collected flow lines, then returns.

### Iterative dispatch to avoid stack overflow

`Iterator::next` for `EventIter` is an iterative loop, not a recursive one.
Steps that produce multiple events (e.g., closing several nested collections at
a dedent) push to the event queue and return `StepResult::Continue`, allowing
the outer loop to drain the queue before calling the next step. This prevents
deeply-nested documents from overflowing the call stack.

The loader's `parse_node` is recursive (matching tree structure), but its depth
is bounded by `max_nesting_depth`. Each level holds the small frames of
`parse_node` and of the collection loop; everything bigger lives in
`#[inline(never)]` helpers that return before the recursion goes deeper, so a
debug build, the build with the largest frames, loads the default
`max_nesting_depth` (256) on a 2 MiB stack. A higher limit needs a stack to
match, and `MAX_COLLECTION_DEPTH` holds whatever the limit. The limit bounds the
tree that alias expansion builds in resolved mode too: `expand_node` carries the
depth of the alias site, counts one more per collection it enters, and returns
`NestingDepthLimitExceeded` at the alias when the expansion would pass the
limit. The limit does not bound code that walks the loaded tree. The one
recursion outside that bound is the `Comment` arm of `begin_node`, which adds at
most one level per value position because it drains the whole comment run
before recursing.

### Lossless mode as the default

The language server needs to show where anchors and aliases are defined and
used. Expanding aliases at load time would lose that information. Lossless mode
preserves `Node::Alias` nodes so the server can navigate the alias graph. It
also avoids the denial-of-service risk of alias bombs without requiring any
expansion limit — there is no expansion to limit.

Resolved mode exists for callers (e.g., configuration file processors) that
need a fully materialised document and are operating in a trusted context.
