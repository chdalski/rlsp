---
test-name: tag-core-schema-kept-on-non-empty-scalar
category: tag
---

# Test: Core Schema Tag Stays on a Non-Empty Scalar

A tag prints as it was written, also a core schema tag that the value would
have without it: a tag is content of the document (YAML 1.2.2, section 3.3.2).
`format_remove_redundant_tags` removes it (see
`tag-redundant-removed-on-non-empty-scalar`).

## Test-Document

```yaml
value: !!str hello
```

## Expected-Document

```yaml
value: !!str hello
```
