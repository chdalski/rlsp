---
test-name: tag-redundant-removed-on-collections
category: tag
settings:
  format_remove_redundant_tags: true
---

# Test: format_remove_redundant_tags Removes `!!map` and `!!seq` of the Kind

With `format_remove_redundant_tags` `!!map` on a mapping and `!!seq` on a
sequence are removed. `!!set` and the non-specific `!` stay: each says
something the collection does not say without it.

## Test-Document

```yaml
mapping: !!map
  a: 1
sequence: !!seq
  - a
set: !!set
  ? a
plain: !
  b: 2
```

## Expected-Document

```yaml
mapping:
  a: 1
sequence:
  - a
set: !!set
  ? a
plain: !
  b: 2
```
