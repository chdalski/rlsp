---
test-name: tag-redundant-removed-on-non-empty-scalar
category: tag
settings:
  format_remove_redundant_tags: true
---

# Test: format_remove_redundant_tags Removes a Core Schema Tag the Value Has Anyway

With `format_remove_redundant_tags` a core schema tag that the printed value
resolves to without it is removed. A tag that gives the value another type
stays.

## Test-Document

```yaml
a: !!str hello
b: !!int 1
c: !!str 123
```

## Expected-Document

```yaml
a: hello
b: 1
c: !!str 123
```
