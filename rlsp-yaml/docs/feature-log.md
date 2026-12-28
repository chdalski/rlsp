# Feature Log

User-facing feature decisions for rlsp-yaml, newest first.
Tiered by user impact, implementation feasibility, and
alignment with existing infrastructure.

<!--
Agent scope note (hidden from rendered docs):

This file is USER-FACING documentation. Entries describe
changes a user of the language server would notice — new
LSP capabilities, behavior changes visible in their
editor, settings that unlock new UX.

Do NOT add entries for:
- Internal refactors (e.g. "retrofit X to AST+formatter")
- Implementation rewrites that don't change user-visible
  behavior (same quickfix titles, diagnostics, output)
- Test infrastructure, audits, boundary-check additions
- Memory or plan-file updates

Internal changes belong in git history and the
corresponding plan file under `.ai/plans/`.
-->

**Tiers:**
- **1** — High impact, feasible now
- **2** — Medium impact, moderate effort
- **3** — Valuable but higher effort
- **4** — Niche or high effort / low return

---

### The Server Names Itself and Its Version [completed]

**Date:** 2026-12-28
**Description:** The answer to `initialize` now carries `serverInfo` with the name `rlsp-yaml` and the version of the server. A client can show which version runs; the reporter of GitHub issue 125 saw no version for the server in Neovim.
**Complexity:** Low
**Comment:** `serverInfo` is an optional part of the answer in the Language Server Protocol. The version is the one the crate was built with.
**Tier:** 3

### A Scalar Carries One Diagnostic About the YAML Versions [completed]

**Date:** 2026-12-28
**Description:** A plain scalar that the two YAML versions read differently could carry up to three diagnostics about that: the hint (`yaml11Boolean`, `yaml11Octal`, `yaml11Number`), the schema's warning `schemaYaml11Boolean`, also twice where two schemas want a string at one place, and an error that explains what the version reads (`schemaUnquotedString`, `schemaYaml11BooleanType`, `schemaYaml11NumberType`). It now carries one: the explained error, else the warning, once, else the hint. `mode: 0755` where the schema wants a string shows `schemaUnquotedString` alone, on a value and on a key under `propertyNames: {type: string}`; `enabled: yes` where it wants a boolean shows `schemaYaml11BooleanType` alone, also where another keyword at the place allows a string (`type: [string, boolean]` with `enum: [true, false]`); `name: yes` where it wants a string shows `schemaYaml11Boolean` alone. The quick fixes of a diagnostic that is no longer given are no longer offered. Beside an ordinary schema error (`schemaType` from a composition) the hint stays. The order is in the [configuration reference](configuration.md#one-diagnostic-per-scalar).
**Complexity:** Low
**Comment:** Decided by the user: the hint is dropped beside the explained error; the rest follows from rule 5 of "The Type of a Scalar": a hint warns where no schema says what was meant. The fixes that go would not satisfy the schema: the octal and decimal number for `0755` at a string, "Quote value" for `yes` at a boolean, the text for `1_000` at a number. A diagnostic that a comment suppressed drops nothing, so a suppressed error lets the warning or the hint stand: who switches off one code still sees the next. When schema validation ends early, a scalar it did not reach shows its hint.
**Tier:** 2

### A Key the Schema Names Gets No Hint About YAML 1.1 [completed]

