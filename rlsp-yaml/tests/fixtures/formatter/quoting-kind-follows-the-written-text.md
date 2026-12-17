---
test-name: quoting-kind-follows-the-written-text
category: quoting
---

# Test: The Kind Of Quotes Follows The Written Text

A quoted scalar keeps quotes, and their kind follows the text between them, as
in Prettier: a `\` in single quotes, or an escape other than `\"` in double
quotes, keeps kind and text; else text that holds `"` prints in single quotes
and text that holds `'` in double quotes; else the preferred kind is used,
which is double quotes. Escapes stay as they were written.

## Test-Document

```yaml
a: "double"
b: 'single'
c: 'C:\p'
d: "say \"hi\""
'k': "it's"
e: 'it''s'
f: "\u00e9 \"x\""
g: "\x41"
h: plain
```

## Expected-Document

```yaml
a: "double"
b: "single"
c: 'C:\p'
d: 'say "hi"'
"k": "it's"
e: "it's"
f: "\u00e9 \"x\""
g: "\x41"
h: plain
```
