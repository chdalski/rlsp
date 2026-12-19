// SPDX-License-Identifier: MIT

//! Spike: a flat (arena) AST built from the event stream, measured against
//! `load()`.
//!
//! This is a measurement tool on a spike branch, not a design. It uses only
//! the public API of the crate. Run it with
//! `cargo run --release -p rlsp-yaml-parser --example flat_ast_spike`.
//!
//! What the flat loader leaves out, so its numbers are a lower bound of the
//! work a real one does: the assignment of each comment to a node (it keeps
//! the comment's span and the node before it), the resolved mode that expands
//! aliases, the limits on anchors and expanded nodes, and the checks on a
//! malformed event stream.

#![allow(
    unsafe_code,
    dead_code,
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::restriction,
    reason = "spike: a counting allocator needs unsafe, and the lints of the crate do not apply to a measurement tool"
)]

#[path = "../benches/fixtures.rs"]
#[allow(dead_code, reason = "the spike uses a subset of the fixtures")]
mod fixtures;

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rlsp_yaml_parser::schema::resolve_scalar;
use rlsp_yaml_parser::{
    CollectionStyle, Document, Event, LineIndex, Node, ScalarStyle, Schema, Span, load,
    parse_events,
};

// ---------------------------------------------------------------------------
// Allocator that counts live bytes, their peak, and the number of allocations
// ---------------------------------------------------------------------------

struct Counting;

static LIVE: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);
static COUNT: AtomicU64 = AtomicU64::new(0);

