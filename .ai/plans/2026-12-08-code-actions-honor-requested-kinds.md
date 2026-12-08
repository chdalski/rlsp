**Repository:** root
**Status:** Completed (2026-12-08)
**Created:** 2026-12-08

# Code Actions Honor the Requested Kinds

## Goal

The `textDocument/codeAction` handler of `rlsp-yaml` answers every applicable action whatever
kinds the client asked for, so VS Code logs a warning on each diagnostic hover (GitHub issue
#115). The server answers only actions of a requested kind, tells clients which kinds it
provides, and offers code actions only to clients that can read the answer.

## Context

- **Specification:** LSP 3.17,
  <https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/>.
  Each task names the sections it rests on.
- **Terms:** a *literal client* is a client whose `initialize` request announces
  `textDocument.codeAction.codeActionLiteralSupport`. The *provided kinds* are the kinds of the
  actions the server can produce: `quickfix` and `refactor.rewrite`.
- **Key code:** the handler `code_action` and `initialize` in `rlsp-yaml/src/server.rs`; the
  producer `code_actions` and its helpers in `rlsp-yaml/src/editing/code_actions.rs`; the server
  tests in `rlsp-yaml/tests/lsp_lifecycle/`, where `code_actions.rs` holds the request helpers.
  `initialize` already reads the client capability `disabledSupport` and the handler already
  drops disabled actions by it; that is the pattern for both tasks.
- **Readers of the changed answers:** a client that sends `only` with entries gets fewer actions
  than before; a client that is no literal client sees no `codeActionProvider` any more; a
  literal client sees an object where it saw `true`.
- **Risk categories:** untrusted input from the client (the strings in `only`, the client
  capabilities); a behavior change that no test covered before this plan.

## Steps

- [x] Analyze issue #115 and the code it names
- [x] Consult the design advisor and the security engineer, and settle the open questions
- [x] Filter the answer by the requested kinds
- [x] Announce the provided kinds to literal clients and offer no code actions to other clients

## Tasks

### Task 1: Answer only actions of a requested kind

A request that names kinds gets only the actions whose kind a requested kind contains. This
closes the warning of issue #115. The issue's case is the document `config: {a: 1, b: 2}` with a
request over its `flowMap` diagnostic, which today answers "Convert flow mapping to block style"
of kind `refactor.rewrite` for `"only": ["quickfix"]`.

A *requested kind* is an entry of `CodeActionContext.only`; a request *names kinds* when `only`
is present and not empty.

Specification: LSP 3.17 "Code Action Request" — `CodeActionContext.only`, `CodeActionKind`
(with `Empty`), and `disabledSupport` of `CodeActionClientCapabilities`. It calls kinds "a
hierarchical list of identifiers separated by `.`" and does not spell out the comparison. VS
Code's `HierarchicalKind.contains`
(<https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/base/common/hierarchicalKind.ts>)
does, and this task follows it: a requested kind contains an action's kind when both are equal,
when the requested kind is the empty kind, or when the action's kind starts with the requested
kind followed by `.`. VS Code keeps an action only when a requested kind contains the action's
kind (`filtersAction` in `src/vs/editor/contrib/codeAction/common/types.ts` of the same
repository).

Review path: Security-Hybrid

- [x] Through the server, the issue's case with `"only": ["quickfix"]` answers no action of kind
      `refactor.rewrite`
- [x] Through the server, the issue's case with `"only": ["refactor"]` and with
      `"only": ["refactor.rewrite"]` answers "Convert flow mapping to block style"
- [x] Through the server, a request over a range that today answers actions of both provided
      kinds answers, with `"only": ["quickfix"]`, exactly its `quickfix` actions
- [x] A requested kind that is only a text prefix of an action's kind (`quick` for `quickfix`)
      or lies below it (`refactor.rewrite.x` for `refactor.rewrite`) does not select the action
- [x] The empty kind `""` as a requested kind selects every action
- [x] A request without `only` and a request with `"only": []` get the same answer as before
      this task; the existing code action tests pass with their assertions unchanged
- [x] A disabled action is answered only when the request selects its kind (it names no kinds,
      or a requested kind contains the action's kind) and the client announced `disabledSupport`
- [x] A request that names kinds selects no action without a kind
- [x] Through the server, a request with one very long requested kind and a request with very
      many requested kinds are answered
- [x] The kind comparison has unit tests for each case above
- [x] `rlsp-yaml/docs/feature-log.md` tells a user that a request that names kinds gets only
      actions of those kinds
- [x] Build, format, clippy, and tests pass

### Task 2: Announce the provided kinds and offer code actions only to literal clients

The answer to `initialize` tells a literal client which kinds the server provides. Any other
client may expect `Command`s only, and the server has no command to offer, so it gets no
`codeActionProvider`. VS Code and Zed are literal clients and keep their code actions
(`fillClientCapabilities` in `vscode-languageclient/lib/common/codeAction.js` of the VS Code
extension's dependencies; `code_action_literal_support` in `crates/lsp/src/lsp.rs` of
`zed-industries/zed`).

Specification: LSP 3.17 — the `codeActionProvider` entry of `ServerCapabilities`, which allows
`CodeActionOptions` for a literal client only; `CodeActionOptions.codeActionKinds`; and
`codeActionLiteralSupport` of `CodeActionClientCapabilities`.

Review path: Security-Hybrid

- [x] The answer to the `initialize` request of a literal client holds `codeActionProvider` with
      `codeActionKinds` equal to the provided kinds
- [x] The answer to an `initialize` request without `codeActionLiteralSupport` holds no
      `codeActionProvider`
- [x] The provided kinds are stated in one place
- [x] A test that reaches every producer in `rlsp-yaml/src/editing/code_actions/`, the disabled
      block-to-flow action included, fails when one of them answers an action whose kind is not
      among the provided kinds
- [x] A test pins that a `textDocument/codeAction` request from a client that is no literal
      client is still answered, and names the `codeActionLiteralSupport` clause of
      `CodeActionClientCapabilities` and the Decisions entry "Requests from a client that is no
      literal client"
- [x] No test asserts a code action capability that the server no longer sends
- [x] `rlsp-yaml/docs/feature-log.md` tells a user that code actions are offered only to clients
      that announce `codeActionLiteralSupport`, and why
- [x] A reader of `rlsp-yaml/README.md` can tell that code actions need a client that announces
      `codeActionLiteralSupport`
- [x] Build, format, clippy, and tests pass

## Decisions

- **Review path:** every task runs as Security-Hybrid. The plan changes answers that no test
  covered before it; each task adds tests that exercise the changed entry point.
- **Where the filter sits:** the handler filters the producer's result; the producer keeps its
  signature. Follows the pattern of the `disabledSupport` filter in `code_action`
  (`rlsp-yaml/src/server.rs`).
- **Kind comparison and provided kinds live with the code actions:** a pure function and the
  list in `rlsp-yaml/src/editing/code_actions.rs`, so both are tested without a server and the
  capability cannot drift from the producers.
- **`"only": []` means no filter:** the specification does not define an empty list. A client
  that meant "nothing" filters the answer itself, as the specification has clients do; a client
  that meant "no filter" would lose every action under the literal reading. Declined: answering
  nothing.
- **The empty kind selects every action:** it is the root of the hierarchy in VS Code's
  `HierarchicalKind.contains`.
- **An action without a kind:** a request that names kinds does not select it, as in VS Code's
  `filtersAction`; every producer sets a kind today. Demanded by the security assessment of
  Task 1, with the two criteria on such an action and on very long and very many requested
  kinds.
- **Requests from a client that is no literal client:** such a client is offered no code actions.
  When it sends `textDocument/codeAction` all the same, the handler still answers `CodeAction`
  literals, against the `codeActionLiteralSupport` clause of `CodeActionClientCapabilities` in
  "Code Action Request" (a client that does not announce it accepts only `Command` literals as
  the answer). The departure is kept: only a client that
  ignores the capabilities reaches it, and a refusal in the handler would make every server test
  that sends code actions announce literal support. Declined: refusing in the handler.
- **Feature log:** each task records its change, because a user sees both in the editor. Follows
  the scope note of `rlsp-yaml/docs/feature-log.md` and its entries for earlier defect fixes.

## Non-Goals

- Passing the requested kinds into `code_actions` so that producers of other kinds do not run:
  an optimization nobody measured, and it changes every call site of the producer.
- Updating the VS Code extension to `vscode-languageclient` 12 (separate plan).
- Releasing the VS Code extension that carries the fix.
