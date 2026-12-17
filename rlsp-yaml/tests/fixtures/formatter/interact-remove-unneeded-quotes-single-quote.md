---
test-name: interact-remove-unneeded-quotes-single-quote
category: interaction
settings:
  format_remove_unneeded_quotes: true
  single_quote: true
---

# Test: format_remove_unneeded_quotes + single_quote — The Quotes That Stay Are Single

`format_remove_unneeded_quotes` goes first: a string that reads the same
without quotes loses them. `single_quote` then chooses the kind of quotes for
the strings that keep theirs: `"5000"` is a number without its quotes and
prints as `'5000'`.

## Test-Document

```yaml
name: "web"
port: "5000"
```

## Expected-Document

```yaml
name: web
port: '5000'
```
