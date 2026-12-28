# Configuration

rlsp-yaml is configured through three mechanisms, listed from highest to lowest priority:

1. **Modelines** — per-document comments that override workspace settings
2. **Workspace settings** — passed via `initializationOptions` or `workspace/didChangeConfiguration`
3. **Defaults** — sensible built-in defaults when no configuration is provided

## Workspace Settings

Settings are passed as a JSON object via LSP `initializationOptions` at startup or `workspace/didChangeConfiguration` at runtime. Each update replaces the entire settings object. Both ways carry the same flat object, with the setting names at its top level; a wrapper object inside it, such as `init_options` inside a client's `settings`, is an [unknown key](#wrong-settings), and the settings in it are not read. The [README](../README.md#neovim) shows both ways for Neovim.

```json
{
  "customTags": ["!include", "!ref"],
  "keyOrdering": false,
  "kubernetesVersion": "master",
  "schemaStore": true,
  "formatEnable": true,
  "formatValidation": true,
  "formatPrintWidth": 80,
  "formatSingleQuote": false,
  "formatPreserveQuotes": false,
  "formatRemoveUnneededQuotes": false,
  "formatRemoveRedundantTags": false,
  "yamlVersion": "1.2",
  "yaml11KeysFollowSchema": true,
  "httpProxy": "http://proxy.corp:8080",
  "validate": true,
  "hover": true,
  "completion": true,
  "maxItemsComputed": 5000,
  "maxNestingDepth": 256,
  "schemas": {
    "https://json.schemastore.org/github-workflow": ".github/workflows/*.yml",
    "https://example.com/schema.json": ["deploy/**/*.yaml", "!deploy/legacy/*.yaml"]
  }
}
```

### Wrong settings

The server reads each setting on its own, so one wrong value does not affect the others:

