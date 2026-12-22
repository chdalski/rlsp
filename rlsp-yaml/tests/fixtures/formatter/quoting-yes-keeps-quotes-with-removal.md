---
test-name: quoting-yes-keeps-quotes-with-removal
category: quoting
settings:
  format_remove_unneeded_quotes: true
---

# Test: Quoted `yes` Keeps Its Quotes With `format_remove_unneeded_quotes`

YAML 1.2 reads the plain word `yes` as a string, YAML 1.1 as a boolean. The
formatter removes quotes only where both versions read the same string
without them, so `"yes"` keeps its quotes in every file.

Ref: YAML 1.2 §10.3.2 — Core Schema; https://yaml.org/type/bool.html

## Test-Document

```yaml
value: "yes"
```

## Expected-Document

```yaml
value: "yes"
```
