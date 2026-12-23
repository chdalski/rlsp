// SPDX-License-Identifier: MIT

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{LineIndex, Span};
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, Range};

use crate::lsp_util::span_to_lsp;
use crate::mapping_keys::MappingKeys;
use crate::schema::ParsedSchema;
use crate::schema::pattern::WORK_PER_STEP;
use crate::server::YamlVersion;

use super::support::{make_diagnostic, may_equal_one_of};
use rlsp_yaml_parser::Schema;

/// Steps every run may spend regardless of document size.
pub(super) const STEP_FLOOR: usize = 40_000;

/// Steps granted per YAML node in the run's documents. Bounds the work a schema
/// can multiply onto each node, which keeps total work linear in document size.
pub(super) const STEPS_PER_NODE: usize = 64;

/// Upper bound on the budget of any run, so a huge document cannot scale it
/// without limit.
pub(super) const STEP_CEILING: usize = 5_000_000;

/// Steps that scanning `work` units costs.
pub(super) const fn work_steps(work: usize) -> usize {
    work / WORK_PER_STEP
}

/// Most diagnostics a run returns. Reaching it ends the run early, like running
/// out of steps, so a hostile schema cannot flood the client with diagnostics.
pub(super) const MAX_DIAGNOSTICS: usize = 10_000;

/// Validation steps a run may spend, shared by everything the run does.
///
/// A step is one entry into `validate_node`, one schema node visited by the
/// `collect_evaluated_*` helpers, one use of a schema pattern (per
/// `REGEX_BYTES_PER_STEP` bytes of pattern), or `WORK_PER_STEP` units of work
/// scanning input, such as the comparisons of a `uniqueItems` check.
/// The first refused spend marks the budget exhausted for good: whatever the
/// run computes afterwards is cut short, and callers must not read a cut-short
/// result as a pass.
pub(super) struct Budget {
    limit: usize,
    spent: Cell<usize>,
    exhausted: Cell<bool>,
    /// Schema patterns this run has paid the compile price of.
    paid_patterns: RefCell<HashSet<String>>,
    /// `format: regex` document values this run has compiled, with whether each
    /// is valid and the steps its compilation was priced at.
    regex_values: RefCell<HashMap<String, (bool, usize)>>,
}

impl Budget {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            limit,
            spent: Cell::new(0),
            exhausted: Cell::new(false),
            paid_patterns: RefCell::new(HashSet::new()),
            regex_values: RefCell::new(HashMap::new()),
        }
    }

    pub(super) fn has_paid_for_pattern(&self, pattern: &str) -> bool {
        self.paid_patterns.borrow().contains(pattern)
    }

    pub(super) fn note_paid_for_pattern(&self, pattern: &str) {
        if !self.has_paid_for_pattern(pattern) {
            self.paid_patterns.borrow_mut().insert(pattern.to_string());
        }
    }

    pub(super) fn recall_regex_value(&self, value: &str) -> Option<(bool, usize)> {
        self.regex_values.borrow().get(value).copied()
    }

    pub(super) fn remember_regex_value(&self, value: &str, outcome: (bool, usize)) {
        self.regex_values
            .borrow_mut()
            .insert(value.to_string(), outcome);
    }

    /// Take `steps` from the budget. Returns `false` and marks the budget
    /// exhausted when fewer than `steps` remain.
    pub(super) fn spend(&self, steps: usize) -> bool {
        match self.spent.get().checked_add(steps) {
            Some(total) if total <= self.limit => {
                self.spent.set(total);
                true
            }
            _ => {
                self.exhaust();
                false
            }
        }
    }

    /// Take the steps that scanning `work` units costs. Returns `false` and
    /// marks the budget exhausted when they do not remain.
    pub(super) fn spend_work(&self, work: usize) -> bool {
        self.spend(work_steps(work))
    }

    /// Stop the run: every later spend is refused.
    pub(super) fn exhaust(&self) {
        self.spent.set(self.limit);
        self.exhausted.set(true);
    }

    /// Whether a spend was ever refused.
    pub(super) const fn is_exhausted(&self) -> bool {
        self.exhausted.get()
    }

    /// Steps spent so far.
    #[cfg(test)]
    pub(super) const fn spent(&self) -> usize {
        self.spent.get()
    }
}