- **A setting of the wrong type** (for example `"formatPrintWidth": "80"`, `"hover": "yes"`, or `"kubernetesVersion": 1.29`) takes its default. Strings are never converted to numbers or booleans, and a number must be a non-negative whole number. Because each update replaces the entire settings object, the setting does not keep the value from an earlier update.
- **A wrong entry in `customTags` or `schemas`** is dropped. The other entries apply. For `customTags`, a wrong entry is one that is not a string. For `schemas`, a wrong entry is one whose value is not a glob or an array of globs, or that breaks the limits or has no glob that includes files (see [`schemas`](#schemas)); the entry is dropped as a whole, never glob by glob. A `customTags` value that is not an array, or a `schemas` value that is not an object, takes its default.
- **A `null` value** counts as absent: the setting takes its default, silently.
- **Unknown keys** are ignored, silently.
- **A payload that is not a JSON object** changes nothing: at startup the defaults apply, and a `workspace/didChangeConfiguration` with `null` or any other non-object `settings` leaves the current settings in place.

Each rejected setting and each dropped entry produces one warning in the client log that names the setting, the entry (its index in `customTags`, its schema URL in `schemas`), the form it has to have, and the rejected value. A long text is cut after 32 characters, and an array or object is described by its size only. The value of `httpProxy` and `schemas` is never logged, because it can contain credentials; the warning gives only its type, and a schema URL in a warning has its credentials, query, and fragment removed. At most 20 warnings are sent per update, followed by one line that counts the rest.

### `customTags`

- **Type:** `string[]`
- **Default:** `[]` (empty — custom tag validation disabled)

A list of allowed YAML custom tag names. When non-empty, documents are validated against this list and unknown tags produce diagnostics.

Each entry is either a bare tag name or a tag name followed by a space and a type annotation:

```json
{
  "customTags": [
    "!include",
    "!include scalar",
    "!Ref mapping",
    "!Sub sequence"
  ]
}
```

**Type annotations** — when a tag entry ends with ` scalar`, ` mapping`, or ` sequence` (case-insensitive), the server checks that the tagged node's structure matches the declared type. A mismatch emits a `tagTypeMismatch` diagnostic. Tags without a type annotation suppress `unknownTag` diagnostics without any structure check. Both diagnostics mark the tag as it is written, not the value it tags.

| Entry | Tag name | Type check |
|-------|----------|------------|
| `"!include"` | `!include` | none |
| `"!include scalar"` | `!include` | node must be a scalar |
| `"!Ref mapping"` | `!Ref` | node must be a mapping |
| `"!Sub SEQUENCE"` | `!Sub` | node must be a sequence |

Unknown type words (e.g. `"!foo unknown"`) are treated as the entire tag name — no type annotation is parsed — preserving compatibility with entries that happen to contain a space.

This format is compatible with the [RedHat yaml-language-server](https://github.com/redhat-developer/yaml-language-server) `customTags` setting, so existing configurations can be reused unchanged.

Tags from the workspace setting are merged with any tags declared via modeline (see below). When both sources declare the same tag name, the modeline entry wins.

### `keyOrdering`

- **Type:** `boolean`
- **Default:** `false`

When enabled, the server warns if mapping keys are not in alphabetical order.

### `kubernetesVersion`

- **Type:** `string`
- **Default:** `"master"` (tracks the latest available schemas)

The Kubernetes cluster version used for automatic schema resolution. When a document contains root-level `apiVersion` and `kind` fields and no schema is configured via modeline or glob, the server fetches the corresponding schema from [yannh/kubernetes-json-schema](https://github.com/yannh/kubernetes-json-schema) using this version string. Only built-in Kubernetes API groups are auto-detected; custom resources go on to SchemaStore (see [Schema Resolution Priority](#schema-resolution-priority)).

Set this to match your cluster version to get accurate validation:

```json
{ "kubernetesVersion": "1.29.0" }
```

Accepted values are `"master"` (lowercase) and a version of three dot-separated numbers such as `"1.29.0"`, each with up to nine digits and without a leading `v`. Any other value, such as `"Master"`, `"v1.29.0"`, or `"1.29"`, is rejected, and so is a value that is not a string: the server uses `"master"` instead and writes a warning to the client log. The warning repeats each time the client sends settings while the value stays invalid. The VS Code extension marks such a value in the settings editor.

### `schemaStore`

- **Type:** `boolean`
- **Default:** `true`

Enable automatic schema association using the [SchemaStore](https://www.schemastore.org/) catalog. When enabled, the server fetches the SchemaStore catalog on first use and matches each YAML file's path against the catalog's `fileMatch` patterns. If a match is found, the corresponding schema is fetched and used for validation, completion, and hover.

A `fileMatch` pattern is read like a [`schemas`](#schemas) glob, as in yaml-language-server: it matches at any directory level from the start of a path segment, so `docker-compose.yml` and `.gitlab-ci.yml` match in any directory, a leading `!` makes it an exclusion, and one leading `/` is removed. The patterns that name a JSON file, those ending in `.json`, `.jsonc`, or `.json5` (compared case-sensitively), are ignored; every other pattern applies, whether or not it names a YAML file. An entry applies to a document when one of its remaining patterns matches the document's path and none of its exclusions does. When several entries apply, the first one in the catalog's order wins.

Two things differ from a `schemas` glob. The catalog's patterns are not subject to the limits on the number and length of globs. And in a catalog pattern `?` is a wildcard that matches exactly one character other than `/`, as in picomatch: `manifests/?/*` matches `manifests/m/Microsoft` but neither `manifests/mm/Microsoft` nor `manifests//Microsoft`. A character is one Unicode code point, and `?` matches a leading dot as `*` does. In a `schemas` glob `?` stays a literal character.

This is the lowest-priority fallback — it only applies when no modeline, workspace glob, or Kubernetes auto-detection match is found for a file.

The catalog is fetched lazily (on first need) and cached in memory for the session. If the catalog fetch fails (e.g. no network), the server continues without SchemaStore and no diagnostics are lost.

To disable SchemaStore association:

```json
{ "schemaStore": false }
```

### `schemas`

- **Type:** `object` (schema URL → glob, or array of globs)
- **Default:** `{}` (empty — no schema associations)

Maps JSON Schema URLs to the files they apply to, in the form of the [yaml-language-server](https://github.com/redhat-developer/yaml-language-server) `yaml.schemas` setting, so an existing entry can be copied unchanged. The value is one glob or an array of globs. When a document's path matches an entry, the schema is fetched and used for validation, completion, and hover.

```json
{
  "schemas": {
    "https://json.schemastore.org/github-workflow": ".github/workflows/*.yml",
    "https://example.com/schema.json": ["deploy/**/*.yaml", "!deploy/legacy/*.yaml"]
  }
}
```

**How a glob is read:**

- A glob matches at any directory level, as if it began with `**/`, and only from the start of a path segment. `.github/workflows/*.yml` matches `/home/me/proj/.github/workflows/ci.yml` but not `/home/me/my.github/workflows/ci.yml`, and `config.yaml` matches `/a/config.yaml` but not `/a/my-config.yaml`. A glob that is an absolute path matches that path.
- A leading `!` makes the glob an exclusion: a document it matches does not get the entry's schema. Only one `!` is removed, so `!!x` excludes files named `!x`.
- One leading `/` is removed after the `!`, so `/config.yaml` and `config.yaml` mean the same.
- A glob that is empty after that (`""`, `"/"`, `"!"`) is ignored.
- `*` matches any characters except `/`; `**` matches any characters including `/`; every other character matches itself, so `?` and `[...]` are not wildcards. The path is matched as the editor sends it, not decoded: `%20` stays `%20`.

**When an entry applies to a document:** at least one of its globs that is not an exclusion matches the document's path, and none of its exclusions does. The order of the globs does not matter. A document that an entry excludes is handled as if the entry were not there: it goes on to the next source in [Schema Resolution Priority](#schema-resolution-priority).

**When several entries match,** the entry whose schema URL sorts first (by byte order) wins, on every run. To make a more specific entry win over a general one, exclude the files from the general entry or use a URL that sorts first.

**An entry is dropped, with one warning, when**

- its value is neither a string nor an array of strings;
- it has no glob that includes files: an empty array, only exclusions, or only globs that are empty after the prefixes are removed;
- it lists more than 32 globs, or a glob is longer than 256 bytes (not counting its `!` and `/` prefixes);
- together with the entries kept before it in URL order, it would list more than 512 globs.

An entry is dropped as a whole rather than without the faulty glob, because a dropped exclusion would apply the schema to more files than intended. A document path longer than 4096 bytes matches no entry.

A modeline `$schema=` in the document takes priority over glob-based associations.

### `formatPrintWidth`

- **Type:** `integer` (non-negative, written without a decimal point)
- **Default:** `80`

Maximum line width for the full-document formatter. The formatter tries to fit content on a single line up to this width. Text that follows a flow collection on its line, such as a comma or a closing bracket, counts toward the width; a comment at the end of the line does not. A flow collection that does not fit keeps its flow style and prints one element per line, with the closing bracket on a line of its own (see [Formatting](#formatting)).

### `formatSingleQuote`

- **Type:** `boolean`
- **Default:** `false`

Chooses the kind of quotes for a quoted string whose text allows both: double quotes when `false`, single quotes when `true`. It applies to keys as well as values, and it means what Prettier's `singleQuote` means. A string written without quotes stays without quotes.

By default a quoted string keeps quotes, and the formatter chooses their kind from the text between them, as Prettier does:

| Written | Printed (default) | Printed with `formatSingleQuote: true` | Why |
|---|---|---|---|
| `"web"` | `"web"` | `'web'` | The text allows both kinds; the setting chooses |
| `'web'` | `"web"` | `'web'` | The same |
| `web` | `web` | `web` | A plain string stays plain |
| `"it's"` | `"it's"` | `"it's"` | Text with `'` prints in double quotes |
| `'it''s'` | `"it's"` | `"it's"` | The same; the doubled `''` becomes `'` |
| `"say \"hi\""` | `'say "hi"'` | `'say "hi"'` | Text with `"` prints in single quotes |
| `'C:\p'` | `'C:\p'` | `'C:\p'` | A `\` in single quotes keeps kind and text |
| `"\u00e9"`, `"a\tb"` | unchanged | unchanged | An escape other than `\"` keeps kind and text; escapes stay as written |

A quoted string that spans several lines is printed on one line from its value, in the kind of quotes the same order gives for the value; its escapes are then written by the formatter.

### `formatPreserveQuotes`

- **Type:** `boolean`
- **Default:** `false`

When `true`, each quoted string keeps the kind of quotes it was written with: `'web'` stays `'web'` and `"web"` stays `"web"`, whatever [`formatSingleQuote`](#formatsinglequote) says. A plain string stays plain.

One case prints in double quotes regardless: a single-quoted string that holds a character only an escape can write, such as a line break of YAML 1.1 (NEL, LS, PS).

### `formatRemoveUnneededQuotes`

- **Type:** `boolean`
- **Default:** `false`

When `true`, a quoted string prints without quotes where the plain string reads the same. This setting goes first: [`formatPreserveQuotes`](#formatpreservequotes) and [`formatSingleQuote`](#formatsinglequote) apply to the strings that keep their quotes.

The quotes go only where YAML 1.2 and YAML 1.1 both read the plain text as the same string. The [YAML version](#yamlversion) of the file changes nothing: the output is the same data for a program of either version.

A string keeps its quotes where it needs them: one of the two versions reads it as another type without them (see the table of spellings below), it is in the [safety net](#strings-that-look-like-a-number-or-a-date-keep-their-quotes-and-their-tag), it is empty, it starts or ends with a space, it starts with or holds text that is YAML syntax (`"- a"`, `"a: b"`, `"a #b"`, `"*x"`), it holds a `,` or a bracket inside a flow collection, or it holds a `\`, a tab or a character a plain string cannot hold.

| Written | Printed with `formatRemoveUnneededQuotes: true` |
|---|---|
| `"python"` | `python` |
| `'python'` | `python` |
| `"5000"` | `"5000"` |
| `"-m"` | `"-m"` |
| `"version:": 2` | `version:: 2` |

Spellings that keep their quotes, in a file of either YAML version:

| Written | Why the quotes stay |
|---|---|
| `"true"`, `"null"`, `"~"`, `"5000"`, `"1.5"` | Both versions read a boolean, null or a number. |
| `"yes"`, `"no"`, `"on"`, `"off"`, `"y"`, `"n"` | YAML 1.1 reads a boolean. |
| `"1_000"`, `"0b101"`, `"22:22"`, `"0x1f_"` | YAML 1.1 reads a number. |
| `"2001-12-14"` | YAML 1.1 reads a timestamp. |
| `"0o17"`, `"1e3"`, `"0899"` | YAML 1.2 reads a number. |
| `"0644"` | YAML 1.2 reads 644, YAML 1.1 reads 420. |
| `"1.2.3"`, `"192.168.1.1"`, `"8080:80"`, `"1,000"`, `"0:30"`, `"inf"`, `"nan"`, `"<<"`, `"="` | The safety net: a string for both versions, kept out of caution because a more lenient program may read another type. |

The setting is off by default because a YAML reader may treat a quoted and a plain string differently: a quoted scalar is always a string, and a plain one takes its type from the reader's schema (YAML 1.2.2, section 3.3.2).

### `formatRemoveRedundantTags`

- **Type:** `boolean`
- **Default:** `false`

A tag prints as it was written, in the order of tag and anchor as written: a shorthand such as `!e!foo` keeps its handle, and the `%TAG` line that declares the handle prints with the document. When `true`, a tag that says nothing is removed: a core schema tag that the printed value has without it, and `!!map` and `!!seq` on a mapping and a sequence.

The tag of a scalar goes only where YAML 1.2 and YAML 1.1 both read its type and its value from the text without it. The [YAML version](#yamlversion) of the file changes nothing: the output is the same data for a program of either version.

A tag stays where it says something: on a value it gives another type (`!!str 123`, `!!int "5"`), on a value that one of the two versions reads as another type or another value without it (see the table of spellings below), on an empty value (`a: !!str`), as `!` on a value that is no string without it (`! 123`) or on a collection, as `!!str` on a string in the [safety net](#strings-that-look-like-a-number-or-a-date-keep-their-quotes-and-their-tag), as `!!set`, `!!omap` or `!!str` on a collection, outside the core schema (`!t`, `!e!foo`), and as `!!int` below a `%TAG !!` line that gives `!!` another prefix.

| Written | Printed with `formatRemoveRedundantTags: true` |
|---|---|
| `a: !!str hello` | `a: hello` |
| `a: !!int 1` | `a: 1` |
| `a: !!map` above a block mapping | `a:` above it |
| `a: !!str 123` | `a: !!str 123` |
| `b: ! 123` | `b: ! 123` |
| `c: !e!foo x` | `c: !e!foo x` |

Spellings that keep or lose their tag, in a file of either YAML version:

| Written | Printed | Why |
|---|---|---|
| `!!int 1`, `!!int 0x1F`, `!!float 1.5`, `!!bool true`, `!!str abc` | without the tag | Both versions read this type and value without it. |
| `!!str yes`, `!!bool yes` | as written | Plain `yes` is a boolean in YAML 1.1 and a string in YAML 1.2. |
| `!!str 2001-12-14` | as written | Plain, YAML 1.1 reads a timestamp. |
| `!!int 0o17`, `!!float 1e3` | as written | Plain, YAML 1.1 reads a string. |
| `!!int 012` | as written | Plain, YAML 1.2 reads 12 and YAML 1.1 reads 10. |
| `!!int 99999999999999999999` | as written | The number does not fit 64 bits, so the server cannot tell that both versions read the same one. |
| `!!str 1.2.3`, `!!str inf`, `!!str <<`, `! <<`, `!!str =` | as written | The safety net. |

The setting is off by default because a tag is content of the document (YAML 1.2.2, section 3.3.2): a tool that reads the YAML may look at the tag as written.

### `formatEnforceBlockStyle`

- **Type:** `boolean`
- **Default:** `false`

When `true`, the formatter converts all flow-style collections to block style during formatting. Flow mappings (`{a: 1, b: 2}`) become block mappings and flow sequences (`[a, b]`) become block sequences.

When `false` (the default), the formatter preserves the original style — block collections stay block and flow collections stay flow. A flow collection that holds a comment prints one element per line, with each comment at the element it was written on.

When `true`, the comments inside a converted flow collection go where block style has a place for them: above an entry, or at the end of its line.

Keys are the exception. A flow collection used as a key (`{a: 1}: v`, `[a]: v`) stays flow with either value of the setting, and the comments inside it stay at their elements. A block collection used as a key keeps its block form, also when it holds an entry written with `?` (`? [a]: x` is printed as `? [a]: x`), and the comments inside it stay on their nodes.

When enabled, the "Convert block to flow style" code action is suppressed — the formatter would revert the conversion on save.

```json
{ "formatEnforceBlockStyle": true }
```

### `formatIndentSequences`

- **Type:** `boolean`
- **Default:** `true`

When `true` (the default), block sequences under mapping keys are indented relative to the key:

```yaml
script:
  - install
  - build
```

When `false`, sequences are placed at the same indentation level as the key (indentless style):

```yaml
script:
- install
- build
```

```json
{ "formatIndentSequences": false }
```

### `formatEnable`

- **Type:** `boolean`
- **Default:** `true`

Enable or disable the built-in YAML formatter. When `false`, the server returns no edits for `textDocument/formatting`, `textDocument/rangeFormatting`, and `textDocument/onTypeFormatting` requests. Formatting capabilities remain advertised so clients do not fall back to their own YAML formatting.

All other server features continue to operate normally when `formatEnable` is `false`: diagnostics, hover, completion, code actions, and all other LSP requests are unaffected. Code-action text edits (such as block-to-flow conversions) still emit in rlsp-yaml's own style and still use `formatPrintWidth` and the other `format_*` settings — only the dedicated formatting handlers are gated.

```json
{ "formatEnable": false }
```

### `formatRespectEditorconfig`

- **Type:** `boolean`
- **Default:** `true`

When `false`, the formatter ignores `.editorconfig` files and uses only LSP settings and built-in defaults. Set this to `false` if your `.editorconfig` conflicts with your rlsp-yaml workspace settings and you want rlsp-yaml's settings to win unconditionally.

See the [.editorconfig support](#editorconfig-support) section for details on which `.editorconfig` properties are honored.

```json
{ "formatRespectEditorconfig": false }
```

### `yamlVersion`

- **Type:** `string` (optional)
- **Values:** `"1.1"` or `"1.2"`
- **Default:** `"1.2"`

The YAML version of a file. It decides how the server reads a plain scalar without a tag: YAML 1.1 reads `yes`, `no`, `on`, `off`, `y` and `n` as booleans, `0755` as the octal number 493, `1_000` as 1000 and `22:22` as the number 1342 (base 60); YAML 1.2 reads `yes` and `22:22` as strings and `0755` as the decimal number 755.

**When to set `"1.1"`:** when the program that loads your files reads them as YAML 1.1 — PyYAML and with it Ansible, go-yaml v2, SnakeYAML. The server then reads each value as that program does. Leave the default for programs that read YAML 1.2.

**Which version a document has.** The first of these that applies:

1. A `%YAML` directive of the document: a version below 1.2 means YAML 1.1, every other one YAML 1.2. Each document of a file with several documents follows its own directive.
2. The `$yamlVersion` modeline of the file (see below).
3. This setting.
4. YAML 1.2.

A change of the setting applies to open documents at once.

**What follows the version.** Everything that depends on the type or the value of a scalar: schema validation (`enabled: yes` passes `type: boolean` in a YAML 1.1 document, and `mode: 0755` is checked against 493) and the outline. Two things do not follow it:

- A tag the author wrote decides in both versions: `!!str yes` is a string.
- Looked up in the schema, a mapping key is the text as written in both versions: `on:` matches the schema property `on`, and `12:` the property `"12"`. This holds for `properties`, `patternProperties`, `additionalProperties`, `required`, the dependency keywords and `unevaluatedProperties`.

A key follows the version in two places. Compared with the other keys of its mapping (see [`duplicateKeys`](#duplicatekeys)), `yes:` and `true:` are two keys in a YAML 1.2 document and one key in a YAML 1.1 document. And checked against `propertyNames`, a key is what the version reads in it, see [below](#mapping-keys-under-propertynames).

<a id="mapping-keys-under-propertynames"></a>**Mapping keys under `propertyNames`.** The schema of `propertyNames` is applied to the key itself, as the version of the document reads it. Under `propertyNames: {type: string}`:

| Key | Document read as YAML 1.2 | Document read as YAML 1.1 |
|---|---|---|
| `on:` | a string: no error, the hint `yaml11Boolean` | a boolean: `schemaUnquotedString`, with the fix that quotes the key |
| `"off":`, `!!str yes:` | a string: nothing | a string: nothing |
| `0755:` | a number: `schemaUnquotedString` | a number: `schemaUnquotedString` |
| `1_000:` | a string: no error, the hint `yaml11Number` | a number: `schemaUnquotedString` |
| `true:`, `12:` | `schemaType` | `schemaType` |
| `? [k]`, `? {a: b}` | `schemaType` | `schemaType` |

- A key that is a sequence or a mapping is checked in full, like a value: `? [k]` under `propertyNames: false` is reported.
- The keywords for strings (`pattern`, `minLength`, `maxLength`, `format`) do not test a key that is no string: `12:` passes `propertyNames: {pattern: "^[a-z]+$"}`. Add `type: string` to the schema to reject such a key.
- `enum` and `const` compare what the version reads: `12:` is the number 12, not the text `"12"`. A key that is a collection, or a number too large to compare, is none of the listed values when no listed value has its type.
- The key itself gets no `schemaYaml11Boolean` warning: the hint `yaml11Boolean` stands there, unless the schema names the key (see [`yaml11KeysFollowSchema`](#yaml11keysfollowschema)). A scalar inside a key that is a collection (`? [on]`) is no key itself and keeps the warning.
- A key that is an alias (`*a :`) is checked as the node the alias refers to: the last node before it that has the anchor. After `port: &a 8080`, the key `*a :` is a number and fails `propertyNames: {type: string}`; after `name: &a web` it passes. An alias inside a key that is a collection (`? [*a]`), and one inside the node an alias refers to, is resolved the same way.
- A finding about the node an alias refers to stands on the alias, with the ordinary code (`schemaType`, `schemaEnum`, …) and without a quick fix: a fix would have to rewrite the anchored node, not the key. So `*a :` after `mode: &a 0755` gets `schemaType`, where the key `0755:` gets `schemaUnquotedString`. A sequence with two wrong items gives two errors on the alias. The hint on the anchored scalar itself (`mode: &a 0755`) stays as it is.
- An alias with no anchor of its name before it is not checked, and no schema reports the key because of it; `propertyNames: false` reports every key, this one too.
- A key that refers to the mapping it stands in (`&a` on the mapping, `*a :` inside) is checked as that mapping, down to the depth limit of schema validation.
- The keywords that look a key up by its name (`properties`, `patternProperties`, `additionalProperties`, `required`, the dependency keywords, `unevaluatedProperties`) do not ask what an alias key refers to: for them it has no name. In a mapping inside a key (`? {*a : 1, k: v}`) they therefore report nothing that depends on the name of the alias key — no missing `required` name, no property that is not allowed — and still report what they find about `k`.
- The path in a message about a key ends in `(key)`: `Value at ports.(key) does not match type: expected string, got integer`. A node inside a key follows it: `(key)[1]`.
- The merge key `<<` is an ordinary string here.

A plain date such as `2001-12-14`, which YAML 1.1 reads as a timestamp, counts as a string for the schema in both versions: JSON Schema has no date type.

**Formatting:** the version does not decide what the formatter removes. [`formatRemoveUnneededQuotes`](#formatremoveunneededquotes) and [`formatRemoveRedundantTags`](#formatremoveredundanttags) remove quotes or a tag only where YAML 1.1 and YAML 1.2 read the same data afterwards, in every file: `enabled: "yes"` keeps its quotes and `enabled: !!str yes` its tag in a file of version `"1.2"` too. A plain scalar stays plain in both versions (`on: push`), and without those settings every quoted string keeps its quotes and every tag stays.

**Hints about YAML 1.1:** a document read as YAML 1.2 gets compatibility diagnostics for plain scalars that a YAML 1.1 program reads differently — many tools (Kubernetes, Ansible, GitLab CI) use YAML 1.1 parsers such as go-yaml v2, PyYAML, and SnakeYAML. A mapping key that the schema of the file names gets none, see [`yaml11KeysFollowSchema`](#yaml11keysfollowschema).

| Diagnostic | Severity | Trigger |
|---|---|---|
| `yaml11Boolean` | Warning | Plain scalar is a boolean in YAML 1.1 and a string in YAML 1.2 (`yes`, `no`, `on`, `off`, `y`, `n`, and case variants) |
| `yaml11Octal` | Info | Plain scalar is a number in both versions, and not the same one (`0777`: the octal number 511 in YAML 1.1, the decimal number 777 in YAML 1.2). The message names both readings. `007` is 7 in both versions and gets no hint |
| `yaml11Number` | Info | Plain scalar is a number in one version and text in the other: `1_000` (1000), `0b101` (5) and `22:22` (1342, base 60) are numbers in YAML 1.1 only; `0o17` (15), `1e3` (1000.0) and `0899` (899) in YAML 1.2 only. The message names the number and the version |
| `schemaYaml11Boolean` | Warning | Field is schema-typed as `string` and value is a YAML 1.1 boolean — passes the 1.2 type check but downstream 1.1 tools will corrupt it silently. Not given for a mapping key itself, which has the hint `yaml11Boolean` unless the schema names the key |
| `schemaYaml11BooleanType` | Error | The schema expects a boolean — through `type`, or an `enum` or `const` that holds it — and the value is a YAML 1.1 boolean form. Stands in place of `schemaType`, `schemaEnum` or `schemaConst` and explains that `yes` is not a boolean in YAML 1.2 |

A document read as YAML 1.1 gets none of the five: it is read the way they warn about. YAML embedded in a string gets none of the schema diagnostics among them either, see [YAML Embedded in a String](#yaml-embedded-in-a-string). A scalar with a tag the author wrote (`!!str yes`, `!mytag 0755`) gets none either: the tag fixes its type in both versions, and at a boolean site it gets the ordinary `schemaType`.

<a id="one-diagnostic-per-scalar"></a>**One of them per scalar.** Where the schema reports a scalar, its diagnostic stands and the weaker ones are not given:

1. an error that explains what the version reads (`schemaUnquotedString`, `schemaYaml11BooleanType`, `schemaYaml11NumberType`),
2. else the warning `schemaYaml11Boolean`, once, also where several schemas want a string at the place,
3. else the hint (`yaml11Boolean`, `yaml11Octal`, `yaml11Number`).

The fixes of a diagnostic that is not given are not offered: `mode: 0755` where the schema wants a string offers "Quote as string" and neither the octal nor the decimal number, `enabled: yes` where it wants a boolean offers "Convert to boolean" and not "Quote value", and `replicas: 1_000` where it wants a number offers the number and not the text. Those fixes would not satisfy the schema. An ordinary schema error (`schemaType`, `schemaEnum`, …) explains nothing about the versions, so the hint stays beside it. A diagnostic that a comment suppresses makes room for the next one: with `schemaYaml11BooleanType` suppressed, `schemaYaml11Boolean` or the hint stands.

**Quick fixes** are available for all five. Each diagnostic gets the fixes of the value it stands on, also where several stand on one line (`a: [yes, no]`) and where the value is the whole document. A mapping key gets its own, see [below](#quick-fixes-on-a-mapping-key):
- **"Quote value"** — wraps the value in double quotes (`yes` → `"yes"`). Available for `yaml11Boolean` and `schemaYaml11Boolean`. Universally safe; listed first.
- **"Convert to boolean"** — converts to the canonical 1.2 form (`yes` → `true`, `no` → `false`). Available for `yaml11Boolean`, `schemaYaml11Boolean`, and `schemaYaml11BooleanType`.
- `yaml11Octal` offers one fix for each thing the number can mean, and each title shows what the fix writes:
  - **"Octal number for YAML 1.2: 0o777"** — keeps the value a YAML 1.1 reader takes (511). A YAML 1.1 reader does not know this spelling. Not offered for a number with a sign, which YAML 1.2 does not read in this spelling, nor for a number too large for 64 bits.
  - **"Decimal number: 777"** — keeps the value a YAML 1.2 reader takes, without the leading zeros. Not offered for a number too large for 64 bits.
  - **"Text: "0777""** — makes the value a string in both versions.
- `yaml11Number` offers the spelling that both versions read as YAML 1.2 reads the value now: **"Text: "1_000""** where YAML 1.2 reads text, **"Decimal number: 15"** where it reads a number (`0o17`). A number of YAML 1.2 that has no decimal spelling both versions read (`1e20`) gets no hint.

<a id="quick-fixes-on-a-mapping-key"></a>**Quick fixes on a mapping key.** A key gets the fixes that leave it one key for both YAML versions, and the message of a hint on a key names only these:

- `yaml11Boolean` offers one fix, **"Make the key text: "on""**, which puts the key in double quotes. It does not offer "Convert to boolean": the document reads the key `on` as text, and `true` would be another key. (`schemaYaml11Boolean` is not given for a key itself.)
- `schemaYaml11BooleanType` offers **"Convert to boolean"** on a key too: there the schema itself wants a boolean as the key (`propertyNames: {type: boolean}`).
- `yaml11Octal` offers **"Decimal number: 755"** and **"Text: "0755""**, and not the `0o` spelling, which YAML 1.1 reads as text.
- `yaml11Number`, `schemaUnquotedString` and `schemaYaml11NumberType` offer on a key what they offer on a value.

A rewritten key must not become the same key as another one of its mapping: a program that loads the file would then keep one of the two entries and drop the other without a message. So each of these fixes is offered disabled, with the reason, where that is not ruled out:

- The mapping already has the new key, an alias key or a merge key `<<`; the keys are compared as YAML 1.2 and as YAML 1.1 read them, whatever the version of the document. Each fix is judged by the key it writes: `0755` beside `"0755"` keeps its decimal fix and loses its text fix.
- The mapping has the same key a second time. Remove the duplicate first.
- An alias uses the key's anchor.
- A merge key brings the key's mapping into another mapping.
- An alias may bring the key's mapping into a key that is a sequence or a mapping: the mapping, or a node around it, has an anchor that an alias uses, and some key of the document is an alias or holds one.
- The text after the edit would not load to the same data but for this key, for example where quotes make a key longer than the 1024 characters a key without `?` may have.

A scalar inside a key that is a sequence or a mapping (`? [yes]`, `? {on: 1}`) is part of that key: its fixes are offered disabled, with the reason.

In one request the server checks these fixes for the first eight keys with a diagnostic of one code; for further keys in the requested lines they are offered disabled. A diagnostic on a value does not count and is never disabled for this reason. An editor that does not show disabled actions (`disabledSupport`) gets none of them.

These diagnostics can be suppressed per-line or per-file:

```yaml
# rlsp-yaml-disable-next-line yaml11Boolean
enabled: yes

# rlsp-yaml-disable-file yaml11Octal
```

**A number or boolean where the schema expects a string.** Some spellings look like text and are read as a number or a boolean, so the text is lost when a program loads the value. Where the schema expects a string — through `type`, or through an `enum` or `const` that holds the text — the server reports the error `schemaUnquotedString` in place of `schemaType`, `schemaEnum` or `schemaConst`. Its message names the YAML version and what it reads, and the quick fix **"Quote as string"** writes the text in quotes (`"0644"`). It is given for:

- a decimal number with a leading zero, in both versions: `0644`, `0899`, `007` and `-0644` in YAML 1.2 (644, 899, 7, -644);
- in a document read as YAML 1.2, every plain scalar that YAML 1.2 reads as a number and YAML 1.1 as text: `0o17` (15), `1e3` (1000.0);
- in a document read as YAML 1.1, every plain scalar that YAML 1.1 reads as a number or a boolean and YAML 1.2 does not read as the same one: `yes` (true), `0755` (493), `1_000` (1000), `22:22` (1342).

A number that both versions read alike (`port: 8080`) and a scalar with a tag the author wrote (`!!int 0644`) keep the ordinary error. In YAML 1.1 `0899` is a string and gets no error at a string site. Suppress it like every other code:

```yaml
# rlsp-yaml-disable-next-line schemaUnquotedString
version: 0644
```

**Text where the schema expects a number.** The reverse case: the document's version reads text, and the other version reads a number that the schema would accept — through `type`, or through an `enum` or `const` that holds the number. The server reports the error `schemaYaml11NumberType` in place of `schemaType`, `schemaEnum` or `schemaConst`. Its message says what each version reads, and the quick fix **"Write as 1000"** writes the decimal number, which both versions read. It is given for:

- in a document read as YAML 1.2, a number of YAML 1.1 only: `1_000` (1000), `0b101` (5), `22:22` (1342), `1:30.5` (90.5);
- in a document read as YAML 1.1, a number of YAML 1.2 only: `0o17` (15), `1e3` (1000.0), `0899` (899).

The ordinary error stands where the number would not satisfy the schema either (`1e3` at `type: integer`, `1_000` against `enum: [1, 2]`), where the number has no decimal spelling that both versions read (one too large for 64 bits, `1e20`), and for a scalar with a tag the author wrote. Where the ordinary error stands in a document read as YAML 1.2, the hint of the scalar stays beside it (`yaml11Number` on `1_000` against `enum: [1, 2]`).

```yaml
# rlsp-yaml-disable-next-line schemaYaml11NumberType
replicas: 1_000
```

Override this setting for a single file with the `$yamlVersion` modeline (see below); a `%YAML` directive overrides both for its document.

```json
{ "yamlVersion": "1.1" }
```

### `yaml11KeysFollowSchema`

- **Type:** `boolean`
- **Default:** `true`

Whether a mapping key that the schema of the file names gets no hint about YAML 1.1 (`yaml11Boolean`, `yaml11Octal`, `yaml11Number`). With the default, `on:` in a GitHub workflow gets no hint: the workflow schema prescribes that key word for word.

**When to set `false`:** when a YAML 1.1 program loads the files and you want the hint on every key that it reads differently, also on the keys the schema names. The other ways to say that a YAML 1.1 program reads a file are [`yamlVersion`](#yamlversion) and its modeline: the file then gets no hints, and its scalars are read as YAML 1.1.

**Which keys the schema names.** A key that completion would offer at that place: the schema found for the mapping lists it in `properties`, directly or through `$ref`, `allOf`, `anyOf` or `oneOf`, with a schema other than `false`. Every other key keeps its hint:

- a key that only `patternProperties`, `additionalProperties`, `if`/`then`/`else` or a dependency keyword covers;
- a key named only beside a `$ref`: the server reads no keyword beside `$ref` yet;
- a key named only in a branch of a mapping above it that completion does not take;
- a key inside a key that is a sequence or a mapping, and a key in the value of such a key or of an alias key (`? [a]` and `*a :` have no name a schema could list);
- every key when no schema applies to the file, with `$schema=none`, and when the schema could not be loaded.

A mapping that is used through an alias or merged in through `<<` is judged where it is written. All documents of a file are judged by the schema that validates the file. A value is not judged by this setting: the author chooses a value. It keeps its hint, or the schema's diagnostic that stands in its place, see [one of them per scalar](#one-diagnostic-per-scalar).

The lookups for one file work within a step budget, as schema validation does. A very large file under a very large schema can use it up; the keys after that point keep their hints.

The setting has no modeline. A change applies to a document with its next change.

```json
{ "yaml11KeysFollowSchema": false }
```

### `formatValidation`

- **Type:** `boolean` (optional)
- **Default:** `true`

Enable validation of the JSON Schema `format` keyword, `contentEncoding`, and `contentMediaType` keywords. When enabled:

- String values are checked against the declared `format` and a **warning** diagnostic (`schemaFormat`) is emitted for values that do not conform.
- String values are decoded against the declared `contentEncoding` and a **warning** diagnostic (`schemaContentEncoding`) is emitted for values that cannot be decoded.
- Decoded content is checked against the declared `contentMediaType` and a **warning** diagnostic (`schemaContentMediaType`) is emitted for content that does not match.

When disabled, all three keyword checks are skipped (annotation-only mode, per Draft 2019-09+).

Supported `format` values:

| Format | Description |
|--------|-------------|
| `date-time` | RFC 3339 full date-time (e.g. `2023-01-15T10:30:00Z`) |
| `date` | RFC 3339 full date (e.g. `2023-01-15`) |
| `time` | RFC 3339 partial-time with offset (e.g. `10:30:00Z`) |
| `duration` | ISO 8601 duration (e.g. `P1Y2M3DT4H`) |
| `email` | Basic email address |
| `ipv4` | IPv4 dotted-quad address |
| `ipv6` | IPv6 address |
| `hostname` | RFC 1123 hostname |
| `uri` | URI with scheme |
| `uri-reference` | URI or relative reference |
| `uri-template` | RFC 6570 URI template |
| `uuid` | UUID (case-insensitive) |
| `regex` | Valid regular expression |
| `json-pointer` | RFC 6901 JSON Pointer |
| `relative-json-pointer` | Relative JSON Pointer |
| `idn-hostname` | Internationalized domain name (IDNA UTS#46) |
| `idn-email` | Internationalized email address |
| `iri` | Internationalized Resource Identifier (RFC 3987) |
| `iri-reference` | IRI or relative IRI reference (RFC 3987) |

Unknown `format` values are silently ignored (per the JSON Schema specification, format validation is advisory).

Supported `contentEncoding` values: `base64`, `base64url`, `base32`, `base16`. Unknown encodings are silently ignored.

Supported `contentMediaType` values: `application/json`. Unknown media types are silently ignored.

To disable format and content validation:

```json
{ "formatValidation": false }
```

### `flowStyle`

- **Type:** `string`
- **Values:** `"off"`, `"warning"`, `"error"`
- **Default:** `"warning"`

Controls the severity of `flowMap` and `flowSeq` diagnostics, which are emitted when the document uses flow-style collections (`{...}` or `[...]`) where block style is preferred.

| Value | Behavior |
|-------|----------|
| `"off"` | `flowMap` and `flowSeq` diagnostics are disabled |
| `"warning"` | Flow-style collections are flagged with a warning squiggle (default) |
| `"error"` | Flow-style collections are flagged as errors |

Detection is AST-based: only genuine YAML flow collections trigger diagnostics. Plain scalars that contain `{` or `[` characters — such as GitHub Actions template expressions (`${{ secrets.TOKEN }}`) — are never flagged. Multi-line flow collections (where `{` opens on one line and `}` closes on a later line) are also detected.

When `formatEnforceBlockStyle` is `true`, the formatter will rewrite flow-style collections to block style on save, which pairs well with `"error"` to enforce block style as a hard rule.

```json
{ "flowStyle": "error" }
```

### `duplicateKeys`

- **Type:** `string`
- **Values:** `"off"`, `"warning"`, `"error"`
- **Default:** `"error"`

Controls the severity of `duplicateKey` diagnostics, which are emitted when a mapping contains more than one entry with the same key.

**When two keys are the same key.** When they have the same type and the same value in the YAML version of their document ([`yamlVersion`](#yamlversion)), as the YAML specification asks (section 3.2.1.3). How a key is spelled does not count:

| Keys | YAML 1.2 document | YAML 1.1 document |
|------|-------------------|-------------------|
| `true` and `True`; `~` and `null`; `0x1F` and `31`; `1.0` and `1.00`; `a` and `"a"` | one key, reported | one key, reported |
| `1` and `"1"`; `1` and `1.0`; `!!str 1` and `1`; an empty key and `""` | two keys | two keys |
| `yes` and `true`; `yes` and `on`; `010` and `8` | two keys | one key, reported |
| `yes` and `"yes"`; `012` and `12` | one key, reported | two keys |

Where the two keys are spelled differently, the message names the earlier one and its line: `Duplicate key: 'True' is the same key as 'true' on line 1`. Otherwise it reads `Duplicate key: 'a'`.

**A pair that only YAML 1.2 takes for one key.** `yes` beside `"yes"` is one key for YAML 1.2, the text `yes` twice, and two keys for YAML 1.1, a boolean and a text. So are `0o17` beside `15`, `012` beside `12`, and `1e3` beside `1000.0`. A file written for a YAML 1.1 program is correct there. In a document read as YAML 1.2 the message says so: `Duplicate key: '"yes"' is the same key as 'yes' on line 1 in YAML 1.2; YAML 1.1 reads two different keys`. It does where one earlier entry has the key, and where YAML 1.1 reads a value from both keys: for `!!int 0o17` it reads none, so nothing is said about it. In a document read as YAML 1.1 no message names YAML 1.2.

**Where the server departs from the specification.** In these cases two keys count as the same only when their tag and their text are equal, so some duplicates are not reported:

- An integer outside 64 bits: `99999999999999999999` and `+99999999999999999999` are not reported. The parser has no value for such an integer.
- A decimal too large for a 64-bit float: `1e400` and `1e401` are not reported, and neither is `1e400` beside `.inf`.
- A YAML 1.1 timestamp: `2001-12-14` and `2001-12-14 00:00:00 Z` are not reported. No date is computed.
- A scalar with a tag the server does not know (`!foo a`), or whose type does not read the text (`!!int abc`).

Three more cases follow from how values are read:

- Two decimals that round to the same 64-bit float are one key: `0.1` and `0.10000000000000000001`, and likewise `1e-400` and `0.0`, since a decimal too small for a float is zero.
- `!!merge <<` and `<<` are one key: both are the merge key of their mapping.
- A key that is a sequence or a mapping is not compared. An alias key (`*a`) is the same key as another alias key of the same name that refers to the same anchor; it is not compared with the text of the node it stands for.

**Quick fixes.** The diagnostic stands on the later of the two keys and offers two fixes:

- **Remove this entry** deletes the entry of the reported key.
- **Remove the earlier entry on line N** deletes the nearest earlier entry with the same key.

A fix deletes the key, its value and nothing else. It is offered disabled, with the reason, where removing the entry would do more than that:

- A comment stands in the entry, on one of its lines (in a flow mapping: before the closing brace), or on a line of its own directly above an entry that starts its line; or below it and indented deeper than its key; or, for the last entry of a flow mapping, between it and the entry before it. The comment would be lost or would then belong to another entry.
- The key is an alias (`*a`) or the merge key `<<`.
- The entry defines an anchor (`&a`) that an alias outside the entry uses.
- A modeline (`# yaml-language-server: …`) below the first ten lines would move into them.
- The text without the entry would not load to the same documents without that entry.

On a pair that only YAML 1.2 takes for one key, a third fix is offered:

- **Treat this file as YAML 1.1** writes the modeline `# yaml-language-server: $yamlVersion=1.1` as the first line of the file, after a byte order mark. The whole file is then read as YAML 1.1, values included; where one of the two keys is a boolean of YAML 1.1, the title adds "(yes, no, on, off are booleans)". A `$yamlVersion` modeline that is already there is rewritten in place where it is a comment and holds nothing after its value; a line that only reads like one, as in a block scalar, and a modeline with a note stay as they are below the new line.

This fix is not offered in a document with a `%YAML` directive, which goes before the modeline. It is offered disabled, with the reason, where the file read as YAML 1.1 still holds a duplicate key anywhere, and where the new line would push a `$schema` or `$tags` modeline out of the first ten lines; move that modeline further up first.

In one request the server checks the two removal fixes of the first eight duplicate keys; those of further ones in the requested lines are offered disabled. A client that does not announce `disabledSupport` gets no disabled fix.

| Value | Behavior |
|-------|----------|
| `"off"` | Duplicate key detection is disabled |
| `"warning"` | Duplicate keys are flagged with a warning squiggle |
| `"error"` | Duplicate keys are flagged as errors (default) |

```json
{ "duplicateKeys": "warning" }
```

**A key that is a large integer (`largeIntegerKey`).** Programs do not agree on an integer outside the signed 64-bit range. Some read the whole number, others read it as a float and round it: then `99999999999999999999` and `99999999999999999998` are one key, and the last entry wins without a message. The duplicate-key check compares such keys by their text and cannot see this. So every mapping key that is such an integer gets the warning `largeIntegerKey`, in a document of either YAML version; the setting `duplicateKeys` does not change it, the [suppression comments](#diagnostic-suppression) switch it off. The warning is given for a plain key without a tag whose digits the document's version reads as an integer and that is also a decimal number as YAML 1.2 writes floats: `99999999999999999999`, `-99999999999999999999`, `9223372036854775808`, `07777777777777777777777`, and in a YAML 1.2 document `0099999999999999999999`.

It leaves out:

- integers from 2^53 up to the signed 64-bit range, which JavaScript programs round too: a warning there would mark ordinary IDs of 17 to 19 digits that other programs read exactly;
- hexadecimal, `0o` and binary numbers, base-60 numbers, and numbers with `_`;
- a key with a tag the author wrote (`!!int 99999999999999999999`);
- values and sequence items: only a key can become another key.

Its quick fix **Make the key text: "99999999999999999999"** puts the key in double quotes and changes nothing else. Every program then reads a text, and two such keys stay two keys; a program that read the whole number no longer finds the entry under the number. With `formatRemoveUnneededQuotes` the formatter keeps these quotes. The fix is offered disabled, with the reason, where the quoted key could become another key or means more than its entry:

- The mapping already has the key as text (`"99999999999999999999"`, `!!str 99999999999999999999`), an alias key or a merge key `<<`; the keys are compared as YAML 1.2 and as YAML 1.1 read them.
- The mapping has the same key a second time. Remove the duplicate first.
- The key lies inside a key that is a sequence or a mapping.
- An alias uses the key's anchor.
- A merge key brings the key's mapping into another mapping.
- An alias may bring the key's mapping into a key that is a sequence or a mapping: the mapping, or a node around it, has an anchor that an alias uses, and some key of the document is an alias or holds one.
- The text with the quotes would not load to the same data: a key of more than about a thousand digits needs the explicit form (`? key`).

In one request the server checks this fix for the first eight such keys; for further ones in the requested lines it is offered disabled.

### `httpProxy`

- **Type:** `string` (optional)
- **Default:** `null` (no proxy)

HTTP proxy URL used for all schema fetching (individual schemas and the SchemaStore catalog). Format: `http://host:port` or `https://host:port`.

```json
{ "httpProxy": "http://proxy.corp:8080" }
```

When absent or `null`, requests are made directly. Invalid proxy URLs are silently ignored and requests fall back to direct connections.

### `colorDecorators`

- **Type:** `boolean` (optional)
- **Default:** `true`

Enable color picker integration for color values in YAML documents. When enabled, the server responds to `textDocument/documentColor` requests by detecting hex codes (`#rrggbb`, `#rgb`), CSS named colors (`red`, `blue`, etc.), and CSS color functions (`rgb()`, `rgba()`, `hsl()`, `hsla()`) in YAML values, and returns them to the editor for color picker decoration. The server also handles `textDocument/colorPresentation` requests to convert a picked color back to hex, RGB, or HSL notation.

To disable color decorators:

```json
{ "colorDecorators": false }
```

### `validate`

- **Type:** `boolean` (optional)
- **Default:** `true`

Enable or disable diagnostic validation. When `false`, the server publishes no diagnostics for any open document — syntax errors, duplicate keys, schema violations, and all other validators are suppressed. Existing diagnostics are cleared immediately when validation is disabled.

```json
{ "validate": false }
```

### `hover`

- **Type:** `boolean` (optional)
- **Default:** `true`

Enable or disable hover information. When `false`, the server returns no results for `textDocument/hover` requests.

```json
{ "hover": false }
```

### `completion`

- **Type:** `boolean` (optional)
- **Default:** `true`

Enable or disable completion suggestions. When `false`, the server returns no results for `textDocument/completion` requests.

```json
{ "completion": false }
```

### `maxItemsComputed`

- **Type:** `integer` (non-negative, written without a decimal point)
- **Default:** `5000`

Maximum number of items returned by document symbol (`textDocument/documentSymbol`) and folding range (`textDocument/foldingRange`) requests. Results are truncated to this limit before being returned to the client. Setting this to `0` suppresses all results from these two requests.

This limit prevents performance degradation when editing very large YAML files that would otherwise produce thousands of symbols or folding regions.

```json
{ "maxItemsComputed": 1000 }
```

### `maxNestingDepth`

- **Type:** `integer` (1 to 512, written without a decimal point)
- **Default:** `256`

Deepest nesting of collections (mappings and sequences inside each other) in a document the server loads. A document nested deeper gets an error diagnostic and no other feature that reads its structure works on it; formatting it returns no edits. A value of `300` loads a document of 300 levels where the default reports it.

A value of `0`, a value above `512`, a fraction, or a value of another type is not clamped: the setting takes its default of `256` and the server logs a warning.

When a settings update changes the limit the server applies, it loads every open document again and updates its diagnostics; an update that leaves the limit as it was loads nothing again.

YAML embedded in a string (`contentSchema`) is always loaded with the default limit of `256`, whatever this setting says, so embedded YAML nested deeper than that is reported as not parseable.

```json
{ "maxNestingDepth": 512 }
```

> **Tab width** is not configurable via workspace settings — it is taken from the `tab_size` field of the LSP `textDocument/formatting` request, which carries the editor's indentation preference. Configure it in your editor settings. `insertSpaces: false` (tabs) is silently ignored: YAML 1.2 §6.1 forbids tab characters for indentation, so the formatter always uses spaces regardless of editor preference.

## Modelines

Modelines are special YAML comments in the **first 10 lines** of a file. They override workspace settings on a per-document basis.

### Schema modeline

```yaml
# yaml-language-server: $schema=<url>
```

Associates the document with a JSON Schema URL. This takes priority over any workspace `schemas` glob match.

**Disable schema validation** for a single file:

```yaml
# yaml-language-server: $schema=none
```

The `none` sentinel (case-insensitive) disables schema fetching and schema-driven validation for that document. Other validators (duplicate keys, anchors, flow style) still run.

### Custom tags modeline

```yaml
# yaml-language-server: $tags=!include scalar,!ref mapping,!custom
```

Declares additional custom tags for the document. Type annotations (` scalar`, ` mapping`, ` sequence`) are supported in the same format as the workspace `customTags` setting. Tags are comma-separated; whitespace around each entry is trimmed.

These tags are merged with the workspace `customTags` setting — both sources contribute to the allowed tag set. When both declare the same tag name, the modeline entry wins.

### YAML version modeline

```yaml
# yaml-language-server: $yamlVersion=1.1
```

Overrides the workspace `yamlVersion` setting for this file. Accepted values: `1.1` and `1.2`. Any other value is ignored and the workspace setting applies. A `%YAML` directive of a document goes before the modeline for that document.

Useful in mixed repositories where different files target different YAML versions — for example, Ansible playbooks (YAML 1.1) alongside Kubernetes manifests (YAML 1.2):

```yaml
# yaml-language-server: $yamlVersion=1.1
# Ansible playbook — on/off/yes/no are boolean keywords here
- hosts: all
  become: yes
```

## Diagnostic Suppression

Diagnostics can be silenced on a per-line or per-file basis using suppression comments. This is useful for false positives or intentional style deviations without disabling a validator globally.

### Suppress the next line

```yaml
# rlsp-yaml-disable-next-line
key: value  # all diagnostics on this line are suppressed
```

```yaml
# rlsp-yaml-disable-next-line duplicateKey
name: first
name: second  # duplicateKey suppressed; other codes still reported
```

```yaml
# rlsp-yaml-disable-next-line duplicateKey, flowMap
```

The comment must appear on the line **immediately before** the line to suppress. Only the one following line is affected.

A diagnostic belongs to the line it starts on. `unknownTag` and `tagTypeMismatch` start at the tag, so their comment goes on the line before the tag, also when the tagged value starts a line later:

```yaml
# rlsp-yaml-disable-next-line unknownTag
config: !mytag
  a: 1
```

### Suppress the entire file

```yaml
# rlsp-yaml-disable-file flowMap
config: {a: 1, b: 2}  # no flowMap warning anywhere in this file
```

```yaml
# rlsp-yaml-disable-file
# all diagnostics suppressed for this file
```

The comment can appear anywhere in the file. The first `# rlsp-yaml-disable-file` comment wins; subsequent ones are ignored.

### Available diagnostic codes

| Code | Emitted by |
|------|-----------|
| `duplicateKey` | Duplicate mapping key in the same scope (severity controlled by `duplicateKeys`) |
| `largeIntegerKey` | Mapping key is an integer outside the signed 64-bit range, which programs read differently and some round (see [`duplicateKeys`](#duplicatekeys)) |
| `flowMap` | Flow mapping (`{a: 1}`) where block style is preferred (severity controlled by `flowStyle`) |
| `flowSeq` | Flow sequence (`[a, b]`) where block style is preferred (severity controlled by `flowStyle`) |
| `unusedAnchor` | Anchor defined but never aliased |
| `unresolvedAlias` | Alias references an undefined anchor |
| `unknownTag` | Tag not in the allowed `customTags` list |
| `tagTypeMismatch` | Tag is in the `customTags` list but the node's structure does not match the declared type annotation |
| `mapKeyOrder` | Mapping keys not in alphabetical order (requires `keyOrdering: true`) |
| `yamlSyntax` | YAML grammar or structure error |
| `invalidCharacter` | Non-printable character not allowed by YAML 1.2 character-set rules (c-printable, nb-json) |
| `schemaRequired` | Required property missing (JSON Schema `required`) |
| `schemaType` | Value does not match declared JSON Schema type |
| `schemaEnum` | Value not in the declared `enum` list |
| `schemaAdditionalProperty` | Additional property not allowed by schema |
| `schemaNotAllowed` | Value covered by a `false` sub-schema, which no value satisfies |
| `schemaFormat` | Value does not match declared `format` (requires `formatValidation: true`) |
| `schemaContentEncoding` | Value cannot be decoded with declared `contentEncoding` |
| `schemaContentMediaType` | Decoded content does not match declared `contentMediaType` |
| `yaml11Boolean` | Plain scalar matches a YAML 1.1 boolean form not in YAML 1.2 (not in a document read as YAML 1.1) |
| `yaml11Octal` | Plain scalar is a C-style octal literal (`0777`) that YAML 1.1 reads as an octal and YAML 1.2 as a decimal number (not in a document read as YAML 1.1) |
| `yaml11Number` | Plain scalar is a number in one YAML version and text in the other (`1_000`, `22:22`, `0o17`; not in a document read as YAML 1.1) |
| `schemaYaml11Boolean` | Field is schema-typed as `string` and value is a YAML 1.1 boolean form (not in a document read as YAML 1.1) |
| `schemaUnquotedString` | The schema expects a string and the value is a number or boolean that loses its text: a leading-zero decimal (`0644`), or a value the other YAML version reads differently (`0o17` in a document read as YAML 1.2; `yes`, `0755` in one read as YAML 1.1) |
| `schemaYaml11BooleanType` | The schema expects a boolean (`type`, `enum`, `const`) and the value is a YAML 1.1 boolean form; explains the 1.1/1.2 difference (not in a document read as YAML 1.1) |
| `schemaYaml11NumberType` | The schema expects a number (`type`, `enum`, `const`) and the value is text in the document's YAML version and that number in the other one (`1_000` in YAML 1.2, `0o17` in YAML 1.1) |

Codes not listed here (e.g. codes produced by future validators) can also be suppressed — the suppression comment accepts any string code.

## Validators

Some validators are always active; others depend on settings.

| Validator | Controlled by | Default |
|-----------|---------------|---------|
| YAML syntax errors | `validate` | on |
| Duplicate key detection | `validate`, `duplicateKeys` | on (error severity) |
| Large integer key warnings | `validate` | on |
| Unused anchor warnings | `validate` | on |
| Flow style warnings | `flowStyle` | warning |
| Key ordering | `keyOrdering` | off |
| Custom tag validation | `customTags` | off (empty = disabled) |
| JSON Schema validation | `schemas` / modeline / K8s auto-detect / SchemaStore | off (no schema = disabled) |
| Schema `format` keyword validation | `formatValidation` | on (when schema is active) |
| YAML 1.1 compatibility diagnostics | `yamlVersion`, `yaml11KeysFollowSchema` | on (not in a document read as YAML 1.1; not on a mapping key the schema names) |
| SchemaStore auto-association | `schemaStore` | on |

## Formatting

The server implements `textDocument/formatting` for full-document YAML formatting and `textDocument/rangeFormatting` for formatting a selected region.

**Behavior:**

- **Indentation** (tab size) is controlled by the editor — the LSP formatting requests carry `tab_size` from the editor's own settings. The formatter always uses spaces; `insertSpaces: false` is silently ignored because YAML 1.2 §6.1 forbids tab indentation.
- **Style options** (print width, quote style) are controlled via workspace settings (`formatPrintWidth`, `formatSingleQuote`, `formatPreserveQuotes`, `formatRemoveUnneededQuotes`, `formatRemoveRedundantTags`).
- **Comments** are preserved during formatting. The formatter prints them from the parsed document, not from the input text. A comment on a `---` or `...` line moves to its own line next to the marker, and a comment on a `%YAML` or `%TAG` line or between them moves above the directives, so a comment such as a modeline written there starts to act as one. A comment at the end of a line has one space before its `#`, as Prettier prints it.
- **Blank lines** of the input are kept where they separate two things, as Prettier keeps them; several in a row print as one. The formatter adds no blank line of its own.
  - A blank line stays above an entry of a mapping, an item of a sequence, or a comment on a line of its own, unless that line is the first of its block: a blank line between a key and the content indented below it is removed (`g:`, blank line, `  h: 1` prints `g:` and `  h: 1`). A blank line between a comment and the first entry or item below it stays.
  - A blank line above a `---` or `...` stays when content or a comment of a document stands above it.
  - A blank line below a `---` and a blank line below a `...` are removed.
  - Blank lines at the start and at the end of the file are removed. The lines of a block scalar are content and do not change.
- **Document markers** print as written, as Prettier prints them: a document after `...` starts without `---` when it was written so (`a: 1`, `...`, `b: 2` stays), and an empty document prints as its `---` alone, with no blank line (`---`, `---`). A `---` is added where the output needs it: before a document that follows one without `...`, after the directives of a document, and before a document that prints nothing. Two `...` in a row print as one.
- **Entries without a value** end at their indicator, as Prettier prints them: `a:` and `-` have no space after them. In a flow mapping such an entry prints as its key alone (`{ a, b }`); a key with no text of its own keeps its colon (`{ : }`). No line of the output ends in a space or tab outside a scalar.
- **A block sequence in a block sequence** starts on the line of the outer dash (`- - x`); with an anchor or tag it starts on the next line.
- **Block scalars** keep a line that holds only spaces or tabs where it is content, that is, longer than the indentation of the scalar. A scalar whose first line starts with a space gets an indentation indicator (`|2`); one whose first line starts with a tab needs none.
- **Quotes** stay: a quoted string keeps quotes, with the kind Prettier chooses from its text, and a plain string stays plain. See [`formatSingleQuote`](#formatsinglequote), [`formatPreserveQuotes`](#formatpreservequotes) and [`formatRemoveUnneededQuotes`](#formatremoveunneededquotes).
- **Tags and directives** stay as written: a tag keeps its spelling (`!!str`, `!e!foo`, `!<tag:x>`) and its place before or after the anchor, and the `%YAML` and `%TAG` lines of a document print before its `---`. A document with directives starts with `---`, and the document before it ends with `...`. See [`formatRemoveRedundantTags`](#formatremoveredundanttags) for removing the tags that say nothing.
- **Flow collections** that do not fit on one line, or that hold a comment, print one element per line, as Prettier prints them. Every element ends in a comma, the last one included. The closing bracket stands on a line of its own, one level deeper than the key or the `-`, `?` or `:` before the collection; at the root of a document it stands at the start of the line (one exception is under [Differences from Prettier](#comment-after-a-root-flow-collection-on-several-lines)). The value of a key moves to the line below the key, one level in, when it does not fit on the key's line (`k:`, then `  [`, the elements at four spaces, and `  ]`). A collection with a comment inside it or after it stays on the key's line (`k: [`, the elements at four spaces, and `  ] # c`), because the comment breaks it anyway. A comment after the `:` of an empty value stays there, and the comma goes on the line below it (`{ ? a` above ` : # c` above ` , b: 1}` prints `a: # c`, then `,`); an anchor or tag of the empty value moves to the line below the comment (`a: # c`, then `  !t,`). Read back, the comment belongs to the key: an empty value has no text of its own that a comment could follow.
- **A plain scalar that starts with `:`** stays plain, also in a flow collection (`[:x]`).
- **A single pair in a flow sequence** keeps the form you wrote, as Prettier keeps it: `[a: b]` stays without braces, and `[{a: b}]` prints as `[{ a: b }]`. A pair without a value prints as `[? a]`, since `[a]` would be a plain item, also when its key is only an anchor or a tag (`[&x : ]` prints as `[? &x]`); a pair with neither key nor value prints as `[:]`. The pair keeps its braces where the form without them would not load as the same data or would move a comment: when its key or its value has a comment, when its key prints longer than 1024 characters, and when a quoted or bracketed key has a value that starts with `:`.
- **An anchor, a tag or a block scalar header that does not fit** on the key's line moves to the line below the key, one level in, as Prettier prints it: `key: !tag` above `  a: b` prints `key:` above `  !tag` above `  a: b`, and `key: |` prints `key:` above `  |`, once the line passes the print width. The lines of a block scalar stay where they are, so an indentation indicator (`|2`) keeps its meaning. The tag of any other scalar stays on the key's line. A comment after the properties stays on the key's line; see [Comment after properties that move below the key](#comment-after-properties-that-move-below-the-key).
- **A comment after a key** stays on the key's line, and the value stays on the line below it, as Prettier prints them (`k: # c` above `  v`). A block scalar keeps the comment on its header line (`k: | # c`); when the header has a comment of its own, the entry keeps `?` (see [Key and value that each have a comment at the end of their line](#key-and-value-that-each-have-a-comment-at-the-end-of-their-line)). An anchor or tag of a value on the line below stays on the line it was written on (`a: &x # c` above `  v`, or `a: # c` above `  &x v`), also when the value is only the anchor or tag (`a: # c` above `  !t`).
- **Entries written with `?`** print as `key: value` where that reads as the same data, and the comment after the key stays there (`? a # c` above `: 1` prints `a: # c` above `  1`). A key that is a block scalar or a block collection keeps its `?`. The members of a set (`!!set`) print as `? key`, as Prettier prints them.
- **An entry without a value** prints `? key` alone, with no `:` line, where its key prints with `?` anyway, as Prettier prints it: a key that is a block scalar or a collection (`? - a` above `:` prints `? - a`; `[a]:` prints `? [a]`), a key longer than 1024 characters, a member of a set, and a key written after `?` with a comment after it (`? a # c` stays; `a: # c` stays too). YAML 1.2.2 section 8.2.2 lets an explicit entry leave out its value, which is then null. The `:` line stays where the value prints something (`: &v`), before a key that prints nothing, and after a key that ends in a block scalar with the keep indicator (`|+`); see [Entry without a value before an empty key](#entry-without-a-value-before-an-empty-key).
- **The block collection value of an entry written with `?`** starts on the `:` line, as Prettier prints it and as the key starts on the `?` line: `? - a` above `:` above `  - b` prints `? - a` above `: - b`, and a mapping value prints `: x: 1` above `  y: 2`. A value with an anchor or tag keeps them on the `:` line and its entries below (`: &x` above `  b: 1`). A comment after the `:` or above the first entry keeps the value below the `:` line. The first such comment prints on the `:` line, after the anchor or tag, and the others above the first entry, as Prettier prints them: `:` above `  # c` above `  - b` prints `: # c` above `  - b`.
- **A flow collection as a key** with a value prints without `?` while the key fits on the line with what follows it there (`? [a]` above `: v` prints `[a]: v`), as Prettier prints it. What follows it there is its `:`; the anchor or tag of a block collection value and the header of a block scalar move to the line below where they do not fit, as after any key, and the key stays without `?`. A scalar value that does not fit behind the key moves to the line below it, one level in (`[a]:` above `  v`). A comment after the key stays on its line, and the value goes below it (`[a]: # c` above `  v`); before a block scalar it goes to the header line (`[a]: | # c`), as after any key. When the header has a comment of its own, the key keeps `?`; see [Key and value that each have a comment at the end of their line](#key-and-value-that-each-have-a-comment-at-the-end-of-their-line). A key that does not fit breaks: `?` before it, one element per line, its closing bracket on a line of its own, and the value on the `:` line below; a block collection value starts on that line, as after any `?` key. An indentless sequence ([`formatIndentSequences`](#formatindentsequences) off) goes below the `:` line, where its items stand in the key's column as in the form without `?`. The key keeps `?`:
  - below the anchor or tag of its mapping, on the line above the mapping: without `?` the properties would be read as the key's;
  - with properties of its own after a value that prints no text (`a: &x` above `? &k [x]`): without `?` they would join the value's;
  - when it prints more than 1024 characters, the limit for a key without `?`;
  - with a comment inside it, or with a comment after it when the value prints nothing or is a block scalar whose header has a comment of its own.

  Below a blank line or a comment line the key prints without `?` too, as Prettier prints it. Prettier cannot read that form back, but it is valid YAML and loads to the same data.
- **Syntax errors** — if the document cannot be parsed, the original text is returned unchanged so no content is lost.

**Range formatting** uses the same settings and formatter as full-document formatting. The full document is formatted internally, which ensures consistent line-breaking decisions — the printer needs surrounding context to make correct choices. The edit replaces the whole region the formatter changes: everything between the leading and the trailing lines that formatting leaves as they are, line breaks included. A range that touches that region therefore gets an edit that may reach beyond the selected lines, and a range outside it gets no edit. Applying the edit gives the same text as full-document formatting, and the edit writes the line breaks of the formatter's output: LF unless `.editorconfig` sets `end_of_line`. A document whose line breaks differ from those, such as a CRLF document without `end_of_line`, shares no line with the output, so any range inside the document formats the whole text.

The formatter is built on `rlsp-fmt`, an internal Wadler-Lindig pretty-printing engine. It walks the parsed AST and emits IR nodes that the engine renders with line-width awareness.

### .editorconfig support

When a YAML file is formatted, rlsp-yaml looks for an `.editorconfig` file starting from the file's directory and walking up to the root. Changes to `.editorconfig` files are detected via the file watcher and take effect immediately without restarting the server.

**Honored properties:**

| Property | Effect |
|----------|--------|
| `max_line_length` | Sets the formatter print width (overridden by `formatPrintWidth` if explicitly set) |
| `end_of_line` | Controls line endings (`lf`, `crlf`) |
| `insert_final_newline` | Controls whether a newline is appended at the end of the file (it stays when the file ends in a `\|+` or `>+` block scalar whose value ends in it) |

**Not honored:**

| Property | Reason |
|----------|--------|
| `indent_size` / `indent_style` | Taken from the LSP `tab_size` from each format request (the editor's own indentation preference) |
| `trim_trailing_whitespace` | The formatter always trims trailing whitespace; there is no toggle |
| `charset` | rlsp-yaml processes UTF-8 only |
| `indent_style = tab` | Silently ignored — YAML 1.2 §6.1 forbids tab characters for indentation |

**Precedence:** explicit LSP setting (e.g. `formatPrintWidth`) > `.editorconfig` > built-in defaults.

To opt out of `.editorconfig` entirely, set `formatRespectEditorconfig: false` — the server will then use only LSP workspace settings and built-in defaults.

### Interop with external formatters

To use an external YAML formatter (such as Prettier, dprint, or `yamlfmt`) and disable rlsp-yaml's built-in formatter:

```json
{ "formatEnable": false }
```

**VS Code users** typically also set a default formatter for YAML to tell VS Code which formatter to invoke on save:

```json
{
  "rlsp-yaml.formatEnable": false,
  "[yaml]": {
    "editor.defaultFormatter": "esbenp.prettier-vscode"
  }
}
```

Other editors have analogous mechanisms — consult your editor's documentation for how to select a default formatter per language type.

**Code-action print-width caveat.** Even when `formatEnable` is `false`, code-action text edits (such as block-to-flow conversions) still emit in rlsp-yaml's own style and still use `formatPrintWidth`. If your external formatter uses a different print width, this can cause jitter: a code action wraps at rlsp-yaml's `formatPrintWidth` (e.g. 80), and then the external formatter rewraps at its own width (e.g. 100) on save. To avoid this, keep rlsp-yaml's `formatPrintWidth` aligned with your external formatter's equivalent setting.

Equivalent Prettier settings to keep in sync with rlsp-yaml:

| rlsp-yaml setting | Prettier equivalent | Notes |
|---|---|---|
| `formatPrintWidth` | `printWidth` | Both default to `80` |
| `formatSingleQuote` | `singleQuote` | Both default to `false` (double quotes) and choose the kind of quotes for quoted strings only |

**Not in scope.** rlsp-yaml does not read `.prettierrc` or `.dprint.json`. Settings must be configured directly in rlsp-yaml's workspace settings. For `.editorconfig` interop, see the [.editorconfig support](#editorconfig-support) section above.

### Differences from Prettier

The formatter follows the style Prettier prints for YAML. In the cases below its output differs on purpose; each case gives the reason. The comparison is with Prettier 3.10.1 and default options. An input that Prettier does not format has no reference output and is not compared.

#### Strings that look like a number or a date keep their quotes and their tag

This case needs [`formatRemoveUnneededQuotes`](#formatremoveunneededquotes) or [`formatRemoveRedundantTags`](#formatremoveredundanttags); Prettier has no such option, and without them the server changes neither quotes nor tags.

The two settings remove quotes or a tag only where YAML 1.2 and YAML 1.1 read the same data afterwards. One group of strings keeps its quotes and its `!!str` tag beyond that rule, although both versions read a string without them. This is the safety net:

- a string that starts with a digit or a `.`, after an optional sign, and holds only the characters of a number (digits, `.`, `,`, `_`, `:`, `+`, `-`, `e`, `E`): `"1.2.3"`, `"192.168.1.1"`, `"8080:80"`, `"1,000"`, `"0:30"`, `"0_8"`, `"."`;
- a string that starts with a date: `"2001-12-14x"`;
- a date and time with blanks before the time zone offset: `"2001-12-14 21:59:43.10 -5"`;
- a word that programs parse as a number: `"inf"`, `"nan"`, `"infinity"`;
- `"<<"` and `"="`, the merge key and the value key of YAML 1.1.

The reason is caution toward programs that read more than the two YAML versions say. Measured cases: PyYAML and the JavaScript libraries load a timestamp for the date and time with blanks, and programs of the YAML 1.1 family read `0:30`, a lone `.` or `0_8` as numbers. No measured program reads `1.2.3`, `192.168.1.1`, `8080:80` or `1,000` as another type; they stay in the net because nobody measured every program.

The net applies to strings only. A tag of another type is judged by the two YAML versions alone: `!!int 1` loses its tag.

#### Escaped tab at the end of a line

A double-quoted scalar may hold an escaped tab directly before a line break:

```yaml
"3 trailing\<tab>
    tab"
```

Prettier prints `"3 trailing\` and `tab"` on two lines, which loads as `3 trailingtab`: the tab and the space of the line fold are gone. The server prints `"3 trailing\t tab"`, which loads to the value of the input.

#### Comment after the last document end marker

```yaml
a: 1
...
# z
```

Prettier moves `# z` above the `...`, into the document. The server leaves the comment after the marker, where it was written.

#### Final newline after a keep block scalar

```yaml
a: |+
  x
# c
```

When a comment or `...` follows a block scalar with the keep indicator (`|+` or `>+`) at the end of the file, or when that scalar is empty, Prettier ends its output without a line break. The server ends every file with one line break, or as `insert_final_newline` in `.editorconfig` says: whether a file ends in a line break does not depend on its last value.

#### Key that ends in `:` without a `:` after it

```yaml
a: {b:: , c: 1}
d: [e::]
f: !!set
  g::
```

A plain key that ends in `:` keeps that `:` only where the key's own `:` follows it directly (`b:: 1` is the key `b:`). Prettier prints the key without quotes where no `:` follows it too: `{ b:, c: 1 }`, `[? e:]` and `? g:`. That output loads other data: `b:` before the comma is the key `b`, and `e:` and `g:` start a mapping. The server prints these keys in quotes: `{ "b:", c: 1 }`, `[? "e:"]` and `? "g:"`.

The same holds for a plain key that is only `-`, `?`, `:`, `---` or `...`. Before its own `:` it stays plain (`-: 1`, `{ -: 1 }`), as Prettier prints it. Where no `:` follows it, the server prints it in quotes:

```yaml
a: {-: , c: 1}
b: [-:]
d: {::}
e: [::]
f: !!set
  -:
```

Prettier prints `{ -, c: 1 }` and `[? -]`, which do not load, and `{ : }`, `[? :]` and `? -`, which load other data: an empty key, and a sequence as the key. The server prints `{ "-", c: 1 }`, `[? "-"]`, `{ ":" }`, `[? ":"]` and `? "-"`.

#### Plain scalar that starts with `---` or `...` and a blank

```yaml
"--- a"
---
"... b": 1
```

Where such a scalar does not start a line, the server prints it plain, as Prettier does: `a: --- b`, `- ... c`, `{ --- d: 1 }`. Two places start a line: the scalar that is the whole document, and a key of a mapping that is the whole document, each without an anchor or a tag before it. There the plain form reads as a document marker, so Prettier's `--- a` and `... b: 1` load other data or do not load. The server keeps the quotes there (`"--- a"`, `"... b": 1`), also with [`formatRemoveUnneededQuotes`](#formatremoveunneededquotes), and prints such a key written after `?` with quotes too (`? --- a`, `: 1` prints `"--- a": 1`). A code action that prints a collection counts it as such a document, so a key of that collection keeps its quotes wherever the action puts it.

#### Blank after properties that end a node

```yaml
a: [x: &v ]
b: { foo: !!str , !!str : bar }
c: [: ]
d: !t  # c
```

Prettier prints a blank after an anchor or a tag that ends a node, and in a pair with neither key nor value: before a `,` (`!!str ,`), before a `]` (`[x: &v ]`, `[: ]`), and two blanks before a comment (`!t  # c`). The same holds for a key that is only properties: `[&x : ]` prints as `[? &x ]`. The server prints no blank before `,` and `]` (`[x: &v]`, `{ foo: !!str, !!str : bar }`, `[:]`, `[? &x]`) and one before a comment (`d: !t # c`), as after any other value: the blank says nothing, and the data stay the same.

#### Comment after properties that move below the key

```yaml
description_of_the_service_for_the_operations_team_and_for_the_end_users_xyz: # c
  !long_tag
  a: b
```

Prettier prints the comment after the tag (`  !long_tag # c`). There the parser reads it as a comment above `a`, not as one of the entry. The server keeps the comment on the key's line, where it was written.

#### Key and value that each have a comment at the end of their line

```yaml
? a # c
: # d
? [b] # e
: # f
? g # h
: | # i
  t
```

Prettier prints `a: # c` above `  # d`, and `[b]: # e` above `  # f`: the value's comment moves to a line of its own below the key, where it reads as a comment above the next entry, not as the value's. Before a block scalar it prints `g: | # i # h`, one comment where there were two: the comment of the key becomes part of the comment of the value. The server keeps `?` where the value prints nothing or is a block scalar, so each comment keeps its line and its node. A value of only an anchor or tag stays on its line below the key (`a: # c` above `  !t # d`); in a flow collection it keeps `?`, with the anchor or tag after its `:` (`: !t # d`), and the comma goes on the line below the value's comment. This holds after any key, also one written without `?` (`k: # c` above `  | # d` prints `? k # c` above `: | # d`).

#### Entry without a value before an empty key

```yaml
? - a
:
: x
```

Prettier prints the first entry as `? - a` and the second on the line below as `: : x`. That loads other data: `: x` becomes the value of `- a`.

```yaml
? |+
  t
:

b: 1
```

Prettier prints the first entry as `? |+` with no `:` line, so the blank line below it joins the value of the key. The server keeps the `:` line of an entry without a value before a key that prints nothing, and after a key that ends in a `|+` or `>+` block scalar.

#### Blank line that the input does not have

```yaml
a: |
  t
  # d
# e
```

Prettier prints a blank line between the block scalar and `# e`. The server prints none: it adds no blank line that the input does not have.

#### Blank line above a document marker

```yaml
a: 1

---
b: 2

...
```

Prettier removes both blank lines here. It has no rule of its own for these lines: whether one stays depends on details of its printing. For example, it keeps the first blank line when the document above has a second entry (`a: 1`, `c: 2`), and the second when a comment ends the line above it (`b: 2 # c`). The server keeps a blank line of the input above a `---` or `...` whenever content or a comment of a document stands above it, so that the result does not depend on such details. The lines that a block scalar with `|` or `|-` leaves out at its end count as blank lines here.

#### Comment inside an inner flow sequence

```yaml
[[1, 2], [ # c
  3]]
```

Prettier prints `# c` after `[1, 2],`, outside the sequence it was written in. The server keeps the comment inside that sequence.

#### Comment after a root flow collection on several lines

```yaml
[a, # d
 b] # e
```

Prettier puts the closing bracket of the root collection at the start of the line, before `# e`. When the server reads that output again, a comment after a closing bracket at the start of a line belongs to the document, not to the collection, and formatting moves `# e` to a line of its own. The server indents the elements and the closing bracket of such a collection by one more level (`  ] # e`), so the comment stays after the bracket.

#### Blank line before a lone document end marker

For a file that holds only `...`, Prettier prints an empty line and then `...`. The server prints an empty file: the parser reports no document for a lone `...`, so nothing is left to print, and the server adds no blank line.

#### Flow-collection key below properties of its mapping

```yaml
&mapping
? [a, b]
: value
```

Prettier prints the key without `?` (`[a, b]: value`). There the key, which has no anchor or tag of its own, takes the properties of the line above: `&mapping` above `[a, b]: value` gives the anchor `mapping` to the key, not to the mapping. The server keeps `?` on the first key of a mapping when an anchor or a tag stands on the line above the mapping and the key is a flow collection without an anchor or a tag of its own. A key with properties of its own prints without `?` (`&mapping` above `&key [a, b]: value`), as Prettier prints it: then the properties above stay the mapping's.

#### Comment after the opening bracket of a value

```yaml
k: [ # c
  a]
```

Prettier moves the comment before the flow sequence, to the line of the key (`k: # c` above `  [a]`). There the parser reads it as the comment of the key, not as the comment above `a`. The server keeps the comment inside the sequence, above the item it was written above.

#### Comment after properties above a block sequence

```yaml
e:
  &node # c
  - x: y
```

Prettier moves the anchor and the comment up to the line of the key (`e: &node # c`). There the parser reads the comment as the comment of the key, not as the comment above the first item. The server moves the anchor to the line of the key too, and keeps the comment on a line of its own above the first item (`e: &node` above `  # c` and `  - x: y`).

#### Block scalar with an indentation indicator

Prettier prints a block scalar that has an indentation indicator (`|1`, `>2`) with its lines as they are in the input, also when the indentation around the scalar changes:

```yaml
a:
  b: |1
     lead
    x
```

With an indentation width of 4, Prettier moves `b:` to column 4 and leaves the two content lines where they are, which is no valid YAML; with other inputs the value gains or loses leading spaces. The server indents the content together with its key, so the value stays the same. With default options and an input indented by two spaces, both outputs load to the same value; they differ in the digit and in the indentation of the content lines.

## Schema Resolution Priority

When a YAML file is opened or changed, the server resolves a schema using the following chain (first match wins):

1. **Modeline** — `# yaml-language-server: $schema=<url>` in the first 10 lines of the file. Highest priority; overrides everything else. Use `$schema=none` to disable schema processing for a specific file.
2. **Workspace glob** — the `schemas` setting maps schema URLs to globs. An entry applies when one of its globs matches the file's URI path (anywhere in the path) and none of its `!` exclusions does; among matching entries, the one whose schema URL sorts first wins. A file that every matching entry excludes goes on to step 3. See [`schemas`](#schemas).
3. **Kubernetes auto-detection** — if the document's root mapping contains both `apiVersion` and `kind`, and both follow Kubernetes naming rules, the server fetches the corresponding schema from [yannh/kubernetes-json-schema](https://github.com/yannh/kubernetes-json-schema) using the configured `kubernetesVersion`.
4. **SchemaStore** — if enabled (`schemaStore: true`, the default), the server fetches the [SchemaStore](https://www.schemastore.org/) catalog and matches the file's path against catalog `fileMatch` patterns, read like `schemas` globs (see [`schemaStore`](#schemastore)). The first catalog entry with a matching pattern wins. The catalog is fetched lazily on first need and cached for the session.

A document is a Kubernetes manifest for auto-detection only if its `apiVersion` and `kind` are valid. A `kind` starts with an ASCII letter, continues with ASCII letters and digits, and has at most 63 characters. An `apiVersion` is a version such as `v1`, `v1beta1`, or `v2alpha3`, optionally preceded by a group and `/`; a group is a DNS subdomain (lowercase letters, digits, `-`, and `.`, at most 253 characters). Any other document goes on to SchemaStore (step 4) without a Kubernetes schema fetch.

The schema repository holds schemas only for Kubernetes's own API groups, so auto-detection covers those: the core group, every group without a dot (`apps`, `batch`, `autoscaling`, ...), and the built-in dotted groups such as `networking.k8s.io`, `rbac.authorization.k8s.io`, and `storage.k8s.io`. A custom resource, such as `cert-manager.io/v1` or `kustomize.config.k8s.io/v1beta1`, has no schema in the repository; it triggers no Kubernetes schema fetch and goes on to SchemaStore (step 4), the same as a document with invalid names.

If none of the above produce a match, no schema is applied and only syntax/structural validators run.

## Schema Fetching

Schemas are fetched over HTTP/HTTPS and cached in memory for the session.

**Limits:**
- Maximum URL length: 2048 characters
- Maximum response size: 5 MiB
- Maximum JSON nesting depth: 50
- Redirects: disabled
- Connection timeout: 5 seconds
- Total request timeout: 15 seconds

Each `$ref` target is parsed once and shared, so recursive schemas, such as the JSON Schema meta-schemas, are followed without a fixed `$ref` depth, within the limits of [Schema Validation Limits](#schema-validation-limits).

**Memory bound** — parsing a schema, together with the documents it references, is bounded in memory. One parse, which reads the schema and every document fetched for its `$ref`s, has two budgets, in estimated heap bytes: 128 MiB for the documents as the server holds them once deserialized (a JSON text takes many times its length in memory), and 256 MiB for the schema built from them. The two budgets are what the server enforces. They are estimates, calibrated so that one parse stays within a memory target of 400 MiB, including the buffer a response is read into; the target was measured on documents of the densest forms and is not a guarantee. Real schemas use a small part of this: the Kubernetes Deployment schema (about 710 KiB of text) uses under 4 MiB of each budget.

A schema that exceeds a budget is not applied at all, because a partial schema could report problems that the whole schema would not. No schema diagnostic is published for the file, and the server sends a `window/logMessage` of type Warning to the client's log that names the schema URL and says the schema is too large. Auto-detected Kubernetes schemas stay silent, like other failures to load them. Documents fetched for a rejected schema are not kept. The server does not remember a rejected schema: it is fetched and parsed, up to the budget, again each time the file is checked.

**SSRF protection** — the server blocks schema URLs that resolve to:
- Loopback addresses (`127.0.0.0/8`, `::1`, `localhost`)
- Private networks (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`)
- Link-local addresses (`169.254.0.0/16`, `fe80::/10`)
- Unspecified addresses (`0.0.0.0`, `::`)

## YAML Embedded in a String

Where a schema describes the content of a string with `contentSchema`, the server loads the string's text, after decoding it when `contentEncoding` says so, as YAML and checks it against that schema. The content is read as YAML 1.2, whatever the YAML version of the document around it.

Every diagnostic about the content stands on the string that holds it, from its first to its last character, and its message names the place inside the content (`config.(content).mode`). Of content embedded in content, the string of the document itself carries the diagnostics. Several findings about one string therefore share one range and differ in their messages.

The content gets the ordinary diagnostics of the schema (`schemaType`, `schemaEnum`, `schemaConst`, ...). It gets none of the diagnostics that explain what a YAML version reads (`schemaUnquotedString`, `schemaYaml11BooleanType`, `schemaYaml11NumberType`, `schemaYaml11Boolean`): their quick fixes rewrite one value of the document, and no quick fix rewrites text inside a string. The string itself keeps its own: a plain `yes` that holds content still gets `yaml11Boolean` and its fixes.

To switch off a diagnostic about embedded content, put the suppression comment above the line where the string starts, with the code of the diagnostic:

```yaml
# rlsp-yaml-disable-next-line schemaType
config: |
  mode: 0644
```

## Schema Validation Limits

Every `allOf`, `anyOf`, and `oneOf` branch of a schema is evaluated. To keep a complex or hostile schema from stalling the server, the work of one schema validation run is bounded in proportion to the size of the document, up to a fixed maximum, and the run returns at most 10,000 schema diagnostics. Content that a schema embeds in a string (`contentSchema`) is loaded at full length and up to the default nesting limit of 256 levels, whatever [`maxNestingDepth`](#maxnestingdepth) says, but it counts toward the depth of the string that holds it: schema validation checks nesting only down to a fixed depth, so the deeper a string sits in a document, the less of its content is checked, and what lies below that depth gets no diagnostic. Embedded content may itself embed content, to at most 8 levels of nesting. All documents of a multi-document file share these bounds.

When a run reaches any of these bounds, validation stops. Diagnostics found before that point are published; checks that had not finished report nothing, so the diagnostics may be incomplete, but the server never reports a problem the full run would not. The server then sends a `window/logMessage` of type Warning to the client's log, naming the schema URL and saying that validation is incomplete. The Warning is sent for every schema source, including Kubernetes auto-detection, and on every run that stops early; no diagnostic is added to the document. A run that completes sends no such Warning.