fn grow(bytes: usize) {
    let live = LIVE.fetch_add(bytes as u64, Ordering::Relaxed) + bytes as u64;
    PEAK.fetch_max(live, Ordering::Relaxed);
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        COUNT.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as u64, Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LIVE.fetch_sub(layout.size() as u64, Ordering::Relaxed);
        grow(new_size);
        COUNT.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

// ---------------------------------------------------------------------------
// The flat AST
// ---------------------------------------------------------------------------

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
enum Kind {
    Scalar(ScalarStyle),
    Mapping(CollectionStyle),
    Sequence(CollectionStyle),
    Alias,
}

/// One node. A scalar or alias holds the range of its text in `Flat::text`
/// in `a` and `b`; a collection holds its first child and its child count.
/// The children of a mapping alternate between key and value.
#[derive(Clone, Copy)]
struct FlatNode {
    loc: Span,
    a: u32,
    b: u32,
    next: u32,
    meta: u32,
    tag: u16,
    kind: Kind,
}

/// The rare fields of a node.
struct Meta {
    anchor: (u32, u32),
    anchor_loc: Option<Span>,
    tag_loc: Option<Span>,
}

struct FlatDoc {
    root: u32,
    version: Option<(u8, u8)>,
    tag_directives: Vec<(String, String)>,
    explicit_start: bool,
    explicit_end: bool,
}

struct Flat {
    nodes: Vec<FlatNode>,
    /// The text of every scalar, alias and anchor, one after the other.
    text: String,
    /// Tag 0 is "no tag".
    tags: Vec<String>,
    metas: Vec<Meta>,
    /// Each comment's span and the node that came before it.
    comments: Vec<(Span, u32)>,
    docs: Vec<FlatDoc>,
    line_index: LineIndex,
}

impl Flat {
    fn put_text(&mut self, s: &str) -> (u32, u32) {
        let start = self.text.len() as u32;
        self.text.push_str(s);
        (start, s.len() as u32)
    }

    fn text_of(&self, node: &FlatNode) -> &str {
        &self.text[node.a as usize..(node.a + node.b) as usize]
    }
}

struct Tags {
    by_name: HashMap<String, u16>,
    /// The tags the schema resolves to are static strings: found by address.
    resolved: Vec<(*const u8, u16)>,
}

impl Tags {
    fn intern(&mut self, names: &mut Vec<String>, name: &str) -> u16 {
        if let Some(&id) = self.by_name.get(name) {
            return id;
        }
        let id = names.len() as u16;
        names.push(name.to_owned());
        self.by_name.insert(name.to_owned(), id);
        id
    }

    fn intern_resolved(&mut self, names: &mut Vec<String>, name: &'static str) -> u16 {
        let ptr = name.as_ptr();
        if let Some(&(_, id)) = self.resolved.iter().find(|(p, _)| *p == ptr) {
            return id;
        }
        let id = self.intern(names, name);
        self.resolved.push((ptr, id));
        id
    }
}

fn load_flat(input: &str) -> Result<Flat, String> {
    let mut flat = Flat {
        nodes: Vec::new(),
        text: String::new(),
        tags: vec![String::new()],
        metas: Vec::new(),
        comments: Vec::new(),
        docs: Vec::new(),
        line_index: LineIndex::new(input),
    };
    let mut tags = Tags {
        by_name: HashMap::new(),
        resolved: Vec::new(),
    };
    // Each open collection and its last child so far.
    let mut open: Vec<(u32, u32)> = Vec::new();
    let mut anchors: HashMap<&str, u32> = HashMap::new();
    let mut last_node = NONE;

    for item in parse_events(input) {
        let (event, span) = item.map_err(|e| e.to_string())?;
        let (kind, text, meta) = match event {
            Event::StreamStart | Event::StreamEnd => continue,
            Event::DocumentStart {
                explicit,
                version,
                tag_directives,
            } => {
                anchors.clear();
                flat.docs.push(FlatDoc {
                    root: NONE,
                    version,
                    tag_directives,
                    explicit_start: explicit,
                    explicit_end: false,
                });
                continue;
            }
            Event::DocumentEnd { explicit } => {
                if let Some(doc) = flat.docs.last_mut() {
                    doc.explicit_end = explicit;
                }
                continue;
            }
            Event::Comment { .. } => {
                flat.comments.push((span, last_node));
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => {
                let (id, _) = open.pop().ok_or("unbalanced end")?;
                flat.nodes[id as usize].loc.end = span.end;
                last_node = id;
                continue;
            }
            Event::Alias { name } => {
                if !anchors.contains_key(name) {
                    return Err(format!("unknown alias {name}"));
                }
                (Kind::Alias, Some(flat.put_text(name)), None)
            }
            Event::Scalar { value, style, meta } => {
                (Kind::Scalar(style), Some(flat.put_text(&value)), meta)
            }
            Event::SequenceStart { style, meta } => (Kind::Sequence(style), None, meta),
            Event::MappingStart { style, meta } => (Kind::Mapping(style), None, meta),
        };

        let id = flat.nodes.len() as u32;
        let mut tag = 0;
        let mut meta_id = NONE;
        if let Some(m) = meta {
            if let Some(name) = &m.tag {
                tag = tags.intern(&mut flat.tags, name);
            }
            let anchor = m.anchor.map_or((0, 0), |name| {
                anchors.insert(name, id);
                flat.put_text(name)
            });
            meta_id = flat.metas.len() as u32;
            flat.metas.push(Meta {
                anchor,
                anchor_loc: m.anchor_loc,
                tag_loc: m.tag_loc,
            });
        }
        if let (Kind::Scalar(style), 0, Some((start, len))) = (kind, tag, text) {
            let value = &flat.text[start as usize..(start + len) as usize];
            if let Ok(Some(resolved)) = resolve_scalar(Schema::Core, style, value, None) {
                tag = tags.intern_resolved(&mut flat.tags, resolved.as_str());
            }
        }
        let (a, b) = text.unwrap_or((NONE, 0));
        flat.nodes.push(FlatNode {
            loc: span,
            a,
            b,
            next: NONE,
            meta: meta_id,
            tag,
            kind,
        });

        if let Some((parent, last)) = open.last_mut() {
            if *last == NONE {
                flat.nodes[*parent as usize].a = id;
            } else {
                flat.nodes[*last as usize].next = id;
            }
            flat.nodes[*parent as usize].b += 1;
            *last = id;
        } else if let Some(doc) = flat.docs.last_mut() {
            doc.root = id;
        }
        if matches!(kind, Kind::Sequence(_) | Kind::Mapping(_)) {
            open.push((id, NONE));
        } else {
            last_node = id;
        }
    }
    if !open.is_empty() {
        return Err("unclosed collection".to_owned());
    }
    Ok(flat)
}

// ---------------------------------------------------------------------------
// Variant: the children of a collection lie next to each other
// ---------------------------------------------------------------------------

/// One node of the variant. A collection holds the index of its first child
/// in `a` and its child count in `b`; its children are `nodes[a..a + b]`.
#[derive(Clone, Copy)]
struct RangeNode {
    loc: Span,
    a: u32,
    b: u32,
    meta: u32,
    tag: u16,
    kind: Kind,
}

struct Ranges {
    nodes: Vec<RangeNode>,
    text: String,
    tags: Vec<String>,
    metas: Vec<Meta>,
    comments: Vec<Span>,
    docs: Vec<FlatDoc>,
    line_index: LineIndex,
}

fn put(text: &mut String, s: &str) -> (u32, u32) {
    let start = text.len() as u32;
    text.push_str(s);
    (start, s.len() as u32)
}

/// A node waits in `pending` until its parent ends; then the parent's
/// children move to `nodes` in one piece. The tree is stored children first.
fn load_ranges(input: &str) -> Result<Ranges, String> {
    let mut out = Ranges {
        nodes: Vec::new(),
        text: String::new(),
        tags: vec![String::new()],
        metas: Vec::new(),
        comments: Vec::new(),
        docs: Vec::new(),
        line_index: LineIndex::new(input),
    };
    let mut tags = Tags {
        by_name: HashMap::new(),
        resolved: Vec::new(),
    };
    let mut pending: Vec<RangeNode> = Vec::new();
    // The place in `pending` of each open collection.
    let mut open: Vec<usize> = Vec::new();
    let mut anchors: HashMap<&str, ()> = HashMap::new();

    for item in parse_events(input) {
        let (event, span) = item.map_err(|e| e.to_string())?;
        let (kind, text, meta) = match event {
            Event::StreamStart | Event::StreamEnd => continue,
            Event::DocumentStart {
                explicit,
                version,
                tag_directives,
            } => {
                anchors.clear();
                out.docs.push(FlatDoc {
                    root: NONE,
                    version,
                    tag_directives,
                    explicit_start: explicit,
                    explicit_end: false,
                });
                continue;
            }
            Event::DocumentEnd { explicit } => {
                if let Some(root) = pending.pop() {
                    let id = out.nodes.len() as u32;
                    out.nodes.push(root);
                    if let Some(doc) = out.docs.last_mut() {
                        doc.root = id;
                        doc.explicit_end = explicit;
                    }
                }
                continue;
            }
            Event::Comment { .. } => {
                out.comments.push(span);
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => {
                let at = open.pop().ok_or("unbalanced end")?;
                let first = out.nodes.len() as u32;
                let count = (pending.len() - at - 1) as u32;
                out.nodes.extend(pending.drain(at + 1..));
                let node = &mut pending[at];
                node.loc.end = span.end;
                node.a = first;
                node.b = count;
                continue;
            }
            Event::Alias { name } => {
                if !anchors.contains_key(name) {
                    return Err(format!("unknown alias {name}"));
                }
                (Kind::Alias, Some(put(&mut out.text, name)), None)
            }
            Event::Scalar { value, style, meta } => {
                (Kind::Scalar(style), Some(put(&mut out.text, &value)), meta)
            }
            Event::SequenceStart { style, meta } => (Kind::Sequence(style), None, meta),
            Event::MappingStart { style, meta } => (Kind::Mapping(style), None, meta),
        };

        let mut tag = 0;
        let mut meta_id = NONE;
        if let Some(m) = meta {
            if let Some(name) = &m.tag {
                tag = tags.intern(&mut out.tags, name);
            }
            let anchor = m.anchor.map_or((0, 0), |name| {
                anchors.insert(name, ());
                put(&mut out.text, name)
            });
            meta_id = out.metas.len() as u32;
            out.metas.push(Meta {
                anchor,
                anchor_loc: m.anchor_loc,
                tag_loc: m.tag_loc,
            });
        }
        if let (Kind::Scalar(style), 0, Some((start, len))) = (kind, tag, text) {
            let value = &out.text[start as usize..(start + len) as usize];
            if let Ok(Some(resolved)) = resolve_scalar(Schema::Core, style, value, None) {
                tag = tags.intern_resolved(&mut out.tags, resolved.as_str());
            }
        }
        let (a, b) = text.unwrap_or((NONE, 0));
        if matches!(kind, Kind::Sequence(_) | Kind::Mapping(_)) {
            open.push(pending.len());
        }
        pending.push(RangeNode {
            loc: span,
            a,
            b,
            meta: meta_id,
            tag,
            kind,
        });
    }
    if !open.is_empty() || !pending.is_empty() {
        return Err("unclosed collection".to_owned());
    }
    Ok(out)
}

fn walk_range_node(ranges: &Ranges, node: &RangeNode, nodes: &mut usize, bytes: &mut usize) {
    *nodes += 1;
    match node.kind {
        Kind::Scalar(_) | Kind::Alias => *bytes += node.b as usize,
        Kind::Sequence(_) | Kind::Mapping(_) => {
            for child in &ranges.nodes[node.a as usize..(node.a + node.b) as usize] {
                walk_range_node(ranges, child, nodes, bytes);
            }
        }
    }
}

fn walk_ranges(ranges: &Ranges) -> (usize, usize) {
    let (mut nodes, mut bytes) = (0, 0);
    for doc in &ranges.docs {
        if doc.root != NONE {
            walk_range_node(
                ranges,
                &ranges.nodes[doc.root as usize],
                &mut nodes,
                &mut bytes,
            );
        }
    }
    (nodes, bytes)
}

// ---------------------------------------------------------------------------
// A consumer: visit every node and add up the length of the scalar text
// ---------------------------------------------------------------------------

fn walk_tree(node: &Node<Span>, nodes: &mut usize, bytes: &mut usize) {
    *nodes += 1;
    match node {
        Node::Scalar { value, .. } => *bytes += value.len(),
        Node::Alias { name, .. } => *bytes += name.len(),
        Node::Sequence { items, .. } => {
            for item in items {
                walk_tree(item, nodes, bytes);
            }
        }
        Node::Mapping { entries, .. } => {
            for (key, value) in entries {
                walk_tree(key, nodes, bytes);
                walk_tree(value, nodes, bytes);
            }
        }
    }
}

fn walk_docs(docs: &[Document<Span>]) -> (usize, usize) {
    let (mut nodes, mut bytes) = (0, 0);
    for doc in docs {
        walk_tree(&doc.root, &mut nodes, &mut bytes);
    }
    (nodes, bytes)
}

/// Walks the flat AST from each root through the child links, without
/// recursion, as a consumer would that needs the structure.
fn walk_flat(flat: &Flat) -> (usize, usize) {
    let (mut nodes, mut bytes) = (0, 0);
    let mut todo: Vec<u32> = Vec::new();
    for doc in &flat.docs {
        if doc.root != NONE {
            todo.push(doc.root);
        }
        while let Some(id) = todo.pop() {
            let node = &flat.nodes[id as usize];
            nodes += 1;
            if node.next != NONE {
                todo.push(node.next);
            }
            match node.kind {
                Kind::Scalar(_) | Kind::Alias => bytes += flat.text_of(node).len(),
                Kind::Sequence(_) | Kind::Mapping(_) => {
                    if node.b > 0 {
                        todo.push(node.a);
                    }
                }
            }
        }
    }
    (nodes, bytes)
}

// ---------------------------------------------------------------------------
// Measurement
// ---------------------------------------------------------------------------

/// The shortest of many runs: the least disturbed one.
fn best_time(mut run: impl FnMut()) -> Duration {
    let mut best = Duration::MAX;
    let started = Instant::now();
    let mut runs = 0;
    while runs < 20 || (started.elapsed() < Duration::from_millis(700) && runs < 20_000) {
        let t = Instant::now();
        run();
        best = best.min(t.elapsed());
        runs += 1;
    }
    best
}

struct Memory {
    retained: u64,
    peak: u64,
    allocations: u64,
}

fn memory_of<T>(build: impl FnOnce() -> T) -> Memory {
    let live = LIVE.load(Ordering::Relaxed);
    PEAK.store(live, Ordering::Relaxed);
    let count = COUNT.load(Ordering::Relaxed);
    let value = build();
    let memory = Memory {
        retained: LIVE.load(Ordering::Relaxed) - live,
        peak: PEAK.load(Ordering::Relaxed) - live,
        allocations: COUNT.load(Ordering::Relaxed) - count,
    };
    drop(value);
    memory
}

fn micros(d: Duration) -> f64 {
    d.as_secs_f64() * 1e6
}

fn main() {
    println!(
        "size_of: Node = {} bytes, FlatNode = {} bytes, RangeNode = {} bytes",
        size_of::<Node<Span>>(),
        size_of::<FlatNode>(),
        size_of::<RangeNode>()
    );
    let cases: Vec<(&str, String)> = vec![
        ("tiny_100B", fixtures::tiny()),
        ("medium_10KB", fixtures::medium()),
        ("large_100KB", fixtures::large()),
        ("huge_1MB", fixtures::huge()),
        ("realistic", fixtures::realistic()),
        ("kubernetes", fixtures::kubernetes_deployment()),
        ("block_heavy_100KB", fixtures::block_heavy(100_000)),
        ("flow_heavy_100KB", fixtures::flow_heavy(100_000)),
        ("scalar_heavy_100KB", fixtures::scalar_heavy(100_000)),
    ];
    println!(
        "case | nodes | events us | load us | linked us | ranges us | walk tree us | walk linked us | \
         walk ranges us | tree retained | linked retained | ranges retained | ranges peak | ranges allocs"
    );
    for (name, input) in &cases {
        let docs = load(input).expect("the fixture loads");
        let flat = load_flat(input).expect("the fixture loads flat");
        let tree_walk = walk_docs(&docs);
        let flat_walk = walk_flat(&flat);
        assert_eq!(
            tree_walk, flat_walk,
            "{name}: both ASTs hold the same nodes and text"
        );
        assert_eq!(
            flat_walk.0,
            flat.nodes.len(),
            "{name}: every flat node is reachable"
        );
        let ranges = load_ranges(input).expect("the fixture loads as ranges");
        assert_eq!(
            tree_walk,
            walk_ranges(&ranges),
            "{name}: the ranges hold the same nodes and text"
        );
        assert_eq!(
            tree_walk.0,
            ranges.nodes.len(),
            "{name}: every range node is reachable"
        );
        black_box((
            ranges.metas.len(),
            ranges.nodes.iter().map(|n| (n.loc, n.meta, n.tag)).count(),
            &ranges.comments,
            &ranges.tags,
            &ranges.text,
            &ranges.line_index,
        ));
        // Touch the fields no measurement reads, so that the compiler keeps them.
        black_box((
            flat.metas
                .iter()
                .map(|m| (m.anchor, m.anchor_loc, m.tag_loc))
                .count(),
            flat.docs
                .iter()
                .map(|d| {
                    (
                        d.version,
                        &d.tag_directives,
                        d.explicit_start,
                        d.explicit_end,
                    )
                })
                .count(),
            flat.nodes.iter().map(|n| (n.loc, n.meta, n.tag)).count(),
            &flat.comments,
            &flat.tags,
            &flat.line_index,
        ));

        let events = best_time(|| {
            for item in parse_events(black_box(input)) {
                black_box(item.is_ok());
            }
        });
        let tree = best_time(|| {
            black_box(load(black_box(input)).is_ok());
        });
        let flat_time = best_time(|| {
            black_box(load_flat(black_box(input)).is_ok());
        });
        let walk_tree_time = best_time(|| {
            black_box(walk_docs(black_box(&docs)));
        });
        let walk_flat_time = best_time(|| {
            black_box(walk_flat(black_box(&flat)));
        });
        let ranges_time = best_time(|| {
            black_box(load_ranges(black_box(input)).is_ok());
        });
        let walk_ranges_time = best_time(|| {
            black_box(walk_ranges(black_box(&ranges)));
        });
        drop(docs);
        drop(flat);
        drop(ranges);
        let ranges_memory = memory_of(|| load_ranges(input));
        let tree_memory = memory_of(|| load(input));
        let flat_memory = memory_of(|| load_flat(input));

        println!(
            "{name} | {} | {:.1} | {:.1} | {:.1} | {:.1} | {:.2} | {:.2} | {:.2} | {} | {} | {} | {} | {}",
            tree_walk.0,
            micros(events),
            micros(tree),
            micros(flat_time),
            micros(ranges_time),
            micros(walk_tree_time),
            micros(walk_flat_time),
            micros(walk_ranges_time),
            tree_memory.retained,
            flat_memory.retained,
            ranges_memory.retained,
            ranges_memory.peak,
            ranges_memory.allocations,
        );
    }
}
