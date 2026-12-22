---
test-name: quoting-on-keeps-quotes-with-removal
category: quoting
settings:
  format_remove_unneeded_quotes: true
---

# Test: Quoted `on` Keeps Its Quotes With `format_remove_unneeded_quotes`

YAML 1.2 reads the plain word `on` as a string, YAML 1.1 as a boolean. The
formatter removes quotes only where both versions read the same string
without them, so `"on"` keeps its quotes in every file.

Ref: YAML 1.2 §10.3.2 — Core Schema; https://yaml.org/type/bool.html

## Test-Document

```yaml
value: "on"
```

## Expected-Document

```yaml
value: "on"
```