/// Step budget for validating `docs`: a fixed floor plus a fixed number of steps
/// per unit of document weight (see `node_weight`), capped at `STEP_CEILING`.
pub(super) fn step_budget(docs: &[Document<Span>]) -> usize {
    let nodes = docs
        .iter()
        .map(|doc| node_weight(&doc.root))
        .fold(0_usize, usize::saturating_add);
    nodes
        .saturating_mul(STEPS_PER_NODE)
        .saturating_add(STEP_FLOOR)
        .min(STEP_CEILING)
}

/// Weight of the tree rooted at `node`, mapping keys included: one per node,
/// plus the steps a scalar's text costs to scan, so a large string brings the
/// steps its checks need.
pub(super) fn node_weight(node: &Node<Span>) -> usize {
    match node {
        Node::Scalar { value, .. } => work_steps(value.len()).saturating_add(1),
        Node::Alias { .. } => 1,
        Node::Mapping { entries, .. } => entries
            .iter()
            .map(|(key, value)| node_weight(key).saturating_add(node_weight(value)))
            .fold(1, usize::saturating_add),
        Node::Sequence { items, .. } => {
            items.iter().map(node_weight).fold(1, usize::saturating_add)
        }
    }
}

/// Whether the walk reports every diagnostic or only decides pass/fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// Record every diagnostic.
    Report,
    /// The caller reads only whether any diagnostic was recorded, so
    /// validation stops at the first one.
    Probe,
}

/// Whether the walk is at a mapping key that `propertyNames` checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyWalk {
    /// At no such key, and inside none.
    Outside,
    /// At a key that is a scalar. A scalar has no nodes inside it, so the
    /// node being validated is the key itself.
    Scalar,
    /// At a key that is a collection or an alias, or at a node inside one.
    Other,
}

/// What the aliases of one document refer to.
///
/// The walk holds it behind this trait and not as [`MappingKeys`], whose
/// lifetime a probe could not shorten.
pub(super) trait Targets {
    /// The node an alias `name` that starts at `alias_start` refers to.
    fn target_of(&self, name: &str, alias_start: u32) -> Option<&Node<Span>>;
}

impl Targets for MappingKeys<'_> {
    fn target_of(&self, name: &str, alias_start: u32) -> Option<&Node<Span>> {
        MappingKeys::target_of(self, name, alias_start)
    }
}

/// Shared per-call context threaded through the validation walk.
///
/// Bundles the parameters that every helper needs — the diagnostic accumulator,
/// the `format_validation` flag, the `schema` the document was read with,
/// the step `budget`, the reporting `mode`, and the parsed schema that
/// resolves reference nodes — so individual helpers do not need many arguments.
pub(super) struct Ctx<'a> {
    pub(super) diagnostics: &'a mut Vec<Diagnostic>,
    pub(super) format_validation: bool,
    /// The schema that typed the scalars of the document being validated;
    /// it gives their values, and the YAML version the diagnostics name.
    pub(super) schema: Schema,
    /// Positions of the text the walk's nodes come from. Private: every range
    /// of a diagnostic comes from [`Ctx::range_of`].
    idx: &'a LineIndex,
    /// Where every diagnostic of this walk stands, when its nodes are not
    /// nodes of the document at their own place: the string that holds
    /// embedded content, or the alias in a key whose target is walked. Such a
    /// walk reports no diagnostic that explains what a YAML version reads,
    /// since no quick fix can rewrite the text there: in content it is not
    /// text of the document, and through an alias the fix would rewrite the
    /// anchored node, not the key.
    reported_at: Option<Range>,
    /// What the aliases of the document being validated refer to. Private:
    /// [`Ctx::target_of`] asks, for an alias in a checked key only.
    targets: &'a dyn Targets,
    pub(super) budget: &'a Budget,
    /// Resolves the reference nodes of the schema being validated against.
    pub(super) parsed: &'a ParsedSchema,
    pub(super) mode: Mode,
    /// How many embedded documents (`contentSchema`) enclose the node being
    /// validated; bounded by `MAX_CONTENT_DEPTH`, so a schema that reaches
    /// `contentSchema` through a cycle ends.
    pub(super) content_depth: usize,
    /// Set when this walk skipped a check it could not finish (depth limit,
    /// or a `collect_evaluated_*` scan the budget cut short). A probe that
    /// records no diagnostic but is undecided has not passed.
    pub(super) undecided: bool,
    /// Whether the node being validated is a key that `propertyNames`
    /// checks, or lies inside one. Private: [`Ctx::enter_key`] sets it and
    /// [`Ctx::leave_key`] restores it.
    key_walk: KeyWalk,
}

