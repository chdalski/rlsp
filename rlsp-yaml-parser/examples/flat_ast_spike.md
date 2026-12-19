# Flat AST spike: time and memory against `load()`

Measured on 2026-12-19 for the flat-AST plan (`.ai/backlog.md`, "Open
decisions", entries "Flat arena AST" and "Order of the next plans").
One run, so the numbers are a guide, not a promise.

## Tool and how to run it again

- Tool: `flat_ast_spike.rs` next to this report, first committed in
  `c9b4caf5` on the local branch `spike/flat-ast-2026-12` (based on
  `33121145`, before the load-signature plan).
- Run: `cargo run --release -p rlsp-yaml-parser --example flat_ast_spike`
  on that branch.
- Environment: the devcontainer, 20 cores, Rust 1.98.1, release build.
- Inputs: the fixtures of `rlsp-yaml-parser/benches/fixtures.rs`.

## What the flat loaders do, and what they leave out

Both build a tree from `parse_events()` with only the public API of the
crate. *Linked* keeps the next sibling as an index (28 bytes a node);
*ranges* keeps the children of a collection next to each other (24
bytes a node). A node of today's tree has 80 bytes.

They leave out: the assignment of each comment to a node (they keep the
comment's span and the node before it), the resolved mode that expands
aliases, the limits on anchors and expanded nodes, and the checks on a
malformed event stream. Their numbers are therefore a lower bound of
the work a real flat loader does.

## Results

Time in microseconds; memory in bytes retained after loading.

| Case | Nodes | Events only | `load()` | Ranges | Tree retained | Ranges retained |
|---|---:|---:|---:|---:|---:|---:|
| tiny_100B | 16 | 1.7 | 2.9 | 2.6 | 3,524 | 960 |
| medium_10KB | 1,239 | 121 | 220 | 141 | 194,408 | 70,022 |
| realistic | 1,284 | 150 | 279 | 176 | 223,546 | 87,811 |
| kubernetes | 298 | 37 | 65 | 43 | 51,990 | 21,741 |
| large_100KB | 11,619 | 1,133 | 2,501 | 1,335 | 2,108,836 | 660,526 |
| block_heavy_100KB | 13,601 | 1,213 | 2,230 | 1,416 | 1,405,176 | 660,657 |
| flow_heavy_100KB | 14,038 | 1,059 | 2,187 | 1,270 | 1,626,057 | 832,582 |
| scalar_heavy_100KB | 4,545 | 597 | 939 | 680 | 873,991 | 448,517 |
| huge_1MB | 109,539 | 11,000 | 19,840 | 15,887 | 19,002,768 | 5,488,018 |

- The ranges loader took 20 to 47% less time than `load()` and kept
  49 to 73% less memory. The linked loader was about as fast, and on
  `huge_1MB` faster (12,583 µs).
- Reading the events alone costs 45 to 64% of the time of `load()`. A
  flat tree does not change that part.
- Walking the tree: with ranges as fast as today or faster in every
  case (for example `large_100KB` 16 µs against 25 µs); with links
  mixed (`scalar_heavy_100KB` 14 µs against 6 µs).

## Not measured

- A flat loader that does the full work listed above.
- The share of loading in a request of the server.
- Allocation counts against `rlsp-yaml-parser/benches/memory.rs`,
  which the flat-AST plan uses for its memory target (user decision
  of 2026-12-19).
