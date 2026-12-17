---
test-name: quoting-double-quoted-safe-stripped
category: quoting
settings:
  format_remove_unneeded_quotes: true
---

# Test: Double-Quoted Safe String Is Stripped to Plain

A double-quoted string that does not need quoting (no reserved keywords, no
special characters) is emitted as a plain scalar. Unnecessary quotes are noise
in most YAML documents.

The fixture sets `format_remove_unneeded_quotes`; without it every quoted
scalar keeps its quotes.

## Test-Document

```yaml
value: "python"
```

## Expected-Document

```yaml
value: python
```
