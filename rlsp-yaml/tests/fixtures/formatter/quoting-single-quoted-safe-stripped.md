---
test-name: quoting-single-quoted-safe-stripped
category: quoting
settings:
  format_remove_unneeded_quotes: true
---

# Test: Single-Quoted Safe String Is Stripped to Plain

A single-quoted string that does not need quoting is emitted as a plain scalar.
The formatter removes unnecessary quoting regardless of the original quote style.

The fixture sets `format_remove_unneeded_quotes`; without it every quoted
scalar keeps its quotes.

## Test-Document

```yaml
value: 'hello'
```

## Expected-Document

```yaml
value: hello
```
