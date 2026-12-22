---
test-name: interact-remove-unneeded-quotes-yaml-1-1-boolean
category: interaction
settings:
  format_remove_unneeded_quotes: true
---

# Test: format_remove_unneeded_quotes — A YAML 1.1 Boolean Word Keeps Its Quotes

`format_remove_unneeded_quotes` removes the quotes of a string only where YAML
1.2 and YAML 1.1 both read the same string without them. YAML 1.1 reads the
plain word `yes` as a boolean, so `"yes"` keeps its quotes in every file,
while `"web"` loses them. The YAML version of the file changes nothing.

Ref: YAML 1.2 §10.3.2 — Core Schema; https://yaml.org/type/bool.html

## Test-Document

```yaml
enabled: "yes"
name: "web"
```

## Expected-Document

```yaml
enabled: "yes"
name: web
```
