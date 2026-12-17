---
test-name: interact-remove-unneeded-quotes-yaml-version-v1-1
category: interaction
settings:
  format_remove_unneeded_quotes: true
  yaml_version: "1.1"
---

# Test: format_remove_unneeded_quotes + yaml_version V1.1 — A YAML 1.1 Boolean Word Keeps Its Quotes

`format_remove_unneeded_quotes` removes the quotes of a string that reads the
same without them, and `yaml_version` decides which strings those are. Under
YAML 1.1 the plain word `yes` is a boolean, so `"yes"` keeps its quotes, while
`"web"` loses them.

Contrast with `yaml_version: "1.2"`, where `yes` is a string: there `"yes"`
loses its quotes too (see `quoting-yes-stripped-v1-2`).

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
