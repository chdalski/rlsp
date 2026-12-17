---
test-name: interact-remove-redundant-tags-remove-unneeded-quotes
category: interaction
settings:
  format_remove_redundant_tags: true
  format_remove_unneeded_quotes: true
---

# Test: format_remove_redundant_tags + format_remove_unneeded_quotes

The quotes are decided first, then the tag against the printed value: `"123"`
keeps its quotes, so it is a string without its `!!str`, which goes; `"web"`
loses its quotes and its `!!str`.

## Test-Document

```yaml
a: !!str "123"
b: !!str "web"
c: !!int "5"
```

## Expected-Document

```yaml
a: "123"
b: web
c: !!int "5"
```