**Date:** 2026-12-28
**Description:** In a document read as YAML 1.2, a mapping key that the schema of the file names at its place no longer gets a hint about YAML 1.1 (`yaml11Boolean`, `yaml11Octal`, `yaml11Number`): `on:` in a GitHub workflow was warned about although the workflow schema prescribes that key (GitHub issue 125). Named is what completion would offer there: the schema found for the mapping lists the key in `properties`, directly or through `$ref`, `allOf`, `anyOf`, `oneOf`, with a schema other than `false`. The new setting `yaml11KeysFollowSchema` (default `true`) brings the hints on named keys back when `false`. Every other key keeps its hint, and so does every value. The list of keys that are not named is in the [configuration reference](configuration.md#yaml11keysfollowschema).
**Complexity:** Medium
**Comment:** Decided by the user: neither YAML version tells keys from values when a plain scalar is resolved, so the user decides (rule 5 of "What the Server Answers"). The schema prescribes a key word for word, so the author has no other spelling to choose, while a value is the author's choice: there the hint, or the warning `schemaYaml11Boolean`, stays. The schema does not say which YAML version its program reads with; who feeds the file to a YAML 1.1 program sets `yaml11KeysFollowSchema` to `false` or `yamlVersion` to `1.1`. Three cases keep the hint although a reader might expect otherwise. A key in the value of a key that is a collection, although completion offers keys there: a schema cannot name a key that is a collection, so no schema says what was meant below it; the same holds below an alias key, which has no name. A key named only beside a `$ref`: JSON Schema 2020-12 lets keywords stand beside `$ref`, and the server ignores them there in every draft, as completion does, until `$ref` is read by the declared draft. A key whose lookup does not end: the path to a mapping is resolved within the step allowance of hover and completion, and all lookups of one file within a step budget of their own, since the document and the schema both come from outside; a key beyond it keeps its hint. A mapping used through an alias or merged in through `<<` is judged where it is written.
**Tier:** 1

### An Alias in a Key Under `propertyNames` Is the Node It Refers To [completed]

**Date:** 2026-12-23
**Description:** Checked against `propertyNames`, an alias is the node it refers to: the last node before it with that anchor (YAML 1.2.2, section 7.1). After `port: &a 8080`, the key `*a :` fails `propertyNames: {type: string}`; after `name: &a web` it passes, and after `flag: &a on` it passes in a document read as YAML 1.2 and fails in one read as YAML 1.1. The same holds for an alias inside a key that is a collection (`? [*a]`) and inside the node an alias in a key refers to. Every finding about that node stands on the alias, with `(key)` in its path, as an ordinary schema error without a quick fix and without a diagnostic that explains a YAML version: `*a :` after `mode: &a 0755` gets `schemaType`, not `schemaUnquotedString`. A node with two wrong items gives two errors on the alias. An alias with no anchor before it is not checked, and no tried schema reports the key because of it; `propertyNames: false` reports it. A key that refers to the mapping it stands in is checked as that mapping, down to the depth limit of schema validation. Until this change a key that is an alias, or holds one, was not checked for the alias at all.
**Complexity:** Medium
**Comment:** Decided by the user: JSON Schema knows no alias, so the user decides (rule 4 of "What the Server Answers"). A departure from yaml-language-server 2.0.0, which does not resolve an alias key: it is silent on one under `type: string` whatever the anchor holds, and tests the anchor's name against `enum`. A fix on the alias would have to rewrite the anchored node, not the key, so the finding is the ordinary error; the hint on the anchored scalar is unchanged. One node is validated once for each alias that refers to it, within the step, depth and diagnostics limits of schema validation, and the text read in it counts toward the step limit each time; two keys that refer to their own mapping, under a schema that checks keys with itself, use up the step limit, and the client is told that validation is incomplete. Two inconsistencies stay until aliases are resolved in all of schema validation: an alias that is a value still gets "expected …, got unknown", and an alias key is still skipped by `properties`, `required`, `additionalProperties` and the other keywords that look a key up by its name. The anchors of a document are collected only when an alias in a checked key asks, by the table that the duplicate-key check uses; YAML embedded in a string has its own anchors.
**Tier:** 3

### `propertyNames` Checks a Key as the YAML Version Reads It [completed]

**Date:** 2026-12-23
**Description:** `propertyNames` used to test every key as a string, whatever the document read in it, and skipped a key that is a sequence or a mapping. It now validates the key itself, as the YAML version of the document reads it. Under `propertyNames: {type: string}`: `on:` is a string in a document read as YAML 1.2 and carries the hint `yaml11Boolean` alone, and a boolean in one read as YAML 1.1, where it gets `schemaUnquotedString` with the fix that quotes the key; `"off":` and `!!str yes:` get nothing in both; `0755:` is a number in both and gets `schemaUnquotedString`; `1_000:` is a string for YAML 1.2 and a number for YAML 1.1; `true:`, `12:` and `? [k]` get `schemaType` in both. A key that is a collection is checked in full: `? [k]` under `propertyNames: false` was silent and is reported. The keywords for strings (`pattern`, `minLength`, `maxLength`, `format`) no longer test a key that is no string: `12:` under `propertyNames: {pattern: "^[a-z]+$"}` was an error and passes. `enum` and `const` compare the reading: `12:` no longer matches the listed text `"12"`. The key itself no longer gets the warning `schemaYaml11Boolean`; the hint stands there. The path in a message about a key ends in `(key)`, where it used to be the path of the mapping. Looked up in the schema (`properties`, `patternProperties`, `additionalProperties`, `required`, the dependency keywords, `unevaluatedProperties`) a key stays the text as written.
**Complexity:** Medium
**Comment:** Decided by the user: checked against `propertyNames`, a key is its reading in the document's version, as with yaml-language-server 2.0.0. JSON Schema says the tested name "will always be a string"; that describes JSON and does not say what a YAML key that is a number is. The same sentence is why schema authors leave `type` out under `propertyNames`, so the keywords for strings pass a key that is no string, as they pass any instance that is no string. A key without a JSON value to compare (a collection, an integer outside 64 bits, an infinity) fails `enum` and `const` where no listed value has its type, and is not judged where one has; `uniqueItems` and the keywords for numbers do not judge such a node in a key either, so `12345678901234567890:` under `propertyNames: {not: {maximum: 7}}` was an error and is not reported. A key that is an alias or holds one was not checked for the alias at first; it now is, see "An Alias in a Key Under `propertyNames` Is the Node It Refers To". In YAML embedded in a string, which is read as YAML 1.2, `on:` gets nothing and `0755:` the ordinary `schemaType` on the string.
**Tier:** 2

### The Hints About the Other YAML Version Offer Quick Fixes on a Key [completed]

**Date:** 2026-12-23
**Description:** Replaced in part on 2026-12-23: schema validation no longer gives a key itself the warning `schemaYaml11Boolean`, so only the hint offers this fix there (see "`propertyNames` Checks a Key as the YAML Version Reads It"). A hint about the other YAML version on a mapping key (`on: 1`, `0755: 1`, `1_000: 1`) offered no quick fix. It now offers the fixes that leave the key one key for both versions. `yaml11Boolean` and `schemaYaml11Boolean` offer one fix, "Make the key text: "on"", and the message of the hint on a key no longer advises to use `true`. `yaml11Octal` offers the decimal number and the text, not the `0o` spelling. `yaml11Number`, `schemaUnquotedString` and `schemaYaml11NumberType` offer on a key what they offer on a value, and `schemaYaml11BooleanType` offers "Convert to boolean" where the schema itself wants a boolean as the key. Each fix is offered disabled, with the reason, where the rewritten key could become the same key as another one of its mapping under YAML 1.1 or YAML 1.2, where an alias or a merge key uses the key or its mapping, and where the text after the edit would not load to the same data but for that key. A scalar inside a key that is a sequence or a mapping (`? [yes]`) used to get its fixes without that check; they are now offered disabled. The fixes of the first eight keys of one code in a request are checked; those of further keys are offered disabled, and values are never counted. The list is in the [configuration reference](configuration.md#quick-fixes-on-a-mapping-key).
**Complexity:** Medium
**Comment:** Decided by the user for the boolean hint: on a key it offers only the fix that keeps the key text. "Convert to boolean" on a key belongs to the explained error, where the schema itself wants a boolean as the key; the document reads `on` as text, so `true` in its place is another key. The check is the one the `largeIntegerKey` fix already made, now made by the shared rewrite for every fix that writes a key, with the new spelling as its input.
**Tier:** 2

### Diagnostics About YAML Embedded in a String Stand on the String [completed]

**Date:** 2026-12-23
**Description:** A schema can describe YAML inside a string (`contentSchema`). The diagnostics about that content used to carry the line and column inside the string's text, so they appeared somewhere else in the file: with `a: yes` above `e: 'a: yes'`, a finding about the content of `e` could land on the value of `a`, and a quick fix offered there rewrote that value. Every diagnostic about embedded content now stands on the string that holds it, of content in content on the outermost string, and its message names the place inside (`e.(content).a`). The content no longer gets the diagnostics that explain what a YAML version reads (`schemaUnquotedString`, `schemaYaml11BooleanType`, `schemaYaml11NumberType`, `schemaYaml11Boolean`): where a document would get one of the three errors, the content gets the ordinary `schemaType`, `schemaEnum` or `schemaConst`, and it gets no `schemaYaml11Boolean` warning. A suppression comment above the line where the string starts now switches a finding about its content off.
**Complexity:** Low
**Comment:** A defect. An explaining diagnostic brings a quick fix, and no quick fix can rewrite text inside a string, so the ordinary diagnostic stands there. What else changes: `enum` and `const` of one schema that both reject a value of the content report one diagnostic each, where the explaining error was given once; two findings of one code in one string are two diagnostics on one range; a comment with `schemaUnquotedString` or another of the four codes no longer suppresses anything about content, the ordinary code does. Embedded content is read as YAML 1.2 also inside a document read as YAML 1.1, so the entry "A YAML 1.1 Warning No Longer Makes a Tried Schema Fail", which says such a document is unchanged, holds for the document's own values, not for content embedded in it. The string that holds the content keeps the diagnostics and fixes of its own spelling.
**Tier:** 2

### Each Value Gets the Quick Fixes of Its Own Diagnostic [completed]

**Date:** 2026-12-23
**Description:** Replaced in part on 2026-12-23: a diagnostic on a mapping key now offers the fixes of a key (see "The Hints About the Other YAML Version Offer Quick Fixes on a Key"). The quick fixes "Quote value" and "Convert to boolean" of the schema diagnostics `schemaYaml11Boolean` and `schemaYaml11BooleanType` used to look for the one YAML 1.1 boolean on the diagnostic's line. Two such values on a line (`a: [yes, no]`) got no fix, and a diagnostic on a key rewrote the value beside it: with `on: yes` under `propertyNames: {type: string}`, the fixes offered for the warning on `on` changed `yes`. A fix now serves only the value that its diagnostic covers from start to end. Each of two values on a line gets its own fixes, a value that is the whole document (`yes`) gets them too, and a diagnostic on a mapping key offers no fix.
**Complexity:** Low
**Comment:** A defect, fixed ahead of the changes that put more diagnostics on keys. The fixes of `yaml11Boolean`, `yaml11Octal`, `yaml11Number` and `schemaUnquotedString` already compared the columns; they now compare the line of the end as well. Fixes for diagnostics on keys follow with the check that a rewritten key does not fall together with another key of its mapping.
**Tier:** 2

### A YAML 1.1 Warning No Longer Makes a Tried Schema Fail [completed]

**Date:** 2026-12-23
**Description:** `anyOf`, `oneOf`, `not`, `if` and `contains` try a schema on a value. In a document read as YAML 1.2, a plain `on`, `yes` or `off` is a string, and at a place for strings it gets the warning `schemaYaml11Boolean`. That warning used to count as a failure of the tried schema: `k: on` under `anyOf: [{type: string}, {type: null}]` got the error "does not match any of the 2 allowed schemas". The warning is now given only where the value is reported, so it no longer makes a tried schema fail; JSON Schema lets a schema fail only for a violation.
**Complexity:** Low
**Comment:** A defect, fixed ahead of the change that checks mapping keys against `propertyNames`, where it would have reached keys. What else changes in a document read as YAML 1.2: under a `oneOf` of two schemas that both take a string, `on` gets "matches 2 of the 2 oneOf schemas" where it got "does not match any"; `not: {type: string}` reports `on`; `if: {type: string}` takes `then`; `[on]` satisfies `contains: {type: string}`, and `[on, a]` with `maxContains: 1` is reported. In a passing branch the value carries the hint `yaml11Boolean` alone, since the schema warning is given only where the value itself is reported. A document read as YAML 1.1 is unchanged: there `on` is a boolean.
**Tier:** 2

### A Key That Is a Large Integer Gets a Warning and a Quote Fix [completed]

**Date:** 2026-12-22
**Description:** A mapping key that is an integer outside the signed 64-bit range (`99999999999999999999`) gets the warning `largeIntegerKey`, in a document of either YAML version: programs read such a number differently, and some round it, so that two different keys become one and an entry is lost without a message. The quick fix "Make the key text" puts the key in double quotes and changes nothing else; it is offered disabled, with the reason, where the quoted key could become the same key as another one, where an alias or a merge key uses the key or its mapping, and where the text with the quotes would not load to the same data. The details, and what the warning leaves out, are in the [configuration reference](configuration.md#duplicatekeys).
**Complexity:** Medium
**Comment:** User decision of 2026-12-22, after the Security Engineer's advice. The duplicate-key check compares such keys by their text, because the parser gives no value for them, and so cannot see two numbers that a program rounds to one. Measured: go-yaml 2.4.0 and 3.0.1, sigs.k8s.io/yaml 1.6.0, `yaml` 2.9.1 with `uniqueKeys: false` and js-yaml 5.6.1 with `json: true` read `99999999999999999999` and `99999999999999999998` as one key and keep the last entry without a message; PyYAML 6.0.5 and ruamel.yaml 0.19.1 keep two keys. In quotes the two stay distinct in all seven. The limit is the signed 64-bit range: from 2^53 on JavaScript programs round too, but a warning there would mark ordinary IDs of 17 to 19 digits that Go and Python read exactly. Between 2^63 and 2^64−1 the warning is given although go-yaml 3.0.1 reads such keys exactly, as unsigned integers. Left out: hexadecimal keys (go-yaml reads a large one as a string), and the `0o`, binary, base-60 and `_` forms, which the trigger does not reach because it asks the parser two questions and holds no list of spellings; of these, go-yaml 3.0.1 merges two keys of the `_` form, and in a document read as YAML 1.1 two keys of the form `0099999999999999999999`. A key with a written tag is left out too (go-yaml 3.0.1 rejects `!!int 99999999999999999999`). Reading such a key as text was declined: the plain key beside the quoted one would become one key, which all measured programs but one read as two. The warning is about programs, not about the other YAML version, so it is not bound to a document read as YAML 1.2 (rule 5 of "The Type of a Scalar"). The fix is disabled where a merge key brings the key's mapping into another mapping: there the quoted key would stand beside the plain key of that mapping (measured by the Security Engineer with PyYAML 6.0.5, ruamel.yaml 0.19.1, `yaml` 2.9.1 with `merge: true`, go-yaml 3.0.1 and sigs.k8s.io/yaml 1.6.0). It is disabled for the same reason where an alias may bring the key's mapping into a key that is a collection: with `b: &b {N: 1}` and the keys `? *b` and `? {"N": 1}`, ruamel.yaml 0.19.1 (round-trip loader) loads two keys before the fix and fails with a duplicate-key error after it (measured by the Reviewer). It is disabled too where the mapping has the same key twice: with one of the two in quotes the `duplicateKey` error would disappear and both entries would stay.
**Tier:** 2

### A Key That Only YAML 1.2 Takes for a Duplicate Is Explained [completed]

**Date:** 2026-12-22
**Description:** `yes` beside `"yes"` is one key for YAML 1.2 and two keys for YAML 1.1; so are `0o17` beside `15`, `012` beside `12`, `1e3` beside `1000.0`. In a document read as YAML 1.2 the `duplicateKey` message now says so (`… in YAML 1.2; YAML 1.1 reads two different keys`), and the quick fix "Treat this file as YAML 1.1" writes the modeline `# yaml-language-server: $yamlVersion=1.1` as the first line. The fix is not offered in a document with a `%YAML` directive. It is offered disabled, with the reason, where the file read as YAML 1.1 still holds a duplicate key, and where the new line would push a `$schema` or `$tags` modeline out of the lines that are read. The details are in the [configuration reference](configuration.md#duplicatekeys).
**Complexity:** Medium
**Comment:** User decision of 2026-12-22: the server reads and reports by the YAML version of the document alone, and hints about the other version appear only in a document read as YAML 1.2. A file written for a YAML 1.1 program is correct with such a pair, and the bare error did not say so. The explanation appears only where YAML 1.1 reads a value from both keys and exactly one earlier entry has the key: a statement about two keys that nobody has read would be a guess, and the fix would hide a possible duplicate. An existing `$yamlVersion` modeline is rewritten only where the parser knows the line as a comment and the comment holds nothing after its value: a line of a block scalar can read like a modeline, and a note of the author after the value would be lost (rule 2 of "Text the Server Writes"). In a document read as YAML 1.1 nothing changes.
**Tier:** 2

---

### Quick Fixes Remove One Entry of a Duplicate Key [completed]

**Date:** 2026-12-22
**Description:** A `duplicateKey` diagnostic offers two quick fixes: "Remove this entry", for the entry of the reported key, and "Remove the earlier entry on line N", for the nearest earlier entry with the same key. A fix deletes the text of that one entry. It is offered disabled, with the reason, where the removal would do more: a comment in or next to the entry would be lost or would belong to another entry; the key is an alias or the merge key `<<`; the entry defines an anchor that an alias outside it uses; a modeline would move into the first ten lines; or the text without the entry would not load to the same documents without that entry. The fixes of the first eight duplicate keys of a request are checked; those of further ones are offered disabled. The list is in the [configuration reference](configuration.md#duplicatekeys).
**Complexity:** Medium
**Comment:** User decision of 2026-12-22: the formatter no longer removes an entry, because which of two entries is the right one is the author's choice; the fixes let the author make it. The fixes stand on the diagnostic, which stands on the later key: a second diagnostic on the earlier key would report one duplicate twice. A fix that cannot be applied is shown disabled with its reason and not left out, so the author sees why (rule 2 of "Text the Server Writes" for comments). The limit per request exists because each checked fix loads the text and one line can hold any number of duplicate keys.
**Tier:** 2

---

### Two Keys Are the Same Key When They Have the Same Type and Value [completed]

**Date:** 2026-12-22
**Description:** `duplicateKey` no longer compares the text of two keys. Two keys are the same key when the parser reads the same type and value in them, in the YAML version of their document. Reported now, not before: `true` beside `True`, `~` beside `null` or an empty key, `0x1F` beside `31`, `012` beside `12`, `1.0` beside `1.00`, `.inf` beside `+.inf`, `0.0` beside `-0.0`, `.nan` beside `.NaN`; and in a YAML 1.1 document `yes` beside `true` or `on`, and `010` beside `8`. Reported before, not now: `1` beside `"1"`, `!!str 1` beside `1`, `!foo a` beside `a`; in a YAML 1.1 document `yes` beside `"yes"` and `2001-12-14` beside `"2001-12-14"`; and two alias keys of one name when the anchor was defined anew between them. Where the two keys are spelled differently, the message names the earlier key and its line (`Duplicate key: 'True' is the same key as 'true' on line 1`); for two keys spelled alike it is unchanged. The table and the cases the server does not compare by value are in the [configuration reference](configuration.md#duplicatekeys).
**Complexity:** Medium
**Comment:** User decisions of 2026-12-22. YAML 1.2.2 and YAML 1.1 (section 3.2.1.3) make two scalars equal when their tag and canonical form are equal. Departures from the section, kept on purpose: (1) `!!merge <<` beside `<<` is reported though the tags differ, since both are the merge key of their mapping. (2) An integer outside 64 bits and a decimal that overflows a 64-bit float are the same key only with equal tag and text, so `99999999999999999999` beside `+99999999999999999999` is not reported: the parser gives no value for the integer, and for the decimal an infinity the text does not spell, and a missed duplicate costs less than a report on two different numbers. (3) A YAML 1.1 timestamp is compared by its text, so two spellings of one instant are not reported: no date is computed. (4) Collection keys are not compared, and an alias key is compared by its name and the anchor it refers to, not with the node it stands for; a later plan takes these. (5) Two texts that round to one 64-bit float (`0.1` and `0.10000000000000000001`) are one key though their canonical forms differ, because the parser reads one value from both; this includes a decimal too small for a float, which is zero (`1e-400` beside `0.0` or `1e-500`). In every case without a known value, an unknown value never makes two different keys one.
**Tier:** 1

---

### Quotes and Tags Go Only Where YAML 1.1 and YAML 1.2 Read the Same Data [completed]

**Date:** 2026-12-22
**Description:** What `formatRemoveUnneededQuotes` and `formatRemoveRedundantTags` remove no longer depends on the YAML version of the file. Quotes or a tag go only where YAML 1.2 and YAML 1.1 both read, from the text without them, the type and value it has with them. Kept now in a file of YAML 1.2, removed before: the quotes of `"yes"`, `"y"`, `"1_000"`, `"0b101"`, `"22:22"` and `"2001-12-14"`, and the tags of `!!str yes`, `!!str 2001-12-14`, `!!int 012`, `!!int 0o17`, `!!float 1e3` and of an integer outside 64 bits (`!!int 99999999999999999999`). Kept now in a file of YAML 1.1, removed before: the tag of `!!int 0o17`. Removed now in a file of YAML 1.1, kept before: the tags of `!!int 1`, `!!int 0x1F`, `!!float 1.5` and of every other number both versions read alike. A string that looks like a number or a date to a more lenient program keeps its quotes and its `!!str` tag in every file, where a file of YAML 1.2 lost them before: `"1.2.3"`, `"192.168.1.1"`, `"8080:80"`, `"1,000"`, `"0:30"`, a string of dots. A `%YAML` directive changes nothing here either.
**Complexity:** Medium
**Comment:** User decisions of 2026-12-22. The server cannot know which program loads a file: a file without a modeline may be read by a YAML 1.1 program, and removing the quotes of `"yes"` there turns a string into a boolean. So the formatter removes on its own only what is safe for both versions; reading and reporting still follow the YAML version of the document alone. The safety net stays as a named exception to the rule that the server holds no list of spellings: PyYAML and the JavaScript libraries load a timestamp for `2001-12-14 21:59:43.10 -5`, and programs of the YAML 1.1 family read `0:30`, a lone `.` or `0_8` as numbers; nobody measured every program. A tag of another type than string is judged by the two versions alone (`!!int 1` loses its tag): the net guards strings. `!!int 012` keeps its tag because without it YAML 1.2 reads 12 and YAML 1.1 reads 10. [`configuration.md`](configuration.md#strings-that-look-like-a-number-or-a-date-keep-their-quotes-and-their-tag) lists the net as a deviation.
**Tier:** 2

---

### The Formatter No Longer Removes Duplicate Keys [completed]

**Date:** 2026-12-22
**Description:** The setting `formatRemoveDuplicateKeys` is removed. With it on, the formatter deleted every entry whose key came again further down and kept the last one. The formatter now never removes an entry: a mapping with equal keys comes out with all of them, and the `duplicateKey` diagnostic reports them as before. A client that still sends the setting gets no message; the server ignores it like any key it does not know.
**Complexity:** Low
**Comment:** User decision of 2026-12-22. A duplicate key is an error in YAML 1.1 and in YAML 1.2, and which of the entries is the right one is the author's choice, not the formatter's; neither Prettier nor the Red Hat YAML language server removes one. The setting could also delete an entry that another YAML version reads as a different key.
**Tier:** 2

---

### "Convert quoted string to …" Follows the Document's YAML Version [completed]

**Date:** 2026-12-21
**Description:** The code action that removes the quotes of a quoted boolean is offered where the text, without quotes, is a boolean in the YAML version of its document. In YAML 1.2 that is `"true"` and `"false"` as before, and now also `"True"`, `"TRUE"`, `"False"` and `"FALSE"`. In YAML 1.1 it is also offered on `"yes"`, `"no"`, `"on"`, `"off"`, `"y"`, `"n"` and their title-case and upper-case spellings. On a key it is offered as on a value. It is no longer offered in two cases. First, on a scalar with a tag the author wrote (`!!str "true"`, `!mytag "true"`): the tag fixes the type, so the text without quotes would not become a boolean. Second, on a key whose mapping already has a key that reads as the same boolean (`yes: a` beside `"on": b` in YAML 1.1, `true: a` beside `"True": b`): a program that loads the file would take the two keys for one and drop a value. The keys are compared as a YAML 1.2 program and as a YAML 1.1 program read them, whatever the version of the document, because a program may ignore the `%YAML` directive; so `yes: a` beside `"True": b` gets no action in any file. An alias key (`*k :`) and a merge key (`<<:`) in the mapping count as such a key, because the check does not follow what they bring in. For the same reason it is not offered on a scalar inside a key that is itself a sequence or mapping (`["on"]: b`).
**Complexity:** Low
**Comment:** The action compared the text with `true` and `false` itself, which is a reading of a scalar, and the project rule says the parser reads and the server only reports. It now asks the parser. The two cases without an action follow from the rule that an edit the server writes changes what it says it changes and nothing more (rule 1 of "Text the Server Writes"): on a tagged scalar the action would change nothing of the data under a title that promises a boolean, and beside a key of the same boolean it would lose an entry. When this was written the duplicate-key diagnostic compared keys as text and would not have shown that loss; it compares them by their reading now (entry "Two Keys Are the Same Key When They Have the Same Type and Value"), and the action still must not cause it. On a key the action is offered as on a value, because the author asks for it: the rule that a key is the text as written says how the server compares keys, not what an action the author chooses may write.
**Tier:** 2

---

### Semantic Highlighting Colours a Value by Its Type in the Document's YAML Version [completed]

**Date:** 2026-12-21
**Description:** A plain value gets its colour from the type it has in the YAML version of its document: a boolean or null is a keyword, an integer or float a number, everything else a string. In YAML 1.2, `yes`, `no`, `on` and `off` are now strings and no longer keywords, and `0x1F`, `0o17`, `.inf`, `.nan`, `+42` and `.5` are now numbers. In YAML 1.1, `yes` and `on` stay keywords, `1_000`, `0b101` and `22:22` are numbers, and `1e3` and `0o17` are strings. A tag the author wrote decides: `!!str true` is a string, `!!bool yes` a keyword. A quoted value stays a string, and a YAML 1.1 date is a string, because the token types know no date.
**Complexity:** Low
**Comment:** The highlighter had its own list of words and its own number pattern, which agreed with neither YAML version: it coloured `yes` as a keyword in a YAML 1.2 file, where every YAML 1.2 program reads text, and left `0x1F` as text. It now takes the type from the parser, so the colour shows what a program will load. Follows from the project rule that the parser says what type a scalar has and the server only reports it.
**Tier:** 2

---

### A YAML 1.1 Timestamp With a One-Digit Month or Day Keeps Its Quotes [completed]

**Date:** 2026-12-21
**Description:** Replaced in part on 2026-12-22: which quotes and tags stay no longer depends on the YAML version (see "Quotes and Tags Go Only Where YAML 1.1 and YAML 1.2 Read the Same Data"). In a file of YAML version 1.1, a quoted string such as `"2001-1-1 1:00:00"` or `"2001-1-1T1:00:00Z"` keeps its quotes under `formatRemoveUnneededQuotes`, and `!!str 2001-1-1 1:00:00` keeps its tag under `formatRemoveRedundantTags`. The formatter removed both before, and a YAML 1.1 program then loaded a timestamp where a string stood. Every other string prints as before.
**Complexity:** Low
**Comment:** The formatter now asks the parser which strings YAML 1.1 reads as another type than YAML 1.2, in place of its own list of boolean words and its own binary pattern; the YAML 1.1 timestamp page lets a date with a time write its month and day with one digit, which the formatter's own date check (four digits, two, two) missed. The formatter keeps its wider safety net beside the parser's answer: a text in the alphabet of a number (`1,000`, `1e3`, `.`), a `0x` number, and a text that starts with a date keep their quotes although the YAML 1.1 schema reads some of them as text, because readers of YAML 1.1 differ. Found while rebuilding the check; a comparison of the old and the new check over generated strings showed no other difference. Since 2026-12-22 the parser reads a timestamp with blanks before its offset (`2001-12-14 21:59:43.10 -5`) as a string, as the pattern of the timestamp page says (user decision of 2026-12-21): semantic highlighting colours it as a string, and a written `!!timestamp` on it has no value for `enum`, `const` and `uniqueItems`. PyYAML and the JavaScript libraries read a timestamp from it, so the formatter's safety net keeps its quotes and its `!!str` tag in a file of YAML version 1.1, as before.
**Tier:** 2

---

### Every Spelling the YAML Versions Read Differently Gets a Hint, and a Number Site Explains It [completed]

**Date:** 2026-12-21
**Description:** Replaced in part on 2026-12-28: the hint and the error no longer stand side by side on one scalar (see "A Scalar Carries One Diagnostic About the YAML Versions"). Replaced in part on 2026-12-23: a hint on a mapping key now offers quick fixes (see "The Hints About the Other YAML Version Offer Quick Fixes on a Key"). The server takes "does the other YAML version read this differently" from the parser's two readings of the text, and no longer from its own lists of YAML 1.1 words. Five things follow. (1) In a document read as YAML 1.2, the new hint `yaml11Number` (Information) marks a plain scalar that one version reads as a number and the other as text: `1_000`, `0b101` and `22:22` are numbers in YAML 1.1 only, `0o17`, `1e3` and `0899` in YAML 1.2 only. Its quick fix writes the spelling that both versions read as YAML 1.2 reads the value now: quotes where that is text, the decimal number (`15`) where it is a number. (2) Where the schema expects a number — through `type`, or an `enum` or `const` that holds it — and the document's version reads text while the other reads that number, the new error `schemaYaml11NumberType` stands in place of `schemaType`, `schemaEnum` or `schemaConst`: `replicas: 1_000` in YAML 1.2, `mode: 0o17` in YAML 1.1. It says what each version reads, and "Write as 1000" writes the decimal. (3) `schemaYaml11BooleanType` is also given against an `enum` or `const` of booleans (`debug: yes` against `enum: [true, false]`). (4) In a document read as YAML 1.2, a string site explains `0o17` and `1e3` with `schemaUnquotedString`, as it already did for `0644`. (5) A scalar with a tag the author wrote gets none of `yaml11Boolean`, `yaml11Octal`, `yaml11Number` and `schemaYaml11Boolean`, no quick fix of them, and `schemaType` in place of `schemaYaml11BooleanType`: `!!str yes` and `!mytag yes` were hinted at before. A signed `-0755` now gets the `yaml11Octal` hint.
**Complexity:** Medium
**Comment:** User decisions of 2026-12-20 (rules 1, 3 and 5 of "The Type of a Scalar"): a written tag fixes the type, a site explains an ambiguous spelling wherever a fix exists, and hints about the other version exist only in a document read as YAML 1.2. A quick fix writes a number only when both versions read it back as the number meant; where no such spelling exists the error stays the ordinary one and the hint is not given, since a diagnostic that explains owes a fix: an integer too large for 64 bits, a float that needs an exponent (`1e20` is text in YAML 1.1), an infinity. For the same reason "Octal number for YAML 1.2" of `yaml11Octal` is no longer offered for a number too large for 64 bits. A quick fix is offered only where the condition of its diagnostic holds in the document as the server read it, so a hint's fix never changes a document read as YAML 1.1. The hint and the error stand side by side on `replicas: 1_000` in YAML 1.2, as `yaml11Octal` and `schemaUnquotedString` do on `0644`. A hint on a mapping key has no quick fix, as before. `yaml11Number` is Information and not a Warning like `yaml11Boolean`: its forms are rarer than the boolean words, and a Warning on every `22:22` would bury the others. A fix checks the condition of its diagnostic again because the diagnostic comes back from the client and can be stale: the text or the version of the document may have changed since the server published it.
**Tier:** 1

---

### Each Document Is Read as Its YAML Version Says [completed]

**Date:** 2026-12-21
**Description:** Replaced in part on 2026-12-22: the setting `formatRemoveDuplicateKeys` no longer exists, and the formatter removes no entry (see "The Formatter No Longer Removes Duplicate Keys"); and which quotes and tags the formatter keeps no longer depends on the YAML version (see "Quotes and Tags Go Only Where YAML 1.1 and YAML 1.2 Read the Same Data"); and compared with another key of its mapping, a key is no longer the text as written: `yes:` and `true:` are one key in a YAML 1.1 document (see "Two Keys Are the Same Key When They Have the Same Type and Value"). The server reads a plain scalar without a tag as the YAML version of its document says, and no longer as YAML 1.2 everywhere. The version of a document is its `%YAML` directive (below 1.2 means YAML 1.1), else the `$yamlVersion` modeline of the file, else the setting `yamlVersion`, else 1.2; each document of a file follows its own directive, and a change of the setting applies to open documents at once. In a document read as YAML 1.1: `enabled: yes` is a boolean and passes `type: boolean` and an `enum` of booleans; `mode: 0755` is the octal number 493 for `type`, bounds, `enum` and `const`; `22:22` is the number 1342; `0899` is a string. The outline shows these types. Where the schema expects a string and YAML 1.1 reads a number or a boolean that YAML 1.2 does not read the same (`yes`, `0755`, `1_000`, `22:22`), the error `schemaUnquotedString` names YAML 1.1 and the reading and offers "Quote as string"; a number both versions read alike (`8080`) keeps `schemaType`. The string keywords (`pattern`, `minLength`, `maxLength`, `format`) do not apply to a scalar read as a number or a boolean. The hints about YAML 1.1 (`yaml11Boolean`, `yaml11Octal`, `schemaYaml11Boolean`, `schemaYaml11BooleanType`) are given per document, to those read as YAML 1.2. A `%YAML 1.2` document in a file of version 1.1 is read and validated as YAML 1.2. What does not follow the version: a tag the author wrote (`!!str yes` is a string), and a mapping key, which is the text as written (`on:` matches the schema property `on`; `yes:` and `true:` are two keys). The formatter and the code actions read the text they produce the way the document was read. Duplicate-key removal (`formatRemoveDuplicateKeys`) compares the tag and the text of two keys as every reader of the text gives them and removes a key only when all agree: in a file of version 1.1, or in a `%YAML 1.1` document, `yes:` and `"yes":` both stay, as do `1e3:` and `"1e3":`; `a:` and `"a":` are one key in both versions (they were kept as two in version 1.1 before).
**Complexity:** High
**Comment:** User decisions of 2026-12-20: the parser reads, by the written tag or else the schema of the document's YAML version, and the server reports. This ends the interim state of the entry below: in a document read as YAML 1.1, `0644` at a string site is explained, `0899` is a string, and the bounds of `0644` are checked against 420. Two rules for YAML that JSON Schema does not know: (1) every scalar type JSON Schema has no name for counts as a string for schema validation — a plain date of YAML 1.1 (`2001-12-14`), a written `!!timestamp` or `!!binary`, a local tag (`!custom x`) — so `type: string`, `pattern`, `format`, `enum` and `const` see its text, and it gets no diagnostic in one version that it does not get in the other; (2) a merge key `<<` is an ordinary key for schema validation: the schema sees the key `<<` and its value, not the merged entries. The formatter stays wider than the reading on purpose: quotes, tags and keys that a YAML 1.1 program needs stay in a `%YAML 1.2` document of a file of version 1.1, because such a program may ignore the directive. Further decisions of this entry, each with its reason. (a) The `%YAML` directive goes before the modeline and the setting because it is what every program that reads the file sees; a version above 1.2 reads as YAML 1.2. (b) A date of YAML 1.1 counts as a string in schema validation because JSON Schema has no type for a date; so it gets the same diagnostics in both versions and no hint. Not caught: at a string site PyYAML and the JavaScript library `yaml` hand their program a date object. (c) `formatRemoveRedundantTags` removes a tag only where readers agree on the reading without it: `!!timestamp 2001-12-14`, `!!bool yes` and `!!int 0x1F` keep their tags in a file of version 1.1, because a YAML 1.2 reader would load a string without them. (d) Duplicate-key removal compares two keys under every reader of the text because removing a key that some reader takes for another key loses that reader's data. (e) A reload after a change of `yamlVersion` passes the version of the setting, and each open text keeps its own modeline; the settings object carries no modeline, because a modeline belongs to one text and would otherwise be applied to all of them. (f) The message of `schemaUnquotedString` shortens a text longer than 100 characters, so that a long scalar is not repeated in full in a diagnostic.
**Tier:** 1

---

### A Number With a Leading Zero Is a Number, and a String Site Explains It [completed]

**Date:** 2026-12-21
**Description:** Replaced in part on 2026-12-22: the setting `formatRemoveDuplicateKeys` no longer exists, and the formatter removes no entry (see "The Formatter No Longer Removes Duplicate Keys"). A plain `0644`, `007` or `-0644` is a decimal integer, as YAML 1.2.2 section 10.3.2 says; the server took it for a string before. Five things follow. (1) At an integer or number site it passes the type check, and bounds, `enum`, `const` and `uniqueItems` see its decimal value: `defaultMode: 0644` passes `type: integer` and is checked against 644. The outline shows it as a number. (2) Where the schema expects a string — through `type`, or an `enum` or `const` that holds the text — the new error `schemaUnquotedString` stands in place of `schemaType`, `schemaEnum` or `schemaConst`: it names the number YAML 1.2 reads, and its quick fix "Quote as string" writes the text in quotes. The string keywords (`pattern`, `minLength`, `maxLength`, `format`) do not apply to the number. (3) The warning `schemaYaml11Octal` is gone, without an alias: a suppression comment that names it suppresses nothing. (4) The hint `yaml11Octal` says what each version reads ("the octal number 493 in YAML 1.1 and the decimal number 755 in YAML 1.2"), is given only where the two values differ (not for `007`) and not for a scalar with a written tag, and offers three quick fixes named by what the author meant: "Octal number for YAML 1.2: 0o755", "Decimal number: 755", "Text: "0755"". They replace "Quote as string" and "Convert to YAML 1.2 octal". (5) The formatter follows the reading: with `formatRemoveRedundantTags`, `!!int 012` loses its tag under YAML 1.2 and keeps it under YAML 1.1, and duplicate-key removal keeps `012:` beside `"012":`, which are an integer and a string.
**Complexity:** Medium
**Comment:** User decisions of 2026-12-20. A program that loads the file gets the number 644 for `version: 0644`, whatever the schema says, so a string site gets an error that explains the spelling and not a warning; the author can switch it off with a suppression comment. Until the server reads a document in mode 1.1 with the YAML 1.1 types, it reads a leading-zero number there as YAML 1.2 does: `0644` at a string site gets the ordinary type error, `0899` (a string in YAML 1.1) gets a false type error at a string site and passes an integer site, and the bounds of `0644` are checked against 644, not against the octal value 420. Completion inserts a string value of an `enum` in double quotes where the plain text would load as another type (`"0644"`, `"123"`, `"true"`, `"null"`). Reasons for three choices above. `schemaYaml11Octal` has no alias because the release carries other breaking changes, and who had silenced the warning sees the new error once. `yaml11Octal` needs two different values because it is a hint that the versions disagree, and `007` is 7 in both. The fix to `0o755` is offered although a strict YAML 1.1 reader takes that spelling as text: it keeps the value readable as a file mode, and its title names YAML 1.2. The interim state this entry describes for files of version 1.1 ended with "Each Document Is Read as Its YAML Version Says".
**Tier:** 1

### Schema Checks Read a Scalar's Number From Its Tag, and Compare Numbers by Value [completed]

**Date:** 2026-12-21
**Description:** Four changes to JSON Schema validation. (1) `enum`, `const` and `uniqueItems` take two numbers for equal when their value is equal, as JSON Schema says in every draft: `1.0` passes `const: 1` and `enum: [1]`, `1` passes `const: 1.0`, and `[1, 1.0]` under `uniqueItems: true` is reported as holding a duplicate. Before, a number written with a fraction or an exponent never equalled one written without. (2) The numeric keywords (`minimum`, `maximum`, `exclusiveMinimum`, `exclusiveMaximum`, `multipleOf`) apply to a scalar that the parser reads as a number, where they applied to every unquoted scalar whose text looked like one. A scalar with a written tag of another type (`!!str 5`, `!custom 5`) gets no numeric check, and a quoted scalar tagged as a number (`!!int "5"`) gets it. `-0o10` and `+0x1F` are strings in YAML 1.2 and get none; `+.inf` is a float and gets it; `!!float 5` is the number 5. (3) A tag on a text that is no value of its type (`!!int abc`, `!!bool yes`, `!!null x`) still names the type for `type`, and `enum`, `const` and `uniqueItems` skip the scalar, since its value is not known; before, `!!bool yes` counted as `false` and `!!null x` as null. (4) The string keywords (`minLength`, `maxLength`, `pattern`, `format`, `contentEncoding` and their like) apply to every scalar that counts as a string, so also to one whose tag JSON Schema does not know (`!custom abc`), which `type: string` already accepted; before, they applied only to a scalar the parser tagged as a string.
**Complexity:** Low
**Comment:** A tag the author wrote fixes the type of its scalar, and the type and value of every other scalar are what the parser reads; the server had a second copy of the number grammar, which read signed octal and hex numbers that YAML 1.2.2 section 10.3.2 reads as strings. An integer outside the 64-bit range has no value, as before, so the numeric keywords, `enum` and `const` do not judge it. A tag whose text the schema cannot read gives no value, and the numeric keywords (`minimum`, `maximum`, `multipleOf` and their like) skip such a scalar as `enum`, `const` and `uniqueItems` do: a reading without an answer is unknown, not a guess. So `!!int 0o17` in a file of version 1.1, which once computed 15, now has no value.
**Tier:** 1

---

### `1.0` Is No Integer [completed]

**Date:** 2026-12-21
**Description:** A number written with a fraction or an exponent (`1.0`, `1e3`) at `type: integer` is an error ("expected integer, got number"), also where its fractional part is zero. At `type: number` it passes.
**Complexity:** Low
**Comment:** JSON Schema from Draft-06 on takes every number with a zero fractional part for an integer; Draft-04 takes only a number written as an integer for one. The server does not read the draft a schema declares yet, so it keeps the stricter reading for every schema until it does (user decision of 2026-12-20).
**Tier:** 2

---

### The Comment on the `:` Line of an Empty Value Stays There [completed]

**Date:** 2026-12-19
**Description:** A comment after the `:` of an entry written with `?` whose value is empty moved to a line of its own above the next key: `? - a` above `: # c` above `b: 1` printed `? - a` above `# c` above `b: 1`, and at the end of a mapping the comment moved below it. The comment now stays on the `:` line, as Prettier keeps it; the same holds for a comment after the anchor or tag of an empty value on the line below its key (`k: # c` above `  !t # d` keeps `# d` there). Where the key has a comment at the end of its line too and the value prints nothing or is a block scalar, the entry keeps `?`, so each comment keeps its line; see [Key and value that each have a comment at the end of their line](configuration.md#key-and-value-that-each-have-a-comment-at-the-end-of-their-line). This now also holds for a key written without `?` before a block scalar whose header has a comment: `k: # c` above `  | # d` prints `? k # c` above `: | # d`, where the key's comment moved above the entry before. In a flow mapping the comment stays after the `:` and the comma goes on the line below it; an anchor or tag of the empty value moves below the comment (`a: # c` above `  !t,`).
**Complexity:** Low

---

### The First Comment Above an Explicit Entry's Block Value Prints on the `:` Line [completed]

**Date:** 2026-12-19
**Description:** After a key written with `?`, a comment after the `:` or above the first entry of a block sequence or mapping value printed on its own line below the `:` (`? - a` above `:` above `  # c` above `  - b`). The first such comment now prints on the `:` line, after the value's anchor or tag, as Prettier prints it: `? - a` above `: # c` above `  - b`. Further comments stay above the first entry, and a blank line below them stays. An entry without `?` keeps its comment above the first entry, as before.
**Complexity:** Low

---

### A Scalar That Starts With `---` or `...` Stays Plain Off the Start of a Line [completed]

**Date:** 2026-12-19
**Description:** The formatter quoted a plain scalar that is `---` or `...`, or starts with one of them and a blank, wherever it stood: `a: --- b` printed `a: "--- b"`. Such a scalar now stays plain where it cannot start a line, as Prettier prints it: `a: --- b`, `- ... c`, `{ --- d: 1 }`, and with [`formatRemoveUnneededQuotes`](configuration.md#formatremoveunneededquotes) `a: "--- b"` prints `a: --- b`. The scalar that is the whole document and a key of a mapping that is the whole document keep their quotes, since there the plain form reads as a document marker; see [Plain scalar that starts with `---` or `...` and a blank](configuration.md#plain-scalar-that-starts-with-----or--and-a-blank).
**Complexity:** Low

---

### A Flow Key With Its Own Anchor or Tag Drops `?` Below Its Mapping's Properties [completed]

**Date:** 2026-12-19
**Description:** Below an anchor or a tag of its mapping, the first key of the mapping printed with `?` when it is a flow collection: `&mapping` above `? &key [a, b]` and `: value`. When the key has an anchor or a tag of its own, it now prints as `&key [a, b]: value`, as Prettier prints it; the properties above stay the mapping's. A key without properties of its own keeps `?`; see [Flow-collection key below properties of its mapping](configuration.md#flow-collection-key-below-properties-of-its-mapping).
**Complexity:** Low

---

### A Key That Is Only an Indicator Stays Plain [completed]

**Date:** 2026-12-19
**Description:** The formatter quoted a plain key that is only `-`, `?`, `:`, `---` or `...`: `-: 1` printed `"-": 1`, and `::` printed `":":`. Such a key now stays plain where its `:` follows it directly, as Prettier prints it: `-: 1`, `{ -: 1, ?: 2, :: 3 }`, `[-: 1]`, `---: 1`. The `:` after the key lets the indicator start a plain scalar, so the data stay the same. Where no `:` follows it, the key keeps its quotes; see [Key that ends in `:` without a `:` after it](configuration.md#key-that-ends-in--without-a--after-it).
**Complexity:** Low

---

### The Comment of a Key Before Properties or a Block Scalar [completed]

**Date:** 2026-12-19
**Description:** Replaced in part on 2026-12-19: a key without `?` before a block scalar whose header has a comment now keeps `?` too (see "The Comment on the `:` Line of an Empty Value Stays There"). After a comment on a key's line, a value that is only an anchor or a tag, written on the line below, moved up to the key's line (`k: # c` above `  !t` printed `k: !t # c`). It now stays below the comment, as Prettier keeps it, also after an entry written with `?` (`? k # c` above `: !t` prints `k: # c` above `  !t`). A flow-collection key with a comment printed with `?` before such a value, before properties alone on its line, and before a block scalar. It now prints without `?`, as after any other key: `[a]: # c` above `  !t`, `[a]: !t # c`, and `[a]: | # c` with the comment on the header line. When the header has a comment of its own, the key keeps `?`: Prettier joins the two comments into one.
**Complexity:** Low

---

### Properties and a Block Scalar Header Move Below a Long Key [completed]

**Date:** 2026-12-19
**Description:** The formatter kept the anchor or tag of a block collection value, and the header of a block scalar, on the key's line even when that line passed the print width. They now move to the line below the key, one level in, as Prettier prints them (`key:` above `  !tag` above `  a: b`; `key:` above `  |` above `  text`). The lines of a block scalar keep their column, so an indentation indicator keeps its meaning. After a flow-collection key that fits only without them, the key stays without `?`. A comment after the properties stays on the key's line: in Prettier's form the parser reads it as a comment of the first entry of the value.
**Complexity:** Low

---

### The Value of an Explicit Entry Starts on the `:` Line [completed]

**Date:** 2026-12-19
**Description:** Replaced in part on 2026-12-19: the first comment after the `:` or above the first entry now prints on the `:` line (see "The First Comment Above an Explicit Entry's Block Value Prints on the `:` Line"). After `? key`, the formatter printed `:` on a line of its own and a block sequence or block mapping value below it (`:` above `  - b`). The value now starts on the `:` line (`: - b`, `: x: 1`), as Prettier prints it and as the key starts on the `?` line (YAML 1.2.2 section 8.2.1). This also holds after a flow-collection key that does not fit on its line. A value with an anchor or tag keeps them on the `:` line and its entries below, and a comment after the `:` or above the first entry keeps the `:` line to itself.
**Complexity:** Low

---

### An Entry Without a Value Prints `? key` Alone [completed]

**Date:** 2026-12-19
**Description:** An entry without a value whose key needs `?` printed a `:` line of its own (`? - a` above `:`), and a flow collection key without a value printed `[a]:`. Such an entry now prints `? key` alone, as Prettier prints it: a key that is a block scalar or a collection, and a key written after `?` with a comment after it (`? a # c`). YAML 1.2.2 section 8.2.2 lets an explicit entry leave out its value, which is then null. The `:` line stays where the value prints something, before a key that prints nothing, and after a key that ends in a `|+` or `>+` block scalar; see [Entry without a value before an empty key](configuration.md#entry-without-a-value-before-an-empty-key).
**Complexity:** Low

---

### A Key That Ends in `:` Stays Plain [completed]

**Date:** 2026-12-19
**Description:** The formatter quoted every plain key that ends in `:` (`version:: 2` printed `"version:": 2`), and a single pair in a flow sequence such as `[a:: :b]` printed `["a:": :b]`, which does not load. Such a key now stays plain where its own `:` follows it directly, as Prettier prints it: in `a:: 1` the key is `a:` (YAML 1.2.2 section 7.3.3). Where no `:` follows it, the key keeps its quotes: alone in a flow mapping (`{ "a:" }`), as a single pair without a value (`[? "a:"]`) and as a member of a set (`? "a:"`); see [Key that ends in `:` without a `:` after it](configuration.md#key-that-ends-in--without-a--after-it). With `formatRemoveUnneededQuotes`, `"version:": 2` prints `version:: 2`.
**Complexity:** Low

---

### Document Markers Print as Written [completed]

**Date:** 2026-12-17
**Description:** The formatter added a `---` after every `...` (`a: 1`, `...`, `b: 2` printed `---` above `b: 2`), and printed a blank line for an empty document (`---`, blank line, `---`). It now keeps the markers as written, as Prettier does: a document after `...` may start without `---` (YAML 1.2.2 section 9.2), and an empty document prints as its `---` alone. A `---` is still added where the output needs it, for example before a document that prints nothing after `...`, so every document stays a document of its own.

---

### A Single Pair in a Flow Sequence Keeps Its Written Form [completed]

**Date:** 2026-12-17
**Description:** A key and its value in a flow sequence (`[a: b]`) is a mapping with one entry, which YAML lets you write without braces. The formatter always added them: `[a: b, c]` became `[{ a: b }, c]`. It now keeps the form you wrote, as Prettier does: `[a: b]` stays without braces, and `[{a: b}]` prints as `[{ a: b }]`.

- A pair without a value prints with `?` (`[a:]` prints as `[? a]`), because the key alone (`[a]`) would be a plain item. This holds for a key that is only an anchor or a tag too (`[&x : ]` prints as `[? &x]`, since 2026-12-19); only a pair with neither key nor value prints as `[:]`, since `[?]` does not load.
- The pair keeps its braces where the form without them would not load as the same data or would move a comment: when the key or the value has a comment, when the key prints longer than 1024 characters, and when a quoted or bracketed key has a value that starts with `:`.

The "Convert block to flow style" quick fix still writes braces around each mapping it turns into an item of a flow sequence (`k: [{ a: 1 }, { b: 2 }]`).

---

### A Flow Collection as a Key Prints Without `?` [completed]

**Date:** 2026-12-17
**Description:** Replaced in part on 2026-12-19: a key with a comment before a value that is only an anchor or a tag, or before a block scalar whose header has no comment of its own, now prints without `?` (see "The Comment of a Key Before Properties or a Block Scalar"). A flow collection used as a key of a block mapping always printed with `?`: `[a]: v` became `? [a]` above `: v`. Prettier prints it without, and so does the formatter now:

- A key that fits on the line with what follows it there prints as `[a]: v`, also `{ a: b }: v`, in a sequence item (`- [a]: v`) and with an anchor or tag (`&k [a]: v`). A scalar value that does not fit behind the key moves to the line below it, one level in. A comment after the key stays on its line, and the value goes below it (`[a]: # c` above `  v`).
- A key that does not fit breaks as Prettier breaks it: `?` before it, one element per line, its closing bracket on a line of its own, and the value on the `:` line below.
- The key keeps `?` below the anchor or tag of its mapping on the line above, where the properties would otherwise be read as the key's; with properties after a value that prints no text, which they would otherwise join; past 1024 characters; with a comment inside it; and with a comment after it when the value prints no text or is a block scalar. Below a blank line or a comment line it prints without `?` (since 2026-12-19), as Prettier prints it: Prettier cannot read that form back, but it is valid YAML and loads to the same data.

The "Convert flow mapping to block style" quick fix keeps `?` on a first key that is a flow collection when the mapping's anchor or tag stays on the line above it, so the data stay the same.

---

### A Flow Collection on Several Lines Is Laid Out as Prettier Lays It Out [completed]

**Date:** 2026-12-17
**Description:** A flow collection (`[` `]` or `{` `}`) that does not fit on one line, or that holds a comment, prints one element per line. The formatter used to put these lines at the column of the key, with no comma after the last element and the closing bracket at the column of the elements. It now prints them as Prettier does:

- The value of a key moves to the line below the key, one level in, when it fits there and not on the key's line. When it fits on neither, it breaks on that line: `k: [aaaa, bbbb, cccc]` becomes `k:`, then `[` one level in, each element two levels in, and `]` one level in.
- Every element ends in a comma, the last one included. A comment after an element stays after its comma.
- The closing bracket stands on a line of its own, one level deeper than the key or the `-`, `?` or `:` before the collection; at the root of a document it stands at the start of the line.
- A collection with a comment inside it or after it stays on the key's line (`k: [`, then `a, # c` and `b,` two levels in, then `]` one level in), because the comment breaks it anyway.

The "Convert block to flow style" quick fix breaks a collection that does not fit the same way, but leaves it on the line of the key; formatting moves it below the key. The data stays the same.

---

### Tags and Directives Stay as Written [completed]

**Date:** 2026-12-17
**Description:** Replaced in part on 2026-12-22: which quotes and tags stay no longer depends on the YAML version (see "Quotes and Tags Go Only Where YAML 1.1 and YAML 1.2 Read the Same Data"). The formatter used to drop the `%YAML` and `%TAG` lines, drop every core tag that changed nothing (`a: !!str hello` became `a: hello`), and rewrite the tags that stayed (`- ! 5` became `- !!str 5`, a shorthand such as `!e!foo` its long form). Prettier keeps them, and so does the formatter now:

- A tag prints as it was written, also its place before or after the anchor (`b: !t &y v` stays as it is).
- The `%YAML` and `%TAG` lines of a document print before its `---`, so a shorthand such as `!e!foo` keeps the handle its `%TAG` line declares. A document with directives starts with `---`, and the document before it ends with `...`.
- A comment on a directive line moves above the directives.
- The new [`formatRemoveRedundantTags`](configuration.md#formatremoveredundanttags) (default `false`) removes a tag that says nothing: a core tag the printed value has without it (`a: !!str hello` becomes `a: hello`), and `!!map` and `!!seq` on a mapping and a sequence. It keeps every other tag. Under `yamlVersion` `1.1`, or in a document that starts with `%YAML 1.1`, it also keeps a tag that a YAML 1.1 reader needs (`!!str yes`).

A document that starts with `%YAML 1.1` now also keeps the quotes a YAML 1.1 reader needs under [`formatRemoveUnneededQuotes`](configuration.md#formatremoveunneededquotes) (`"yes"`).

The style conversions ("Convert … to block style", "Convert block to flow style") print the tags of the text they replace as written too.
**Complexity:** Medium
**Comment:** Replaces in part "The Style Conversions Keep the Tags of Collections" (2026-12-13) and "The Formatter Keeps the Data of a File" (2026-10-31) where they show a tag that is dropped or rewritten: that happens only with `formatRemoveRedundantTags`, and no tag is rewritten. Users who want the earlier output set `formatRemoveRedundantTags` to `true`.
**Tier:** 1

---

### Quotes Stay; Three Settings Say What Happens to Them [completed]

**Date:** 2026-12-17
**Description:** The formatter used to remove the quotes of every string that reads the same without them: `name: "web"` became `name: web`. Prettier keeps them, and so does the formatter now. Three settings say what happens to quotes:

- By default a quoted string stays quoted and a plain string stays plain. The kind of quotes follows the written text as in Prettier: double quotes, unless the text holds a `"` (`"say \"hi\""` becomes `'say "hi"'`); a single-quoted string with a `\`, and a double-quoted one with an escape other than `\"`, keep their quotes and their text (`'C:\p'`, `"\u00e9"`).
- [`formatSingleQuote`](configuration.md#formatsinglequote) prefers single quotes for quoted strings, keys included. It no longer touches a plain string, and it applies to keys, which stayed double-quoted before.
- [`formatPreserveQuotes`](configuration.md#formatpreservequotes) keeps the kind of quotes each string was written with. Before, it also was the only way to keep quotes at all.
- The new [`formatRemoveUnneededQuotes`](configuration.md#formatremoveunneededquotes) (default `false`) removes the quotes of a string that reads the same without them, as the formatter did by default before.

A plain string with a backslash or a tab (`path: C:\p`) stays plain; it got double quotes before. A string with a character that a plain scalar cannot hold, such as U+007F, keeps its quotes also with `formatRemoveUnneededQuotes`; without them the output did not load.

The quick fixes "Quote value" and "Quote as string" still add quotes with every setting, and "Convert quoted boolean" still removes them.
**Complexity:** Medium
**Comment:** Replaces in part "The Formatter Keeps Blank Lines After a Line It Rewrites" (2026-12-16) and "The Formatter Keeps the Comment on a Key's Line, a Block Scalar's Header, and an Empty Key's Value" (2026-10-31) where they show a value that loses its quotes: that happens only with `formatRemoveUnneededQuotes`. Users who want the earlier output set `formatRemoveUnneededQuotes` to `true`.
**Tier:** 1

### Three Forms the Formatter Rewrote Stay as Written [completed]

**Date:** 2026-12-17
**Description:** Three rules of the formatter protected against parser defects that are fixed. Each changed text that Prettier leaves alone, and each is gone:

- A block scalar with a line that holds only spaces (beyond the indentation, so the spaces are content) was printed double-quoted. It stays a block scalar, and the line keeps its spaces.
- A block scalar whose first line is only a tab got an indentation indicator (`|2`). It gets none: a tab is content, and its line gives the indentation. A scalar whose first line starts with a space still gets the indicator.
- A plain scalar that starts with `:` got quotes in a flow collection (`[:x]` became `[":x"]`). It stays plain. A value that ends in `:` keeps its quotes there, because plain it would be a key.

The "Convert to block scalar" quick fixes are now offered for a value with a line of spaces; before, they were offered disabled with the reason "A block scalar cannot hold this value", which no longer exists. They still check their own result and are offered disabled when the document after the edit would not load to the same data and comments.
**Complexity:** Low
**Comment:** The printer in `rlsp-fmt` no longer indents an empty line (see its feature log: "An Empty Line Gets No Indentation"), so the formatter no longer has to empty lines of spaces in its output, which also emptied such lines of a block scalar.
**Tier:** 1

### A Comment After a Key Stays on the Key's Line, and the Value Below It [completed]

**Date:** 2026-12-16
**Description:** Replaced in part on 2026-12-19: before a block scalar whose header has a comment of its own, the entry now keeps `?` and the key's comment its line (see "The Comment on the `:` Line of an Empty Value Stays There"). A value written on the line below a key that has a comment (`k: # c` above `  v`) moved up to the key's line, and the comment followed it (`k: v # c`), where it read as a comment of the value. When the value had a comment of its own, the key's comment moved to its own line above the entry. The formatter now prints what Prettier prints: the comment stays after the key, and the value stays on the line below, with its own comment if it has one. This also holds for a flow collection, for the first entry of a sequence item, and for an entry written with `?` (`? a # c` above `: 1` prints `a: # c` above `  1`). Because the comment no longer moves to a line of its own, a suppression comment such as `# rlsp-yaml-disable-next-line` after a key stays without effect after formatting. Two cases keep their form: a block scalar keeps its header on the key's line, before the comment (`k: | # c`), and when that header has a comment of its own, the key's comment still moves above the entry. An anchor or tag of such a value stays on the line it was written on: `a: &x # c` above `  v` and `a: # c` above `  &x v` both print unchanged.
**Complexity:** Low
**Tier:** 1

### The Members of a Set Keep Their `?`, and a Block Scalar Key Is Indented Once [completed]

**Date:** 2026-12-16
**Description:** The formatter printed the members of a set (`!!set`) like the entries of a mapping (`a:`). It now prints them as `? a`, as Prettier does, also when they were written `a:`. An entry of a set keeps the form `a:` when it has a value or a comment at its `:`. The entry with the empty key prints as `:`, and the entry before it keeps the form `a:`, because that `:` on the line below `? a` would be read as the value of `a`. A block scalar used as a key (`? |`) had its lines indented by two levels; they are now indented by one, as Prettier prints them.
**Complexity:** Low
**Tier:** 1

### Entries Without a Value Leave No Space at the End of the Line [completed]

**Date:** 2026-12-16
**Description:** The formatter printed a space after the `:` of a key without a value (`a: `), after the `-` of an empty sequence item, and before the closing brace of a flow mapping whose last value is empty (`{ a: , b:  }`). It now prints what Prettier prints. A key without a value ends at its colon (`a:`), and an empty item is the dash alone. In a flow mapping an entry with an empty value prints as its key alone (`{ a, b }`), which means the same (YAML 1.2.2 section 7.4.2); a key that has no text of its own — the empty key, an alias, or an anchor or tag alone — keeps its colon (`{ : }`, `{ *a :, b }`). A block sequence that is an item of a block sequence starts on the line of the outer dash (`- - x`, with the next inner items below the first), where the formatter used to print the outer dash on a line of its own; an inner sequence with an anchor or tag still starts on the next line (`- &a`). No line of the output ends in a space or tab outside a scalar.
**Complexity:** Low
**Tier:** 1

### A Flow Collection Breaks Where Its Line Passes the Width [completed]

**Date:** 2026-12-16
**Description:** The formatter decided whether a flow collection (`[` `]` or `{` `}`) prints on one line from the collection alone. The text behind it on the same line was not counted, so a collection that ended at [`formatPrintWidth`](configuration.md#formatprintwidth) and was followed by a comma stayed on one line and the line passed the width by that comma. The formatter now counts the rest of the line, as Prettier does: such a collection prints one element per line. A comment at the end of the line does not count: a collection that fits the width without its comment stays on one line, with the comment behind it.
**Complexity:** Medium
**Comment:** The rule lives in `rlsp-fmt` (see its feature log: "A Group Counts the Rest of Its Line" and "Line Suffix").
**Tier:** 1

### One Space Before a Comment at the End of a Line [completed]

**Date:** 2026-12-16
**Description:** The formatter printed two spaces before a comment at the end of a line. It now prints one, as Prettier does: `a: 1   # c` becomes `a: 1 # c`. This holds for every such comment: after a value, after a key's colon, on the header line of a block scalar (`a: | # c`), and after an element of a flow collection. The comment text and the entry the comment belongs to stay the same. The "Convert flow … to block style" quick fixes put one space before the comment they move to the key's line, too (`k: [a, b] # c` becomes `k: # c` with the items below). A file formatted by an earlier version changes in every line that ends in a comment.
**Complexity:** Low
**Comment:** YAML 1.2.2 §6.6: the white space before a comment is presentation.
**Tier:** 1

### The Formatter Keeps Blank Lines After a Line It Rewrites [completed]

**Date:** 2026-12-16
**Description:** Replaced in part on 2026-12-22: the setting `formatRemoveDuplicateKeys` no longer exists, and the formatter removes no entry (see "The Formatter No Longer Removes Duplicate Keys"). Replaced in part on 2026-12-17: a value loses its quotes only with `formatRemoveUnneededQuotes` (see "Quotes Stay; Three Settings Say What Happens to Them"). The formatter used to find the blank lines of the input by the text of the lines around them. Once it changed the text of one line, every blank line after it was gone: `a: "x"`, a blank line, `b: 1`, a blank line and `c: 2` came out as three lines without a blank line, because the quotes of the first value were removed. The formatter now finds the blank lines by the entries, items and comments they stand above, so a rewritten line costs none.

- Blank lines stay after a value that loses its quotes, after a value that gets fewer lines, after an entry that `formatRemoveDuplicateKeys` removes, and above a comment in a flow collection that prints on more lines.
- A blank line that separates nothing is now removed, as Prettier removes it: between a key and the content indented below it, and below `---` and `...`. A blank line above a `---` or `...` stays; Prettier removes it in some cases (see "Differences from Prettier").
- "Formatting" in `configuration.md` lists the rules.

**Complexity:** Medium
**Tier:** 1

---

### Key Suggestions from the Document Come in Document Order [completed]

**Date:** 2026-12-15
**Description:** Where key completion offers the keys of the document itself — the other keys of a mapping, or the keys of the other items of a sequence — it lists each key once, in the order in which the keys first appear in the document. The order used to differ from one start of the server to the next. When there are more distinct keys than the server offers at once, it offers the first ones of the document, where it used to pick them arbitrarily. Editors that sort suggestions by name show the same list as before. Keys that a schema contributes come in no fixed order, as before.
**Complexity:** Low
**Tier:** 3

---

### The Message of a Load Error Names No Position [completed]

**Date:** 2026-12-15
**Description:** A document that goes over a limit of the loader, such as the nesting depth of `maxNestingDepth`, gets one diagnostic. Its message held the position as a dump of the parser's internal fields: `nesting depth limit exceeded at Pos { byte_offset: 2, line: 1, column: 2 } (max: 2)`. The message now says what is wrong and names the limit: `nesting depth limit exceeded (max: 2)`.

- The editor shows the place: the range and the code of the diagnostic are unchanged.
- The dump counted columns from 0 and in code points, not as the editor shows them, and it repeated the place the range shows.
- The messages of syntax errors held no position before and are unchanged.

**Complexity:** Low
**Tier:** 2

---

### No Link for a URL Written with Escapes That Hide It [completed]

**Date:** 2026-12-13
**Description:** A URL in a double-quoted scalar can be written with escape sequences: `"https:\x2f\x2fexample.com"` is the URL `https://example.com`. The editor underlined the escaped text and opened the decoded URL, which the reader could not see. Such a URL now gets no document link.

- A URL keeps its link when the source shows every character of it. Inside a URL, `\/` and, in a single-quoted scalar, `''` keep the link, and so does a line break escaped with a backslash, which joins two lines of the URL.
- Every other escape inside the URL removes its link, whatever character it writes: `\x41`, `\u00E9`, `\U0001F600`, `\e`, and the other escapes of YAML 1.2.2 section 5.7.
- An escape before or after the URL changes nothing, and neither does one in trailing punctuation that is not part of the URL (`"https://example.com/a\x2E"`). Other URLs in the same scalar keep their links.
- Links of `!include` paths are not part of this change.

**Complexity:** Low
**Tier:** 2

---

### "Convert tabs to spaces" Replaces Only the Tabs at the Start of the Line [completed]

**Date:** 2026-12-14
**Description:** The quick fix "Convert tabs to spaces" replaced every tab of the cursor line, also a tab inside a quoted or plain scalar, in a block scalar or in a comment, and so changed values and comments. It now replaces only the tabs in the spaces and tabs at the start of the line, each with two spaces. A tab between a key and its value, in a scalar or in a comment stays, and a line whose only tabs lie there gets no action.

In a document that loads, the action also checks its result: it is offered disabled, and changes nothing, when the document after the edit would not load to the same data and comments, with the reason "Replacing the tabs would change the value or the comments of the document". This is the case for a tab at the start of a block scalar's content, where the tab is part of the value. A document that does not load, for example because of a tab in its indentation, still gets the action; nothing can be compared there. A client that does not announce `disabledSupport` gets no disabled action.

**Complexity:** Low
**Tier:** 2

---

### "Convert to block scalar" Keeps the Value [completed]

**Date:** 2026-12-13
**Description:** The quick fixes "Convert to block scalar (literal)" and "Convert to block scalar (folded)" always wrote the header `|` or `>`. Such a block scalar ends in a line break, so the converted value gained one: `key: "text"` became a block scalar with the value `text` plus a line break. The header now follows the end of the value: `|-` or `>-` for a value that ends without a line break, `|` or `>` for a value that ends in one.

The action also checks its own result. It is offered disabled, and changes nothing, when the document after the edit would not load to the same data and comments, with the reason "The block scalar would change the value or the comments of the document". Known cases: an indented comment line directly below the value, which would become part of the block scalar; a value that ends in two or more line breaks; a value that holds a carriage return or a byte order mark. When the value could not be written as a block scalar at all, because a line of it held only spaces, the action was offered disabled with the reason "A block scalar cannot hold this value" (replaced on 2026-12-17: such a value is now converted, see "Three Forms the Formatter Rewrote Stay as Written"). A client that does not announce `disabledSupport` gets no action in these cases.

**Complexity:** Low
**Tier:** 2

---

### A Link in a Block Scalar Covers Its URL [completed]

**Date:** 2026-12-13
**Description:** A URL in a literal (`|`) or folded (`>`) block scalar gets a document link over the text of the URL, as in every other scalar. Before, each URL in a block scalar got a link over the whole scalar: the complete text was underlined, and with two URLs in one scalar the links lay on top of each other, so a click on one URL could open the other.

The URLs that get a link and the addresses the links open are unchanged. A comment on the header line (`key: | # https://…`) or after the scalar is no content and gets no link, as before.

**Complexity:** Low
**Tier:** 2

---

### The Tag Diagnostics Mark the Tag [completed]

**Date:** 2026-12-13
**Description:** `unknownTag` and `tagTypeMismatch` mark the tag as it is written (`!mytag`, `!e!x`, `!<tag:example.com,2000:x>`). Before, they marked the tagged value: for `k: !mytag v` only `v`, for a collection every line of it, and for an empty value an empty range behind the tag, which for `k: !mytag` at the end of a line lay on the next line. The messages are unchanged.

A suppression comment belongs to the line a diagnostic starts on. `# rlsp-yaml-disable-next-line unknownTag` therefore goes on the line before the tag. For a tag on its own line above a collection this is one line higher than before; a comment between the tag's line and the collection no longer suppresses the diagnostic.

**Complexity:** Low
**Tier:** 2

---

### A Syntax Error Is Marked up to the End of Its Line [completed]

**Date:** 2026-12-13
**Description:** The diagnostic of a syntax error (`yamlSyntax`, `invalidCharacter`) reaches from the error to the end of its line. Before, its end was column 4294967295, a value outside the range the Language Server Protocol allows for a column, which a client had to clip by itself.

- The end stands before the line break, also for a line that ends in `\r\n` or a lone `\r`.
- An error at the end of the input has an empty range at that place. `key: [bad` with a line break after it reports the missing bracket on the empty line 2, at column 0. The diagnostic is in the problem list as before; how an editor draws an empty range is its own choice.

**Complexity:** Low
**Tier:** 2

---

### The Style Conversions Keep the Tags of Collections [completed]

**Date:** 2026-12-13
**Description:** Replaced in part on 2026-12-17: every tag now prints as written, `!!map` and `!!seq` included, and the `%TAG` lines stay above it (see "Tags and Directives Stay as Written"). The quick fixes "Convert flow mapping to block style", "Convert flow sequence to block style" and "Convert block to flow style" dropped some tags of the collections they printed, and the data changed without a message. They now keep them.

- "To block style" dropped the tag of a flow collection inside the converted one: `k: [!!set {a, b}, c]` became `- { a: , b:  }`, a plain mapping. It now gives `- !!set { a: , b:  }`.
- "To flow style" dropped the tag of the converted collection and of every collection inside it: `b: !!set` with its entries below became `b: { x:  }`. It now gives `b: !!set { x:  }`.
- This holds for `!!set`, `!!omap`, a core tag of another type such as `!!str` on a sequence, and the non-specific tag `!`. The tags `!!map` on a mapping and `!!seq` on a sequence say nothing the collection does not, and are still left out. A tag of your own (`!mytag`) was kept before and still is.

A core tag is written in its long form (`!<tag:yaml.org,2002:set>`) where `!!set` would not mean the same: below a `%TAG !!` directive that gives `!!` another meaning, and for a tag whose name holds a character that `!!` cannot carry unescaped, such as a comma. The formatter writes the long form for such a name too; its output did not load as YAML before.
**Complexity:** Low
**Tier:** 1

---

### The "Convert Flow … to Block Style" Actions Keep Every Comment [completed]

**Date:** 2026-12-13
**Description:** The quick fixes "Convert flow mapping to block style" and "Convert flow sequence to block style" changed comments without a message: a comment after the closing bracket moved to the last entry, a comment on its own line before the closing bracket was deleted, and a comment on its own line before the opening bracket was printed twice. The fixes now keep every comment, or are offered disabled.

- A comment at an entry between the brackets stays at that entry.
- A comment after the closing bracket has no place in block style, where nothing stands after a collection. For the value of a key (`k: [a, b] # c`) it goes to the line of the key: `k: # c`, then `- a` and `- b` below it. For a sequence item (`- [a, b] # c`) it goes to a line of its own above the line of the collection: `# c`, then `- - a` and `  - b`.
- Where that line cannot take the comment, the action is offered disabled, with the reason "Block style has no place for the comment after the closing bracket here", and it changes nothing: the line of the key already ends in a comment (`k: # a`, then `[x, y] # c` below it), the collection stands on a line below its key, it is the value of a key written with `? `, or it is the root of the document (`[a, b] # c`).
- Where a comment between the brackets belongs to no entry — on its own line before the closing bracket, inside an empty inner collection, on its own line between a key and its `:` or its value — where a comment follows a key of the mapping and the value stands on a later line (`k: {a: # c`, then `1}`), and where a comment stands on its own line before the opening bracket, the action is offered disabled, with the reason "Block style would lose or move a comment of this collection", and it changes nothing.

A client that does not announce `disabledSupport` gets no action in the disabled cases.
**Complexity:** Medium
**Tier:** 1

---

### The "Convert Flow … to Block Style" Actions Keep Tags, Anchors and Data Where the Collection Sits [completed]

**Date:** 2026-12-13
**Description:** The quick fixes "Convert flow mapping to block style" and "Convert flow sequence to block style" decided from the text of the line where the block form goes, and three kinds of input went wrong. The fixes now take the place of the collection from the parsed document.

- A tag or an anchor before the collection (`items: !mytag [a, b, c]`, `config: &myanchor {a: 1, b: 2}`, `- !t [a, b]`, `- &x {a: 1, b: 2}`, `!t [a, b]`): the result did not load as YAML. The block form now starts on the line below the tag or anchor, which stays on the collection (`items: !mytag`, then `- a`, `- b`, `- c` below it).
- A mapping value inside a sequence item (`- k: {a: 1, b: 2}`): the entries were indented too little, so they loaded as siblings of `k` and the data changed without a message. They are now indented below `k`.
- A flow collection used as a mapping key (`[a, b]: 1`, `{a: 1}: v`): the result changed the data or did not load. The action is now offered disabled, with the reason "A flow collection used as a mapping key cannot be converted to block style", and it changes nothing. This also holds for a key written with `? `, which the action converted correctly before: the parsed document does not tell the two forms apart.

Two more changes come with it. A collection on the line of the document marker (`--- [a, b]`) is converted to block entries below the marker; the result did not load before. When the block form would be larger than one megabyte — a collection far to the right with very many entries — the action is offered disabled with the reason "The block form of this collection is too large for one edit". A client that does not announce `disabledSupport` gets no action in the disabled cases.
**Complexity:** Medium
**Tier:** 1

---

### The "Convert Flow … to Block Style" Actions Are Disabled Inside a Flow Collection [completed]

**Date:** 2026-12-13
**Description:** The quick fixes "Convert flow mapping to block style" and "Convert flow sequence to block style" wrote a block collection into the flow collection around it when the warned collection stood inside another flow collection, and the result did not load as YAML, because a flow collection cannot hold a block collection. For such a collection the action is now offered disabled, with the reason "Convert the surrounding flow collection to block style first: a flow collection cannot hold block style", and it changes nothing. This holds for a flow collection that is an entry, a key or a value of another flow collection, however deep, and for a single pair in a flow sequence (`[a: 1, b: 2]`), which is a flow mapping inside that sequence. In `k: [[a, b], d]` the action on the outer sequence stays enabled; once it is applied, each item is a flow collection of its own and can be converted. The warning itself is unchanged. A client that announces `disabledSupport` (VS Code does) lists the action as disabled and shows the reason; a client that does not announce it gets no action for such a collection.
**Complexity:** Low
**Tier:** 1

---

### The Formatter Keeps a Flow Collection That Holds a Comment in Flow Style [completed]

**Date:** 2026-12-13
**Description:** Replaced in part on 2026-12-17: a flow collection on several lines now has the layout Prettier gives it, with a comma after the last element and the closing bracket one level deeper than the key (see "A Flow Collection on Several Lines Is Laid Out as Prettier Lays It Out"). The formatter printed a flow collection (`[` `]` or `{` `}`) with a comment inside in block style, and it moved some of the comments to do so. It now keeps the flow style and keeps each comment at the element it was written on. Such a collection prints one element per line: a comment on its own line stays above its element, and a comment at the end of a line stays there, after the comma. `k: [a, # c` followed by `b]` becomes `k: [`, then `a, # c`, `b` and `]` on lines of their own, which is the layout of a flow collection that is longer than [`formatPrintWidth`](configuration.md#formatprintwidth). Every flow collection around the comment prints on several lines, because a comment ends at the line break; a flow collection next to it, without a comment, stays on one line. A flow collection used as a key keeps its comments inside it as well, and is written with `? `, because a key without it is one line. The data stays the same. A flow collection that holds a comment keeps its `flowMap` or `flowSeq` warning after formatting, since its style no longer changes. Three positions are an exception, because the parser attaches these comments outside the collection: a comment on its own line before the closing bracket, a comment inside an empty flow collection, and a comment on its own line between a key and its `:` or value. The formatter prints them after the collection, above the next entry or at the end of the document, as before. With [`formatEnforceBlockStyle`](configuration.md#formatenforceblockstyle) on, every collection prints in block style and its comments go where block style has a place for them, as before; a flow collection used as a key stays flow there too and keeps its comments inside it.
**Complexity:** Medium
**Tier:** 1

---

### Code Actions Are Offered to Clients That Can Read Them [completed]

**Date:** 2026-12-08
**Description:** The server now tells a client which kinds of code actions it provides: `quickfix` and `refactor.rewrite`. An editor can use the list to ask only when one of these kinds is wanted and to sort the actions into its menus. The protocol allows the list, and the form in which the server answers its actions, only for a client that announces `codeActionLiteralSupport`; current editors, among them VS Code and Zed, do. A client that does not announce it could not read the answers, so the server no longer offers it code actions.
**Complexity:** Low
**Tier:** 3

---

### Code Actions Answer Only the Requested Kinds [completed]

**Date:** 2026-12-08
**Description:** A client can ask for code actions of certain kinds only, for example for quick fixes when the pointer rests on a diagnostic. The server answered every action for the range whatever the request asked for. For `config: {a: 1, b: 2}`, a request for quick fixes over the flow-mapping diagnostic got the refactoring "Convert flow mapping to block style", and VS Code logged a warning about the unrequested kind on every hover. A request that names kinds now gets only actions of those kinds and of the kinds below them: `refactor` includes `refactor.rewrite`. A request that names no kind gets every action, as before.
**Complexity:** Low
**Tier:** 2

---

### A Document Without Content Is Reported Where It Stands [completed]

**Date:** 2026-12-07
**Description:** A document that consists of its `---` marker alone has an empty root. The server placed that root at the start of the file, whichever document it belonged to: in `a: 1` followed by `---`, the outline's "Document 2" symbol and a schema diagnostic for the empty document ("expected object, got null") pointed at line 1. Both now point at the empty document itself, at its end. With a schema, completion on the `---` line of such a document offered the missing keys of the document before it; it now offers nothing there, as on every other `---` line. Hover and selection ranges give the same answers as before.
**Complexity:** Low
**Tier:** 2

---

### Comments Before a Parse Error Keep Their Highlighting [completed]

**Date:** 2026-11-26
**Description:** In a document with a parse error, the comments that stand before the error lost their semantic highlighting: the parser dropped the comment events it had already recognized when it reached the error. They now keep it. `# c`, `%YAML 1.2`, `%YAML 1.2` (a duplicate directive is an error) and `---` gives the comment `# c` its comment token, as it does in a valid document. Folding ranges of comments are unchanged: a document with a parse error has none. The same holds inside a flow collection: in `[a, # c`, `b, ` followed by a character that YAML does not allow and `]`, the comment `# c` keeps its comment token. A document that passes a limit (nesting depth or anchor count) before a syntax error now gets the limit's diagnostic instead of the syntax error, because the parser hands over what it read before the error and the first problem in the document comes first, as it does in block style.
**Complexity:** Low
**Tier:** 2

---

### The "Convert block to flow style" Action Is Disabled When a Block Scalar Is in the Collection [completed]

**Date:** 2026-11-12
**Description:** The "Convert block to flow style" quick fix kept the `|` or `>` of a block scalar in the flow collection it printed, and the result did not load as YAML, because a flow collection cannot hold a block scalar. The action is now offered disabled instead, with the reason "Flow style cannot hold the block scalar (| or >) in this collection", and it changes nothing. A block scalar counts when it is a value, a sequence item or a key anywhere in the collection, however deep. A block scalar outside the collection does not matter, and the action stays enabled for it. When the collection holds both a block scalar and a comment, the reason names the block scalar. A client that does not announce `disabledSupport` gets no action for such a collection. To convert it, first turn the block scalar into a quoted scalar.
**Complexity:** Low
**Tier:** 1

---

### The "Convert block to flow style" Action Is Disabled When a Comment Is in the Collection [completed]

**Date:** 2026-11-12
**Description:** The "Convert block to flow style" quick fix printed the flow collection without comments, so converting a collection that holds a comment deleted the comment. The action is now offered disabled instead, with the reason "Flow style would lose the comments in this collection", and it changes nothing. A comment counts when it lies between the colon of the key and the end of the last entry: on the key's line (`a: # note`), on its own line before or between entries, behind an entry, after the collection's anchor or tag, or inside a flow collection that the block collection holds. A comment behind the last entry (`c: 2 # note`) or on a line after the collection stays outside, so the action stays enabled and keeps it. A client that announces `disabledSupport` (VS Code does) lists the action as disabled and shows the reason; a client that does not announce it gets no action for such a collection. To convert it, move or delete the comments first.
**Complexity:** Low
**Tier:** 1

---

### The "Convert block to flow style" Action Keeps the Text Around the Collection [completed]

**Date:** 2026-11-12
**Description:** The "Convert block to flow style" quick fix used to delete the text after the collection it converts: it replaced everything up to the next sibling, so a comment or a blank line after the last entry was gone. It now replaces only the collection, from the colon of the key to the end of the last entry, and keeps every character around it. `a:` with `b: 1` and `c: 2` below, then a blank line, a comment `# keep me` and `d: 1`, becomes `a: { b: 1, c: 2 }` with the blank line, the comment and `d: 1` unchanged below it, and a comment on the line of the last entry (`c: 2 # note`) stays behind the closing bracket. The same change fixes two keys that the action broke: `a :` lost its colon, and an explicit key whose `:` stands on its own line (`? a` then `:` then the block below) became invalid YAML.
**Complexity:** Low
**Tier:** 1

---

### Embedded Content Counts Toward the Schema Validation Depth [completed]

**Date:** 2026-11-04
**Description:** Content that a schema embeds in a string (`contentSchema`) now counts toward the depth of the string that holds it, where it used to start again at the top. Schema validation checks nesting only down to a fixed depth; a string that sits deep in a document leaves its content less room, and what lies below that depth is not checked and gets no diagnostic, as in the document itself. An embedded document that is not valid YAML is still reported. The change keeps a crafted document with a self-referencing schema from exhausting the server's stack. See [Schema Validation Limits](configuration.md#schema-validation-limits).
**Complexity:** Low
**Tier:** 1

---

### The `maxNestingDepth` Setting [completed]

**Date:** 2026-11-03
**Description:** The new setting [`maxNestingDepth`](configuration.md#maxnestingdepth) sets how deep collections may nest in a document the server loads, from 1 to 512 and 256 by default. A document nested deeper gets an error diagnostic, and formatting it returns no edits. A change of the setting loads the open documents again and updates their diagnostics. A value outside 1 to 512, or of another type, is ignored with a warning and the default applies. YAML embedded in strings (`contentSchema`) keeps the limit of 256.
**Complexity:** Low
**Tier:** 1

---

### Nesting Stops at 256 Levels by Default [completed]

**Date:** 2026-11-03
**Description:** `format_yaml` and YAML embedded in strings (`contentSchema`) now stop at 256 levels of nesting by default, as loading a document already did; before, they stopped at 512. A text nested 257 levels deep comes back from the formatter unchanged, and an embedded YAML string that deep reports "Decoded content ... could not be parsed as YAML" (`schemaContentSchema`).
**Complexity:** Low
**Tier:** 1

---

### SchemaStore Assigns Schemas to Winget Manifests [completed]

**Date:** 2026-11-10
**Description:** SchemaStore now assigns its schema to winget manifests such as `manifests/m/Microsoft/PowerToys/0.80.0/Microsoft.PowerToys.installer.yaml`. The catalog's patterns for them contain `?`, which matches exactly one character other than `/`, as in picomatch; the server read it as a literal `?` before, so these files got no schema. A `?` in a [`schemas`](configuration.md#schemas) glob stays a literal character. See [`schemaStore`](configuration.md#schemastore).
**Complexity:** Low
**Tier:** 1

---

### The Formatter Keeps the Data of a File [completed]

**Date:** 2026-10-31
**Description:** Replaced in part on 2026-12-17: a tag now prints as written, so `- ! 5` stays `- ! 5` and a core tag that changes nothing stays unless `formatRemoveRedundantTags` is on (see "Tags and Directives Stay as Written"). Formatting a file that loads gives a file that loads to the same data. Cases that changed it before: an explicit core tag on a scalar the output would read as another type (`a: !!str 123` printed `a: 123`, which is an integer; `- ! 5` and `a: !!int "5"` likewise) keeps its tag as `!!str 123`; a quoted string that reads as a number (`"0x1F"`, `'0o17'`) stays quoted, and a plain `0x1F` stays plain with [`formatSingleQuote`](configuration.md#formatsinglequote); with `formatSingleQuote` a value that holds an apostrophe is double-quoted (`"it's"`), where it printed `'it's'`, which does not load; a string that starts with a comma (`","`) or reads like a document marker (`"... x": 1`) stays quoted; a collection keeps a core tag of another type than its own (`!!set`, `!!omap`; the formatter dropped them); an empty item of a flow sequence (`[!!null "", b]`) prints its empty string; an empty collection with an anchor or tag stays on its line under [`formatEnforceBlockStyle`](configuration.md#formatenforceblockstyle) (`- &a []`); a collection key that holds an entry written with `?` (`? [a]: x`, `? ? [a]`) or that follows the first entry of its mapping (`x: 1`, then `? a: 1`, then `: v`) keeps its block form, and the `:` after it stays the value of that key (a flow key stays flow, also under `formatEnforceBlockStyle`); and with `insert_final_newline` off the file keeps its last line break when it ends in a `|+` or `>+` block scalar whose value ends in it. A `---` line followed by a flow collection or an alias (`--- [a, b]`, `--- *a`) is now read as that collection or alias, so the formatter no longer rewrites it into a different document.
**Complexity:** Medium
**Tier:** 1

---

### The Formatter Keeps the Comments of a Duplicate Key It Removes [completed]

**Date:** 2026-10-31
**Description:** Replaced on 2026-12-22: the setting `formatRemoveDuplicateKeys` no longer exists, and the formatter removes no entry (see "The Formatter No Longer Removes Duplicate Keys"). With `formatRemoveDuplicateKeys` on, the formatter used to delete the comments of every entry it removed, nested comments included. It keeps them now: they move to their own lines above the next key that stays, ahead of that key's own comments (`a: 1 # x`, `b: 2`, `a: 3` becomes `# x`, `b: 2`, `a: 3`). The last occurrence of a key stays and follows every earlier one, so such a key always exists. A flow mapping that receives a comment this way stays a flow mapping and prints one entry per line, like any flow collection that holds a comment. The data stays the same.
**Complexity:** Low
**Tier:** 1

---

### The Formatter Prints a Flow Collection That Holds a Comment in Block Style [completed]

**Date:** 2026-10-31
**Description:** Replaced on 2026-12-13: the formatter now keeps such a collection in flow style (see "The Formatter Keeps a Flow Collection That Holds a Comment in Flow Style"); what follows describes the output until then. The formatter used to delete every comment inside a flow collection (`[` `]` or `{` `}`), because a flow collection prints on one line, and a comment ends at the line break, so the line has no place for one. It keeps them now: a flow sequence or mapping with a comment inside is printed in block style, where each comment has its own line or a slot at the end of one. `a: [` with `# c` and `1` on the lines below becomes `a:` followed by `# c` above `- 1`, and `a: {` with `# c` and `b: 1` on the lines below becomes `a:` followed by `# c` above `b: 1`. The data stays the same. Every flow collection around a comment changes style, because block style cannot sit inside flow style: in `[[1], [ # c` followed by `2]]`, the outer sequence and the inner one that holds the comment are printed in block style, and `[1]` next to it stays flow. A comment after the closing bracket (`a: [1] # c`) belongs to the collection, not to its content, so that collection stays flow; when the collection changes style because of another comment, the comment after the bracket moves to the line of the key, ahead of the comments inside. A comment on its own line between the last item and the closing bracket belongs to no item either: it moves above the next entry (after the document's root when none follows), and the collection stays flow. One kind of collection is the exception: a flow collection used as a key stays flow, because a key is one line after its `? `, and its comments are printed on their own lines above the entry (`{ x: 1, { # c` followed by `a: 1}: v }` becomes `x: 1`, `# c`, `? { a: 1 }`, `: v`). A key written in block style keeps its block form, and the comments inside it stay on their nodes. The "Convert block to flow style" quick fix does not print comments this way: see its own entry. See [`formatEnforceBlockStyle`](configuration.md#formatenforceblockstyle) for the setting that prints every collection in block style.
**Complexity:** Medium
**Tier:** 1

---

### The Formatter Keeps the Comment on a Key's Line, a Block Scalar's Header, and an Empty Key's Value [completed]

**Date:** 2026-10-31
**Description:** Replaced in part on 2026-12-17: a value keeps its quotes by default, so `a: "q" # c` stays as it is (see "Quotes Stay; Three Settings Say What Happens to Them"). Replaced in part on 2026-12-16: a value on the line below a key with a comment now stays there, and the key's comment stays on the key's line also when the value has a comment of its own (see "A Comment After a Key Stays on the Key's Line, and the Value Below It"). The formatter used to delete the comment on a key's line (`k: # c`), the comment on a block scalar's header line (`a: | # c`), the comment after the value of an empty key (`: v # c`), and the comment after an explicit key (`? k # c`). It keeps all of them now. A comment stays on its line when the output has that line and a slot on it; otherwise it moves to its own line above the node's line. A comment after a value stays after it (`a: "q" # c` becomes `a: q # c`). A comment on a key's line stays after the key's colon when a block collection, a block scalar, or nothing follows (`k: # c` followed by `sub: 1` becomes `k: # c`). When the value moves up to the key's line, the comment follows it (`k: # c` followed by `v` becomes `k: v # c`). A comment on a block scalar's header line stays after the header indicators (`a: | # c`), never inside the value. A key's comment moves to its own line above the entry when the value has a comment of its own, because the entry has one line and one slot: `k: # c` followed by `v # d` becomes `# c` above `k: v # d`. A comment on a sequence item's dash line (`- # c`) moves to its own line above the dash, as does a key comment on the first entry of an item; both formats read the same data, and the comment keeps reading as a comment of the same node. A comment on the dash line of a later item stays with that item (`- a: 1` followed by `- # d` and `b: 2` becomes `- a: 1`, `# d`, `- b: 2`), and a comment after a quoted value that spans several lines stays with that value instead of moving to the next entry. Because a comment that moves to its own line can now be read as a standalone line, a suppression comment such as `# rlsp-yaml-disable-next-line` on a key's line, when the value has a comment, applies to the entry below it after formatting. The "Convert to block scalar" quick fix replaces a trailing comment on the scalar's line together with the scalar and prints it on the header line instead of after the literal's last content line, where it became part of the value.
**Complexity:** Medium
**Tier:** 1

---

### SchemaStore Assigns Schemas to Files in Any Directory [completed]

**Date:** 2026-10-29
**Description:** SchemaStore now assigns its schemas to files such as `docker-compose.yml`, `.gitlab-ci.yml`, and `action.yml` in any directory. Until now a catalog pattern without a leading `**/` had to match the whole absolute path of the document, so most of the catalog's patterns never applied. A catalog pattern is now read the way yaml-language-server reads it, and like a `schemas` glob: it matches at any directory level from the start of a path segment, a leading `!` excludes files, and one leading `/` is removed. Only the patterns that name a JSON file (`.json`, `.jsonc`, `.json5`) are left out, so files that are not named `*.yml` or `*.yaml`, such as `.clang-format`, get their schema as well. An explicit `**/` no longer matches in the middle of a file name: `**/docker-compose.yml` does not match `my-docker-compose.yml`. When several catalog entries match, the first one in the catalog's order wins, and a modeline or a `schemas` entry still overrides it. See [`schemaStore`](configuration.md#schemastore).
**Complexity:** Medium
**Tier:** 1

---

### `schemas` Accepts the yaml-language-server Forms [completed]

**Date:** 2026-10-29
**Description:** A `schemas` entry can now be copied from a yaml-language-server `yaml.schemas` setting. The value is one glob or an array of globs, and a glob that starts with `!` excludes files from the entry. A glob matches anywhere in the document's path, as in yaml-language-server: `.github/workflows/*.yml` and `*.yaml` now match, where until now only a glob that started at the root of the absolute path (a leading `/` or `**/`) did, so the examples in this project's own README did not apply. An array of globs used to be dropped with a warning; now it applies. A string that starts with `!`, or an entry with only empty globs, used to be accepted silently and is now dropped with a warning, as is an entry with no glob that includes files, with more than 32 globs, with a glob over 256 bytes, or beyond a total of 512 globs. When several entries match a file, the one whose schema URL sorts first wins; before, the winner changed from run to run. A file that an entry excludes goes on to Kubernetes detection and SchemaStore. See [`schemas`](configuration.md#schemas).
**Complexity:** Medium
**Tier:** 1

---

### VS Code Settings Stay in Effect After Startup and After a Change [completed]

**Date:** 2026-10-29
**Description:** In VS Code, the `rlsp-yaml` settings could silently lose their effect right after startup and after every change: the server fell back to the defaults, so options such as `formatSingleQuote` or `customTags` did nothing. The settings now stay in effect.
**Complexity:** Low
**Tier:** 1

### A Wrongly Typed Setting No Longer Resets the Others [completed]

**Date:** 2026-10-28
**Description:** The server used to read its workspace settings as a whole: one value of the wrong type, such as `"kubernetesVersion": 1.29`, `"formatPrintWidth": "80"`, or `"hover": "yes"`, made the read fail. At startup every setting then fell back to its default, a `workspace/didChangeConfiguration` with such a value was dropped as a whole, and nothing told the user. The settings are now read one by one: a setting of the wrong type takes its default, a wrong entry in `customTags` or `schemas` is dropped while the other entries apply, and every other setting takes effect. Each rejected setting or entry writes one warning to the client log that names the setting, the entry, the type it has to be, and the rejected value (never the value of `httpProxy` or `schemas`, which can contain credentials; at most 20 warnings per update). A `null` value and an unknown key stay silent, and a settings payload that is not an object changes nothing. See [Wrong settings](configuration.md#wrong-settings).
**Complexity:** Medium
**Tier:** 1

---

### `false` Sub-Schemas Take Effect for Every Keyword [completed]

**Date:** 2026-10-28
**Description:** A `false` schema ("no value is allowed here") now takes effect wherever a schema can stand: in `properties`, `patternProperties`, `items`, `prefixItems` and the array form of `items`, `contains`, `allOf`, `anyOf`, `oneOf`, `not`, `if`, `then`, `else`, `propertyNames`, `dependentSchemas`, `dependencies`, `unevaluatedItems`, and `contentSchema`, and where a `$ref` points at one. Until now such a `false` was ignored, and in a `prefixItems` list the entries after it moved up one place. A value that meets a `false` schema gets a `schemaNotAllowed` warning ("Value at … is not allowed by the schema") at the value: the value of a forbidden property, an item beyond `items: false`, an item at a `false` `prefixItems` entry, each key under `propertyNames: false`, the mapping that holds a key with a `false` `dependentSchemas` schema. `anyOf`, `oneOf`, `contains`, `not`, and `if` count a `false` schema as one that no value matches. Completion no longer offers a property whose schema is `false`, also not in the snippet that inserts the missing required keys, and hover shows no schema docs at a `false` schema. A `$ref` to `false` used to be left unresolved and accept everything; it now rejects the value. A `false` that stands as the whole schema is still rejected as before, but a `$ref` at the root that points at a `false` definition is applied and reports every document at its root. `additionalProperties: false`, `additionalItems: false`, and `unevaluatedProperties: false` keep their diagnostics and wording. A `$ref` that points at `false` under these three keywords reports the same diagnostic as a literal `false` there (`schemaAdditionalProperty` at the key, `schemaUnevaluatedProperty` at the key, `schemaAdditionalProperties` at the item) instead of `schemaNotAllowed` at the value.
**Complexity:** Medium
**Tier:** 1

---

### Key Completion in a Sequence Item Offers the Keys of the Sequence's Other Items [completed]

**Date:** 2026-10-28
**Description:** Completing a key inside a sequence item offers the keys of the other items of that same sequence. This now holds in every document of a multi-document file, where it used to offer the keys of the first document's sequence at the same path, or none, and in sequences nested inside another sequence's item (`containers[].ports[]`, or a sequence directly inside a sequence item), where it used to offer only the keys of the current item. The innermost sequence around the cursor decides: a key of an item of `ports` offers the keys of the other `ports` items, not those of the enclosing `containers` items. A key in a mapping that sits under a key inside an item still offers only that mapping's own keys.
**Complexity:** Low
**Tier:** 1

---

### Hover and Completion Follow `patternProperties`, `additionalProperties`, and Positional Array Items [completed]

**Date:** 2026-10-27
**Description:** Hover shows the schema docs, and completion offers the keys and enum values, below keys that a schema describes by `patternProperties` or `additionalProperties`, and anywhere further down. This covers GitHub Actions `jobs.<id>` and `jobs.<id>.steps[0].uses`, docker-compose `services.<name>` and the `x-` extension keys, and Kubernetes labels and annotations. A key that a property of the schema names is described by that property, as before, and these two keywords apply only to a key that no property names. When several patterns match a key, the first in the character-code order of the pattern text (so `[a-z]+` comes before `^a`) is used, and the next one when the path continues into something the first does not describe. A key that matches a pattern is not additional, so `additionalProperties` describes only a key that no pattern matches. A pattern that is not a valid regular expression, or is longer than 1024 characters, matches no key. Completion does not offer names for such keys (a job id, a service name): it completes what is inside them. Hover and completion also pick the schema of an array item by its position: the `prefixItems` entry (or the entry of the Draft-04/07 array form of `items`) at the item's index while the index is within it, then `items`, then `additionalItems`, as validation applies them. So the second item of a `prefixItems` sequence gets the docs and the keys that the second entry describes, and an item beyond a tuple with `additionalItems: false` gets none. An array that has such a positional schema of its own does not fall back to the `items` of its `allOf`, `anyOf`, or `oneOf` branches for the positions it describes.
**Complexity:** Medium
**Tier:** 1

---

### Hover Shows Schema Docs for Array Items, Nested Composition, and Keys with Special Characters [completed]

**Date:** 2026-10-27
**Description:** Hover now shows the schema description, type, default, and examples at more positions. It finds the docs for a key below an array item (`containers[0].image`), for an array item itself, and for items of nested sequences. It finds them for a key that a schema declares only inside nested `allOf`, `anyOf`, or `oneOf` branches, and when the first matching branch has no match deeper in the path it tries the next branch. Keys that contain `.` or `[` (such as `app.kubernetes.io/name` or `foo[bar]`), the quoted key `"[]"`, and the empty key `""` are looked up as the keys they are, and no longer cut apart at those characters. A document that holds only a scalar shows the schema's top-level docs. When a schema declares a key in several branches, hover shows the docs of the first one it finds, taking the `allOf` branches first, then `anyOf`, then `oneOf`. Hover and completion also find the items of an array schema that a composition branch declares, such as `anyOf: [{type: array, items: …}, {type: "null"}]`, so the items of such a sequence get hover docs and schema completion (keys and enum values) where they got only structural suggestions before. A schema's own `items` take precedence over `items` in its branches.
**Complexity:** Medium
**Tier:** 1

---

### Kubernetes Auto-Detection Follows Kubernetes Naming and Built-In Groups [completed]

**Date:** 2026-10-27
**Description:** Kubernetes auto-detection now treats a document as a Kubernetes manifest only if its `kind` and `apiVersion` follow Kubernetes naming rules; a document with any other value, such as a `kind` that contains `/` or `..`, no longer triggers a schema fetch and goes on to SchemaStore matching. Auto-detection also builds the file names the schema repository uses, so manifests of groups such as `networking.k8s.io` (Ingress, NetworkPolicy) and `rbac.authorization.k8s.io` (ClusterRole) are now validated against their schemas instead of a missing file. The repository holds schemas only for Kubernetes's own API groups, so custom resources (for example `cert-manager.io/v1` or `kustomize.config.k8s.io/v1beta1`) trigger no Kubernetes fetch and go on to SchemaStore, which can match them by file name. The `kubernetesVersion` setting is checked the same way: it must be `master` or a version such as `1.29.0`, and any other value falls back to `master` with a warning in the client log (the VS Code extension flags it in the settings editor). See [Schema Resolution Priority](configuration.md#schema-resolution-priority).
**Complexity:** Medium
**Tier:** 1

---

### Shared `$ref` Targets [completed]

**Date:** 2026-10-26
**Description:** Each `$ref` target is parsed once and shared, so self-referencing schemas such as the JSON Schema meta-schemas load and are no longer cut at a fixed `$ref` depth. Documents nested deeper than 32 schema levels are validated against the full recursive schema and report the diagnostics it implies. A `$ref` that points to a remote document now also resolves inside definitions and other targets that the schema reaches through a local `$ref`, subject to the same fetch limit and URL restrictions as before. Parsing a schema is bounded in memory: one parse, with the documents it references, has a budget of 128 MiB for the deserialized documents and 256 MiB for the schema built from them, and a schema that exceeds one is rejected as a whole with a Warning in the client log instead of being applied in part.
**Complexity:** High
**Tier:** 1

---

### Complete Schema Composition Support [completed]

**Date:** 2026-10-24
**Description:** Schema validation now evaluates every `allOf`, `anyOf`, and `oneOf` branch of a schema node, not only the first 20. Schemas with many branches (for example cloud-init, with 57 `allOf` branches) now report problems from all of them, and `anyOf`/`oneOf` no longer report a false error when the matching branch comes late. Validation work is bounded in proportion to the size of the document and the number of diagnostics is limited to 10,000 per run; when either bound stops a run early, the server sends a Warning to the client log naming the schema URL and saying that validation is incomplete. See [Schema Validation Limits](configuration.md#schema-validation-limits). Key completion likewise offers properties from every `allOf`, `anyOf`, and `oneOf` branch, so keys defined beyond the 20th branch are suggested too.
**Complexity:** Medium
**Tier:** 1

---

### `.editorconfig` Support for the Formatter [completed]

**Date:** 2026-05-20
**Description:** The formatter now reads `.editorconfig` files automatically. When a `.editorconfig` is present, `max_line_length` sets the print width, `end_of_line` controls line endings, and `insert_final_newline` controls whether a trailing newline is appended. Changes to `.editorconfig` files are picked up live without restarting the server. Users who prefer rlsp-yaml's workspace settings to take unconditional precedence can opt out via `formatRespectEditorconfig: false` (default `true`).
**Complexity:** Low
**Tier:** 1

---

### `formatEnable` Setting [completed]

**Date:** 2026-05-20
**Description:** New `formatEnable` setting (boolean, default `true`) lets users disable rlsp-yaml's built-in YAML formatter while keeping all other features active. When `false`, formatting requests (`textDocument/formatting`, `textDocument/rangeFormatting`, `textDocument/onTypeFormatting`) return no edits. Diagnostics, hover, completion, and code actions continue to work normally. Intended for users who prefer an external formatter (Prettier, dprint, etc.) but still want rlsp-yaml's diagnostics and code actions.
**Complexity:** Low
**Tier:** 1

---

### Zed Editor Extension [completed]

**Description:** rlsp-yaml is now available as a native Zed extension in the [Zed marketplace](https://zed.dev/extensions?query=rlsp-yaml). Install by searching for `rlsp-yaml` in Zed's extension panel — the extension bundles the server and requires no manual LSP configuration. Extension releases are published automatically when a new `rlsp-yaml` crate version is released.
**Complexity:** Low
**Tier:** 1

---

### Claude Code Plugin [completed]

**Description:** rlsp-yaml is now available as a Claude Code plugin, registering the server as a native LSP server. After Claude edits a `.yaml`/`.yml` file, the server's diagnostics and code-navigation flow into Claude's context automatically. The plugin does not bundle or provision a binary — install `rlsp-yaml` yourself (see the [plugin README](../integrations/claude-code/README.md#installing-the-rlsp-yaml-binary)) on any platform this project publishes a release binary for (Linux, macOS, Windows). Install the plugin with `/plugin marketplace add chdalski/rlsp` then `/plugin install rlsp-yaml@rlsp`, or load a local checkout with `--plugin-dir`. Each plugin change is released as a new plugin version and reaches installs through Claude Code's own plugin update mechanism — see [Updating the plugin](../integrations/claude-code/README.md#updating-the-plugin).
**Complexity:** Medium
**Tier:** 1

---

### Custom Tag Type Annotations [completed]

**Description:** The `customTags` setting (and the `$tags=` modeline) now accepts optional type annotations. Append ` scalar`, ` mapping`, or ` sequence` (case-insensitive) to any tag entry to declare the expected node structure. When a tagged node's actual structure doesn't match the declared type, the server emits a `tagTypeMismatch` warning diagnostic. Tags without a type annotation continue to suppress `unknownTag` warnings with no structure check. This format is compatible with the RedHat yaml-language-server `customTags` setting, so existing configurations migrate unchanged. When both workspace settings and a modeline declare the same tag name, the modeline wins.
**Complexity:** Low
**Tier:** 1

---

### Document Symbols [completed]

**Description:** `textDocument/documentSymbol` is now fully implemented, enabling outline view, breadcrumbs, and Go to Symbol in VS Code. YAML keys map to `SymbolKind` (`OBJECT` for mappings, `ARRAY` for sequences, `STRING`/`NUMBER`/`BOOLEAN`/`NULL` for scalars) using the parser's tag-URI output rather than heuristics, so `"42"` (quoted) correctly shows as `STRING` while `42` shows as `NUMBER`. Sequence items under mapping keys show as children with index labels `[0]`, `[1]`, etc.; when the first key of a mapping item is `name`, `id`, or `key`, its value is used as the item's display name and the index becomes the detail text (e.g. name `nginx`, detail `[0]`). Scalar value nodes show the value itself as detail text, truncated to 60 characters with an ellipsis suffix. Non-mapping root documents are now supported: a sequence root produces one symbol per item; a scalar root produces a single symbol whose name is the scalar value. Multi-document YAML files (two or more documents) wrap each document in a `NAMESPACE` symbol named `Document 1`, `Document 2`, etc.; single-document files produce a flat symbol list with no wrapper.
**Complexity:** Medium
**Tier:** 1

---

### Block-to-Flow Code Action Handles Nested Collections [completed]

**Description:** The "Convert block to flow style" code action now handles block collections that contain nested block collections — previously these inputs were silently skipped with no action offered. Supported shapes include: block mapping containing a block mapping value (`outer: {inner: {a: 1}}`), block sequence whose items are block mappings (the Kubernetes `containers:` shape: `containers: [{name: web, image: nginx}, {name: db, image: postgres}]`), block sequence whose items are block sequences, and arbitrarily deep nesting across all combinations. Anchors and tags on inner nested collections are preserved in the flow output.
**Complexity:** Low
**Comment:** The recursive style-flip is local to the code action — no formatter changes required. Comments inside a flipped subtree are not preserved, consistent with the existing flat block-to-flow behavior.
**Tier:** 2

---

### `invalidCharacter` Diagnostic Code [completed]

**Description:** YAML files containing non-printable characters (bytes or code points not in the YAML 1.2 c-printable or nb-json sets) now produce diagnostics with code `invalidCharacter` instead of the generic `yamlSyntax` code. Editors can use this code to distinguish character-set violations from grammar errors and apply different highlighting or suppression rules.
**Complexity:** Low
**Comment:** The parser already detected these violations; this change surfaces the distinction through to LSP clients with no new processing cost.
**Tier:** 2

### Code Actions Honor Formatter Settings [completed]

**Description:** All code actions now respect the user's formatter settings (`formatPrintWidth`, `formatSingleQuote`, `formatBracketSpacing`, `formatPreserveQuotes`) consistently with the document formatter. Previously, code actions used hardcoded defaults regardless of user configuration. The `Convert block to flow style` action's output now wraps at the user's configured `formatPrintWidth` (default 80) instead of a hardcoded value, and the action title no longer appends a `(long line)` suffix when the result is long — the formatter handles wrapping automatically.
**Complexity:** Low
**Comment:** Consistency between the formatter and code actions is the expected UX — users configuring `formatPrintWidth: 120` expect code-action output to also fit within 120 columns.
**Tier:** 1

### `formatIndentSequences` Option [completed]

**Description:** New formatter setting `formatIndentSequences` (boolean, default `true`) controls whether block sequences under mapping keys are indented. When `true` (the default), sequences are indented relative to their key (`key:\n  - item`). When `false`, sequences are placed at the same indentation level as the key (`key:\n- item`). Existing users see no change — the default preserves the previous behavior.
**Complexity:** Low
**Comment:** The indentless style (YAML block sequence syntax per §8.2.1) is common in Docker Compose and Ansible. RedHat yaml-language-server has an equivalent `indentSequence` setting. Both styles are valid YAML 1.2.
**Tier:** 2

### Drop `use_tabs` Formatter Option [completed]

**Description:** The `use_tabs` formatter option has been removed. The formatter always uses space indentation for YAML. When the LSP client sends `insertSpaces: false` (editor configured for tab indentation), the setting is silently ignored and spaces are used instead.
**Complexity:** Low
**Comment:** YAML 1.2 §6.1 forbids tab characters for indentation — the project's own parser rejects tab-indented YAML on re-parse, producing a broken round-trip. RedHat yaml-language-server and Prettier both ignore `insertSpaces: false` for YAML; this change brings rlsp-yaml in line with the ecosystem. The underlying `rlsp-fmt` pretty-printer retains its `use_tabs` option for non-YAML consumers.
**Tier:** 1

### YAML 1.1 Compatibility Diagnostics [completed]

**Description:** Warn when plain scalars would be interpreted differently by YAML 1.1 parsers (Kubernetes, Ansible, GitLab CI, etc.). `yaml11Boolean` (warning) fires for the 16 YAML 1.1 boolean forms not in YAML 1.2 (`yes`, `no`, `on`, `off`, `y`, `n`, and case variants); `yaml11Octal` (info) fires for C-style octal literals (`0777`). Schema-aware variants (`schemaYaml11Boolean`, `schemaYaml11Octal`) escalate severity when the field is schema-typed as `string` — the 1.2 parser accepts the value but downstream 1.1 tools will silently corrupt it; `schemaType` messages are enhanced when a boolean-typed field receives a 1.1 boolean form. Quick fixes: quote value (universally safe, listed first) or convert to canonical 1.2 form (`true`/`false`, `0o777`). All four diagnostics are suppressed when `yamlVersion` is `"1.1"`. The VS Code extension now exposes `rlsp-yaml.yamlVersion` and `rlsp-yaml.validate` settings.
**Complexity:** Medium
**Comment:** Novel approach — parse as YAML 1.2 but warn about 1.1 ambiguities rather than switching the parser. Red Hat's yaml-language-server (issue #532, open since Aug 2021) requests similar quick fixes but provides no cross-version diagnostics. Suppression via `# rlsp-yaml-disable-next-line yaml11Boolean` or `# rlsp-yaml-disable-file yaml11Boolean`.
**Tier:** 1

### `$schema` Draft Detection [completed]

**Description:** Parse the `$schema` keyword to detect which JSON Schema draft a schema targets. Surface the draft in hover/code lens.
**Complexity:** Low
**Comment:** Parse the URI, map to a draft enum. Currently all keywords from all drafts are accepted unconditionally, which works but isn't strictly correct.
**Tier:** 1

### `$id` / `id` Base URI Resolution [completed]

**Description:** Parse `$id` (Draft-06+) and `id` (Draft-04) to establish base URIs for relative `$ref` resolution. Thread base URI through schema parsing.
**Complexity:** Medium-High
**Comment:** Foundational for remote `$ref` support. Nested schemas can override the parent's base URI.
**Tier:** 1

### Remote `$ref` Resolution [completed]

**Description:** Resolve `$ref` URIs that point to external schema documents. Fetch, cache, and parse referenced schemas.
**Complexity:** Medium-High
**Comment:** Depends on `$id` for base URI resolution. Fetch infrastructure (`fetch_schema`, SSRF guards, caching) already exists. Work is in URI resolution and cross-document fragment lookup.
**Tier:** 1

### `format` Validation [completed]

**Description:** Validate string values against JSON Schema `format` keywords (date-time, email, uri, ipv4/v6, hostname, uuid, regex, etc.). Includes IDN/IRI formats via `idna` and `iri-string` crates.
**Complexity:** Medium
**Comment:** Most formats are simple regex or stdlib parses. IDN/IRI handled by external crates. Configurable via `formatValidation` setting (default true for Draft-04/07, annotation-only for 2019-09+).
**Tier:** 2

### `contentEncoding` / `contentMediaType` [completed]

**Description:** Validate encoded string content — decode via `contentEncoding` (base64, base32, base16) and check `contentMediaType` (application/json).
**Complexity:** Low
**Comment:** Uses `data_encoding` crate. Only `application/json` media type validated (decode + `serde_json::from_str`). Annotation-only in Draft 2019-09+.
**Tier:** 2

---

### String Constraints (`pattern`, `minLength`, `maxLength`) [completed]

**Description:** Validate string values against `pattern` regex, `minLength`, and `maxLength` from JSON Schema.
**Complexity:** Low
**Comment:** All three fields already parsed into `JsonSchema` struct but never checked in `schema_validation.rs`. Draft-04 keywords.
**Tier:** 1

### Numeric Constraints (`minimum`, `maximum`, `exclusiveMinimum`, `exclusiveMaximum`, `multipleOf`) [completed]

**Description:** Validate numeric values against bounds and divisibility constraints.
**Complexity:** Low
**Comment:** `minimum`/`maximum` already parsed but never validated. `exclusiveMinimum`/`exclusiveMaximum` need parsing (boolean in Draft-04, number in Draft-06+). `multipleOf` needs parsing. All Draft-04 keywords with Draft-06 evolution.
**Tier:** 1

### `const` Keyword [completed]

**Description:** Validate that a value matches a single fixed value specified by `const`.
**Complexity:** Low
**Comment:** Draft-06 keyword. Simple equality check against a single JSON value. Very common in real schemas — Kubernetes CRDs use `oneOf` + `const` patterns.
**Tier:** 1

### `not` Keyword [completed]

**Description:** Validate that a value does *not* match the given sub-schema.
**Complexity:** Low
**Comment:** Draft-04 keyword. Invert the validation result of a sub-schema. Straightforward composition — run validation, pass if diagnostics are produced.
**Tier:** 2

### `patternProperties` [completed]

**Description:** Match mapping keys against regex patterns and validate their values against corresponding schemas.
**Complexity:** Medium
**Comment:** Draft-04 keyword. Needs new field in `JsonSchema`, parsing, validation, and completion integration. Common in schemas that allow dynamic key names (e.g. Kubernetes labels, environment variables).
**Tier:** 2

### Array Constraints (`minItems`, `maxItems`, `uniqueItems`) [completed]

**Description:** Validate array length bounds and item uniqueness.
**Complexity:** Low
**Comment:** Draft-04 keywords. Need new fields in `JsonSchema` and straightforward validation checks on sequence length and item equality.
**Tier:** 2

### Object Cardinality (`minProperties`, `maxProperties`) [completed]

**Description:** Validate that a mapping has at least `minProperties` and at most `maxProperties` entries.
**Complexity:** Low
**Comment:** Draft-04 keywords. Mirror of `minItems`/`maxItems` for objects. New fields in `JsonSchema`, parsed in `parse_object_fields`, validated in `validate_mapping` via a `validate_mapping_constraints` helper.
**Tier:** 2

### `additionalItems` (Draft-04/07 Tuple Restriction) [completed]

**Description:** Restrict elements beyond a Draft-04/07 tuple prefix (`items` array form). `false` denies extra elements; a schema validates them.
**Complexity:** Low
**Comment:** Draft-04 keyword. Only active when `items` is an array (tuple mode) — suppressed when `prefixItems` (Draft 2020-12) is used instead. Its sub-schema is parsed like any other, `false` included. Validation extracted into a `validate_sequence` helper to keep `validate_node` under the line-length lint limit.
**Tier:** 2

### `dependencies` / `dependentRequired` / `dependentSchemas` [completed]

**Description:** Validate cross-property dependencies — when property A is present, require property B or validate against an additional schema.
**Complexity:** Medium
**Comment:** `dependencies` is Draft-04, split into `dependentRequired` and `dependentSchemas` in Draft 2019-09. Need to support both forms for backwards compatibility. Used in schemas with conditional requirements.
**Tier:** 2

### `propertyNames` [completed]

**Description:** Replaced in part on 2026-12-23: a key is checked as the YAML version of its document reads it, not as a string in every case (see "`propertyNames` Checks a Key as the YAML Version Reads It"). Validate that all mapping keys match a given schema (typically a string schema with `pattern`).
**Complexity:** Low
**Comment:** Draft-06 keyword. Applies a schema to each key string in a mapping. Useful for enforcing key naming conventions.
**Tier:** 2

### `if` / `then` / `else` [completed]

**Description:** Conditional schema application — if a value matches the `if` schema, validate against `then`; otherwise validate against `else`.
**Complexity:** Medium
**Comment:** Draft-07 keyword. Used heavily in real-world schemas for polymorphic validation (e.g. "if type is X, require fields A and B"). Builds on existing composition validation infrastructure.
**Tier:** 2

### `contains` / `minContains` / `maxContains` [completed]

**Description:** Validate that an array contains at least one item matching a schema, with optional min/max count bounds.
**Complexity:** Medium
**Comment:** `contains` is Draft-06, `minContains`/`maxContains` added in Draft 2019-09. Needs sub-schema evaluation per array item with counting.
**Tier:** 2

### Color Provider [completed]

**Description:** Detect color values (hex codes, CSS named colors, RGB/HSL expressions) in YAML values and provide color picker integration via `textDocument/documentColor` and `textDocument/colorPresentation`.
**Complexity:** Medium
**Comment:** Format-agnostic LSP feature — applies to any YAML file with color values (theme configs, CI badge definitions, UI settings). Requires regex-based color detection and color format conversion.
**Tier:** 2

### `prefixItems` (Tuple Validation) [completed]

**Description:** Validate array items positionally — each array index validated against a different schema.
**Complexity:** Medium
**Comment:** Draft 2020-12 keyword replacing the Draft-04 tuple form of `items` (when `items` is an array). Needs new field and positional item validation logic.
**Tier:** 3

### `$anchor` / `$dynamicRef` / `$dynamicAnchor` [completed]

**Description:** Support named anchors and dynamic reference resolution across schema documents.
**Complexity:** High
**Comment:** Draft 2019-09 / 2020-12 keywords. `$anchor` names a schema location; `$dynamicRef`/`$dynamicAnchor` enable dynamic dispatch in recursive schemas. Requires changes to `$ref` resolution infrastructure.
**Tier:** 3

### `unevaluatedProperties` / `unevaluatedItems` [completed]

**Description:** Reject properties or items not evaluated by any sub-schema in `allOf`/`anyOf`/`oneOf`/`if`/`then`/`else`.
**Complexity:** High
**Comment:** Draft 2019-09 keywords. Requires tracking which properties/items were "evaluated" during composition — a cross-cutting concern that touches the entire validation walk. The hardest keywords to implement correctly.
**Tier:** 3

### `$vocabulary` [completed]

**Description:** Declare which JSON Schema vocabularies a schema uses, enabling vocabulary-aware validation.
**Complexity:** High
**Comment:** Draft 2019-09 keyword. Meta-schema feature that controls which keyword sets are recognized. Affects schema parsing — requires vocabulary registry and conditional keyword handling.
**Tier:** 3

---

### Proxy Support for Schema Fetching [completed]

**Description:** Allow users to configure an HTTP proxy for schema fetching, supporting corporate environments behind firewalls.
**Complexity:** Low
**Comment:** `ureq` supports proxy configuration. Added `httpProxy` setting plumbed through to the fetch layer.
**Tier:** 3

### Range Formatting [completed]

**Description:** Implement `textDocument/rangeFormatting` to format a selected region of a YAML document.
**Complexity:** Low
**Comment:** Depends on full document formatting infrastructure. Full document formatted internally; the edit replaces the whole region the formatter changes (the lines between the leading and trailing lines that formatting keeps, line breaks included) when the requested lines touch it, so it may reach beyond the selected lines and applying it gives the full-format text. A range outside the region gets no edit.
**Tier:** 3

### Formatter Conformance — 100% Round-Trip [completed]

**Description:** The formatter achieves 100% conformance on the
YAML Test Suite: all 351 stream cases and all 375 loader cases pass
after a format-then-parse round-trip. Formatted output re-parses to
an AST identical to the original.
**Complexity:** High
**Comment:** Conformance required fixing document marker handling,
block scalar edge cases, and quoting decisions for reserved keywords.
The `rlsp-yaml-parser` loader was extended with `explicit_start` and
`explicit_end` fields so the formatter can faithfully preserve `---`
and `...` markers.
**Tier:** 1

### Document Marker Handling in Formatter [completed]

**Description:** The formatter preserves explicit `---` document-start
and `...` document-end markers from the source. When the original
document used explicit markers, formatted output includes them; when
no markers were present, none are added. The `Document<Span>` AST
exposes `explicit_start` and `explicit_end` boolean fields populated
by the loader.
**Complexity:** Low
**Comment:** Required for formatter round-trip conformance — stripping
or adding markers changes the YAML document structure as observed by
strict parsers. Sourced from the parser AST rather than scanning raw
text.
**Tier:** 1

### Full Document Formatting [completed]

**Description:** Implement `textDocument/formatting` to reformat entire YAML documents using Wadler-Lindig pretty-printing engine.
**Complexity:** High
**Comment:** Built on `rlsp-fmt`, a workspace crate implementing the Wadler-Lindig algorithm. Configurable via `formatPrintWidth`, `formatSingleQuote`, and `formatPreserveQuotes` settings.
**Tier:** 3

### SchemaStore Integration [completed]

**Description:** Automatically fetch schema associations from SchemaStore so common file types validate without user configuration.
**Complexity:** Medium
**Comment:** Fetches SchemaStore catalog and matches filenames against `fileMatch` patterns. High user value — most YAML files have a schema on SchemaStore.
**Tier:** 3

### Kubernetes-Aware Schema Resolution [completed]

**Description:** Auto-detect Kubernetes manifests by inspecting `apiVersion` and `kind` fields and fetch the correct schema from yannh/kubernetes-json-schema.
**Complexity:** Medium
**Comment:** Motivated by redhat-developer/yaml-language-server#1213. Resolves version-specific schemas automatically using `kubernetesVersion` setting.
**Tier:** 3

### File Watcher Registration [completed]

**Description:** Register `workspace/didChangeWatchedFiles` capability so the server reacts to file changes without relying on the editor extension.
**Complexity:** Low
**Comment:** Registers for `**/*.yaml` and `**/*.yml` file patterns.
**Tier:** 3

### Schema Association Configuration [completed]

**Description:** More flexible file-to-schema mapping via workspace `schemas` setting with glob patterns.
**Complexity:** Medium
**Comment:** Maps schema URL to glob patterns. Combined with modeline and SchemaStore for multi-source schema resolution.
**Tier:** 3

### Semantic Highlighting [completed]

**Description:** Provide semantic tokens for richer syntax highlighting of keys, values, anchors, aliases, tags, and comments.
**Complexity:** High
**Comment:** Full SemanticTokensProvider protocol — token types, legends, delta encoding. 8 token types, 1 modifier.
**Tier:** 3

### Schema Disable via Modeline [completed]

**Description:** Allow users to disable schema validation for a specific file using `# yaml-language-server: $schema=none`.
**Complexity:** Low
**Comment:** Added sentinel value check to existing modeline parser.
**Tier:** 2

### Hover Formatting Improvements [completed]

**Description:** Format JSON examples in hover with proper indentation instead of single-line JSON stringify output.
**Complexity:** Low
**Comment:** Improved hover display with formatted schema sections, max 3 examples, truncated descriptions.
**Tier:** 2

### Multi-Required Snippet Completion [completed]

**Description:** When completing a key, offer a snippet that inserts all remaining required properties at once with placeholder values.
**Complexity:** Medium
**Comment:** Generates snippets with placeholders for all missing required properties in a single completion item.
**Tier:** 2

### Exclude Deprecated Properties from Completion [completed]

**Description:** Mark deprecated schema properties with strikethrough in completion results.
**Complexity:** Low
**Comment:** Checks the `deprecated` flag in JSON Schema during completion item construction.
**Tier:** 1

### Expected Properties in Diagnostic Messages [completed]

**Description:** List expected property names in "missing required property" diagnostics.
**Complexity:** Low
**Comment:** Enriched `schemaRequired` diagnostic message text with property name list.
**Tier:** 1

### Duplicate Key Detection [completed]

**Description:** Replaced in part on 2026-12-22: two keys are compared by the type and value the parser reads, no longer by their text (see "Two Keys Are the Same Key When They Have the Same Type and Value"). Emit diagnostics when duplicate keys are found in a YAML mapping.
**Complexity:** Medium
**Comment:** Text-based detection (parsed ASTs deduplicate keys). Document-scoped with flow-style and sequence-item scope handling.
**Tier:** 1

### Tab-to-Spaces On-Type Formatting [won't implement]

**Description:** Convert tab characters to spaces on-type.
**Complexity:** Low
**Comment:** Most editors handle tab-to-spaces natively. Risk of conflicting with editor settings.
**Tier:** 4

### Multiple Schemas per File [won't implement]

**Description:** Support different schemas for different documents within a multi-document YAML file or sub-values within a document.
**Complexity:** High
**Comment:** Requires significant architecture changes for per-sub-value schema assignment.
**Tier:** 4

### Embedded Language Support [won't implement]

**Description:** Support syntax highlighting and validation for embedded languages (JSON, SQL, etc.) within YAML string values.
**Complexity:** High
**Comment:** Very high effort — language embedding, delegating to sub-LSPs. Niche use case.
**Tier:** 4

### Localized Validation Messages [won't implement]

**Description:** Internationalize diagnostic messages for user locale support.
**Complexity:** High
**Comment:** Cross-cutting concern touching every diagnostic string. High maintenance cost for a developer-focused tool.
**Tier:** 4
