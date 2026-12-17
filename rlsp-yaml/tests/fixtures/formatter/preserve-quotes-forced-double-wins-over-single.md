---
test-name: preserve-quotes-forced-double-wins-over-single
category: quoting
settings:
  preserve_quotes: true
  single_quote: true
---

# Test: Spec-Forced Double Quoting Overrides preserve_quotes and singleQuote

A scalar whose value only an escape can write (a line break, a control character)
always prints double-quoted, with its escapes as written, whatever
`preserve_quotes: true` or `single_quote: true` say.

The value of `"value\nline2"` holds a line break. With `single_quote: true` and
`preserve_quotes: true` the output is still double-quoted.

## Test-Document

```yaml
key: "value\nline2"
```

## Expected-Document

```yaml
key: "value\nline2"
```
