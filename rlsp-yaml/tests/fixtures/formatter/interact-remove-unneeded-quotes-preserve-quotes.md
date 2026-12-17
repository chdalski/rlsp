---
test-name: interact-remove-unneeded-quotes-preserve-quotes
category: interaction
settings:
  format_remove_unneeded_quotes: true
  preserve_quotes: true
---

# Test: format_remove_unneeded_quotes + preserve_quotes — The Quotes That Stay Keep Their Kind

`format_remove_unneeded_quotes` goes first: a string that reads the same
without quotes loses them. `preserve_quotes` then keeps the written kind of
quotes for the strings that keep theirs: `'5000'` stays single-quoted.

## Test-Document

```yaml
name: 'web'
port: '5000'
flag: "true"
```

## Expected-Document

```yaml
name: web
port: '5000'
flag: "true"
```
