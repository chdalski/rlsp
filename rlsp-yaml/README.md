# rlsp-yaml

A YAML language server implementing the [Language Server Protocol](https://microsoft.github.io/language-server-protocol/) using [tower-lsp](https://github.com/ebkalderon/tower-lsp) and [rlsp-yaml-parser](../rlsp-yaml-parser) for YAML parsing.

## Installation

```sh
cargo install rlsp-yaml
```

Prebuilt binaries for Linux, macOS, and Windows are available on [GitHub Releases](https://github.com/chdalski/rlsp/releases).

## Editor Setup

The server communicates over stdio using the LSP protocol. Point your editor's LSP client at the binary:

```sh
cargo build --release
# binary at target/release/rlsp-yaml
```

### Neovim

Neovim can hand the settings to the server in two ways. Both carry the same flat object, with the setting names of the [configuration reference](docs/configuration.md) at its top level.

**Through `settings`**, with `vim.lsp.config` and `vim.lsp.enable` (Neovim 0.11 and later). Neovim sends the table in a `workspace/didChangeConfiguration` notification right after the server has started:

```lua
vim.lsp.config("rlsp-yaml", {
  cmd = { "/path/to/rlsp-yaml" },
  filetypes = { "yaml" },
  settings = {
    customTags = { "!include", "!ref" },
    kubernetesVersion = "master",
    schemaStore = true,
    schemas = {
      ["https://json.schemastore.org/github-workflow"] = ".github/workflows/*.yml",
    },
    formatPrintWidth = 80,
    yamlVersion = "1.2",
  },
})
vim.lsp.enable("rlsp-yaml")
```

**Through `init_options`**, which Neovim sends as `initializationOptions` when it starts the server. The example uses `vim.lsp.start`, called for each YAML buffer; both fields work with either way of starting the server:

```lua
vim.api.nvim_create_autocmd("FileType", {
  pattern = "yaml",
  callback = function()
    vim.lsp.start({
      name = "rlsp-yaml",
      cmd = { "/path/to/rlsp-yaml" },
      -- One server per project: without a root, Neovim 0.10 starts a new
      -- server for every buffer.
      root_dir = vim.fs.root(0, ".git") or vim.fn.getcwd(),
      init_options = {
        customTags = { "!include", "!ref" },
        keyOrdering = false,
        kubernetesVersion = "master",
        schemaStore = true,
        formatValidation = true,
        schemas = {
          ["https://json.schemastore.org/github-workflow"] = ".github/workflows/*.yml",
        },
        formatPrintWidth = 80,
        formatSingleQuote = false,
        formatPreserveQuotes = false,
        formatRemoveUnneededQuotes = false,
        formatRemoveRedundantTags = false,
        httpProxy = "http://proxy.corp:8080",
      },
    })
  end,
})
```

Use one of the two. `init_options` is a field beside `settings`, not inside it: a table `settings = { init_options = { ... } }` reaches the server as one unknown setting named `init_options`, which it ignores, and the defaults apply. And each object the server receives replaces the one before as a whole, so with both fields set, the settings of `settings` apply and those of `init_options` are gone.

### VS Code

A dedicated extension is available at [`integrations/vscode/`](integrations/vscode/). It bundles the compiled `rlsp-yaml` binary and configures itself automatically — no manual setup required. Platform-specific VSIX packages are built by CI and attached to each release.

### Claude Code

A dedicated plugin is available at [`integrations/claude-code/`](integrations/claude-code/). It registers `rlsp-yaml` as a native LSP server so diagnostics and code navigation flow into Claude's context automatically. The plugin does not bundle a binary — install `rlsp-yaml` yourself (see the [plugin README](integrations/claude-code/README.md#installing-the-rlsp-yaml-binary) for per-platform instructions), then install the plugin via `/plugin marketplace add chdalski/rlsp` then `/plugin install rlsp-yaml@rlsp`, or load a local checkout with `claude --plugin-dir integrations/claude-code`.

### Helix

Add to `~/.config/helix/languages.toml`:

```toml
[language-server.rlsp-yaml]
command = "/path/to/rlsp-yaml"

[language-server.rlsp-yaml.config]
customTags = ["!include", "!ref"]
keyOrdering = false
kubernetesVersion = "master"
schemaStore = true
formatValidation = true
formatPrintWidth = 80
formatSingleQuote = false
formatPreserveQuotes = false
formatRemoveUnneededQuotes = false
formatRemoveRedundantTags = false
# httpProxy = "http://proxy.corp:8080"

[language-server.rlsp-yaml.config.schemas]
"https://json.schemastore.org/github-workflow" = ".github/workflows/*.yml"

[[language]]
name = "yaml"
language-servers = ["rlsp-yaml"]
```

### Zed

A dedicated Zed extension is available in the [Zed marketplace](https://zed.dev/extensions?query=rlsp-yaml). Search for `rlsp-yaml` and install — no manual server configuration required.

**Coexistence with other YAML language servers**

If the Red Hat `yaml-language-server` (or another YAML LSP) is also installed, tell Zed to use `rlsp-yaml` and disable the other one:

```json
{
  "languages": {
    "YAML": {
      "language_servers": ["rlsp-yaml", "!yaml-language-server"]
    }
  }
}
```

The leading `!` disables a language server that would otherwise activate by default. List any other YAML LSP names you want to suppress the same way.

**Alternative: manual LSP configuration**

If you prefer to point Zed at a locally installed binary, add to Zed settings (`~/.config/zed/settings.json` or project `.zed/settings.json`):

```json
{
  "lsp": {
    "rlsp-yaml": {
      "binary": {
        "path": "/path/to/rlsp-yaml"
      },
      "initialization_options": {
        "customTags": ["!include scalar", "!ref mapping"],
        "keyOrdering": false,
        "kubernetesVersion": "master",
        "schemaStore": true,
        "formatValidation": true,
        "formatPrintWidth": 80,
        "formatSingleQuote": false,
        "formatPreserveQuotes": false,
        "formatRemoveUnneededQuotes": false,
        "formatRemoveRedundantTags": false,
        "schemas": {
          "https://json.schemastore.org/github-workflow": ".github/workflows/*.yml"
        }
      }
    }
  },
  "languages": {
    "YAML": {
      "language_servers": ["rlsp-yaml"]
    }
  }
}
```

## Features

**Core editing support:**

- Hover information (with schema-aware descriptions and formatted examples)
- Completion (structural + schema-driven, with snippet support)
- Document symbols (outline view)
- Folding ranges
- Selection ranges (AST-based expand/shrink)
- On-type formatting (auto-indent after colons and block scalars)
- Rename symbol (anchors/aliases)
- Go-to-definition and find references (anchors/aliases)
- Document links (URL detection + `!include` file paths)
- Code actions (flow/block conversion, tab fix, unused anchor delete, duplicate key entry removal, marking a file as YAML 1.1, quoting a large integer key, quoted bool, block scalar, YAML 1.1 value quoting/conversion); offered to clients that announce `codeActionLiteralSupport`
- Code lens (schema title/URL at top of document)
- Semantic highlighting (keys, values, anchors, aliases, tags, comments)

**Validation:**

- YAML syntax errors
- Duplicate key detection
- Warning on a mapping key that is an integer too large for programs to read alike
- Unused anchor warnings
- Flow style warnings
- Key ordering enforcement (opt-in)
- Custom tag validation (workspace settings + modeline)
- JSON Schema validation (required properties, type checking, enum constraints)
- YAML 1.1 compatibility diagnostics (warns when values like `yes`/`no`/`0777`/`1_000`/`0o17` would be interpreted differently by 1.1 parsers; quick fixes to quote or convert; not in a document read as YAML 1.1, not for a value with a tag, and not on a mapping key that the schema names, see `yaml11KeysFollowSchema`)

**Schema support:**

- Schema association via modeline (`# yaml-language-server: $schema=<url>`)
- Schema association via workspace settings (`schemas` mapping of a schema URL to a glob or an array of globs, with `!` exclusions)
- Schema disable via `$schema=none` modeline
- HTTP schema fetching with caching and SSRF guards
- Deprecated property tagging in completions
- Multi-required snippet completion (inserts all missing required properties)
- Expected properties listed in diagnostic messages

**Infrastructure:**

- File watcher registration (reacts to external file changes)
- Workspace settings (`customTags`, `keyOrdering`, `schemas`)

## Configuration

Settings are configured through three mechanisms: modelines (per-document comments), workspace settings (passed via `initializationOptions` or `workspace/didChangeConfiguration`), and built-in defaults.

To use an external formatter instead of the built-in one, set `formatEnable: false` — see [docs/configuration.md](docs/configuration.md) for the full interop guide including the code-action print-width caveat. The formatter reads `.editorconfig` files by default (`max_line_length`, `end_of_line`, `insert_final_newline`); see the [.editorconfig support](docs/configuration.md#editorconfig-support) section for details and the `formatRespectEditorconfig` opt-out setting (default `true`).

See [docs/configuration.md](docs/configuration.md) for the full reference — workspace settings, modelines, validators, formatting, and schema fetching details.

## Architecture

Pure-function design: each feature module exports a function that takes text (and optionally parsed YAML or schema) and returns LSP types. The server layer (`server.rs`) handles document storage, schema caching, and delegates to these pure functions.

```text
src/
├── main.rs              # Binary entry point
├── lib.rs               # Module declarations
├── server.rs            # LSP Backend + LanguageServer trait impl
├── parser.rs            # YAML parsing (rlsp-yaml-parser)
├── document_store.rs    # In-memory document cache
├── schema.rs            # JSON Schema types, fetching, caching
├── schema_validation.rs # Schema-driven diagnostics
├── validators.rs        # Non-schema diagnostics (anchors, flow, keys)
├── completion.rs        # Completion provider
├── hover.rs             # Hover provider
├── symbols.rs           # Document symbols
├── references.rs        # Go-to-definition + find references
├── rename.rs            # Rename symbol
├── folding.rs           # Folding ranges
├── selection.rs         # Selection ranges
├── code_actions.rs      # Code actions
├── code_lens.rs         # Code lens
├── document_links.rs    # Document links / URL detection
├── on_type_formatting.rs # On-type formatting
└── semantic_tokens.rs   # Semantic highlighting
```

## Building

```sh
cargo build            # build
cargo test             # run all tests
cargo clippy           # lint (pedantic + nursery, zero warnings)
cargo fmt              # format
```

## License

[MIT](../LICENSE) — Christoph Dalski

## AI Note

Every line of source in this crate was authored, reviewed, and committed by AI agents
working through a multi-agent pipeline (planning, implementation, independent review,
and test/security advisors for high-risk tasks). The human role is designing the
architecture, rules, and review process; agents execute them. Conformance against the
YAML Test Suite is a measured acceptance criterion — not an aspiration — and any change
touching parser behaviour or untrusted input passes through formal test and security
advisor review before being merged.