impl<'a> Ctx<'a> {
    pub(super) const fn new(
        diagnostics: &'a mut Vec<Diagnostic>,
        format_validation: bool,
        schema: Schema,
        idx: &'a LineIndex,
        targets: &'a dyn Targets,
        budget: &'a Budget,
        parsed: &'a ParsedSchema,
    ) -> Self {
        Self {
            diagnostics,
            format_validation,
            schema,
            idx,
            reported_at: None,
            targets,
            budget,
            parsed,
            mode: Mode::Report,
            content_depth: 0,
            undecided: false,
            key_walk: KeyWalk::Outside,
        }
    }

    /// Starts the walk of `key`, a mapping key that `propertyNames` checks.
    /// Returns what [`Ctx::leave_key`] takes when that walk is over: a key
    /// can stand inside a key.
    pub(super) const fn enter_key(&mut self, key: &Node<Span>) -> KeyWalk {
        let around = self.key_walk;
        self.key_walk = match key {
            Node::Scalar { .. } => KeyWalk::Scalar,
            Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => KeyWalk::Other,
        };
        around
    }

    /// Ends the walk of a key: the walk is where it was before
    /// [`Ctx::enter_key`], which returned `around`.
    pub(super) const fn leave_key(&mut self, around: KeyWalk) {
        self.key_walk = around;
    }

    /// Whether the node being validated is a key that `propertyNames`
    /// checks, or lies inside one.
    pub(super) const fn is_in_a_checked_key(&self) -> bool {
        !matches!(self.key_walk, KeyWalk::Outside)
    }

    /// Whether `node`, whose JSON value is not known, fails an `enum` or
    /// `const` of `values`.
    ///
    /// A node that is no part of a checked key is not compared, as before.
    /// In a key that `propertyNames` checks, the node fails where no listed
    /// value has its JSON type; where one has, nothing is known, and the walk
    /// is marked undecided so that a tried schema does not read the silence
    /// as a pass.
    pub(super) fn fails_without_a_value(
        &mut self,
        node: &Node<Span>,
        values: &[serde_json::Value],
    ) -> bool {
        if !self.is_in_a_checked_key() {
            return false;
        }
        let may_be_listed = may_equal_one_of(node, values);
        self.undecided |= may_be_listed;
        !may_be_listed
    }

    /// Whether the node being validated is itself a scalar key that
    /// `propertyNames` checks.
    pub(super) const fn is_at_a_scalar_key(&self) -> bool {
        matches!(self.key_walk, KeyWalk::Scalar)
    }

    /// The YAML version the document being validated was read with.
    pub(super) const fn yaml_version(&self) -> YamlVersion {
        YamlVersion::of_schema(self.schema)
    }

    /// The range a diagnostic about the node at `loc` gets: the node's own,
    /// or the one range of a walk whose diagnostics all stand in one place.
    pub(super) fn range_of(&self, loc: Span) -> Range {
        self.reported_at
            .unwrap_or_else(|| span_to_lsp(loc, self.idx))
    }

