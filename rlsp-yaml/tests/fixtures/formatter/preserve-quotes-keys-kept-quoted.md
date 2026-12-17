---
test-name: preserve-quotes-keys-kept-quoted
category: quoting
settings:
  preserve_quotes: true
---

# Test: Quoted Mapping Keys Are Preserved

`preserve_quotes` applies to keys as well as values: a quoted key keeps the kind
of quotes it was written with, whatever `single_quote` says.

## Test-Document

```yaml
"key": value
```

## Expected-Document

```yaml
"key": value
```
