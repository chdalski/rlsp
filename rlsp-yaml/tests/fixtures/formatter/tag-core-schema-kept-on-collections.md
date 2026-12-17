---
test-name: tag-core-schema-kept-on-collections
category: tag
---

# Test: Core Schema Tags on Collections Stay

`!!map` on a mapping and `!!seq` on a sequence print as written.
`format_remove_redundant_tags` removes them (see
`tag-redundant-removed-on-collections`).

## Test-Document

```yaml
mapping: !!map
  a: 1
sequence: !!seq
  - a
```

## Expected-Document

```yaml
mapping: !!map
  a: 1
sequence: !!seq
  - a
```