    /// Whether this walk reports the diagnostics that explain what a YAML
    /// version reads in a scalar. A walk whose diagnostics all stand in one
    /// place reports the ordinary diagnostic of the keyword in their stead.
    pub(super) const fn explains_versions(&self) -> bool {
        self.reported_at.is_none()
    }

    /// The node that the alias `name` at `loc` refers to, a node of the
    /// document being validated; `None` where no anchor of that name stands
    /// before the alias.
    pub(super) fn target_of(&self, name: &str, loc: Span) -> Option<&'a Node<Span>> {
        self.targets.target_of(name, loc.start)
    }

    /// Starts the walk of the node an alias at `alias` refers to: every
    /// diagnostic of that walk stands on the alias, or where this walk's
    /// already stand. Returns what [`Ctx::leave_target`] takes when that walk
    /// is over.
    pub(super) fn enter_target(&mut self, alias: Span) -> Option<Range> {
        let around = self.reported_at;
        self.reported_at = Some(self.range_of(alias));
        around
    }

    /// Ends the walk of an alias's target: diagnostics stand where they stood
    /// before [`Ctx::enter_target`], which returned `around`.
    pub(super) const fn leave_target(&mut self, around: Option<Range>) {
        self.reported_at = around;
    }

    /// A context that only decides whether a schema passes on a node of this
    /// walk: it records into `scratch` and stops at the first diagnostic.
    pub(super) const fn probe<'s>(&'s self, scratch: &'s mut Vec<Diagnostic>) -> Ctx<'s> {
        Ctx {
            diagnostics: scratch,
            format_validation: self.format_validation,
            schema: self.schema,
            idx: self.idx,
            reported_at: self.reported_at,
            targets: self.targets,
            budget: self.budget,
            parsed: self.parsed,
            mode: Mode::Probe,
            content_depth: self.content_depth,
            undecided: false,
            // A probe tries a schema on a node of this walk.
            key_walk: self.key_walk,
        }
    }

    /// A context for one document of the content embedded in the string at
    /// `holder`, a node of this walk. Its diagnostics stand on that string,
    /// or where this walk's already stand: of nested content, the outermost
    /// string. Its aliases refer to the anchors of the content, which
    /// `targets` holds.
    pub(super) fn for_content<'s>(
        &'s mut self,
        holder: Span,
        content: &'s Document<Span>,
        targets: &'s dyn Targets,
    ) -> Ctx<'s> {
        Ctx {
            reported_at: Some(self.range_of(holder)),
            diagnostics: &mut *self.diagnostics,
            format_validation: self.format_validation,
            schema: content.schema,
            idx: content.line_index(),
            targets,
            budget: self.budget,
            parsed: self.parsed,
            mode: self.mode,
            content_depth: self.content_depth + 1,
            undecided: false,
            // The content is a document of its own, not a part of a key.
            key_walk: KeyWalk::Outside,
        }
    }

    /// Records a diagnostic of this walk. `message` writes its text.
    ///
    /// A probe only asks whether the schema fails, so it keeps one diagnostic
    /// without a text and writes none: the text of a message can be as long
    /// as the schema makes it, and a probe can run once per alias.
    pub(super) fn report(
        &mut self,
        range: Range,
        severity: DiagnosticSeverity,
        code: &str,
        message: impl FnOnce() -> String,
    ) {
        match self.mode {
            Mode::Report => {
                self.diagnostics
                    .push(make_diagnostic(range, severity, code, message()));
            }
            Mode::Probe if self.diagnostics.is_empty() => {
                self.diagnostics
                    .push(make_diagnostic(range, severity, code, String::new()));
            }
            Mode::Probe => {}
        }
    }

    /// True once a probe has recorded a diagnostic: its outcome is decided.
    pub(super) const fn probe_decided(&self) -> bool {
        matches!(self.mode, Mode::Probe) && !self.diagnostics.is_empty()
    }
}
