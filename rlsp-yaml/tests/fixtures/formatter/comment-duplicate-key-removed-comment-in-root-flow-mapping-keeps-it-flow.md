---
test-name: comment-duplicate-key-removed-comment-in-root-flow-mapping-keeps-it-flow
category: comments
settings:
  format_remove_duplicate_keys: true
---

# Test: A root flow mapping that receives a moved comment stays a flow mapping

A root flow mapping that receives a moved comment stays a flow mapping and prints the comment above the entry that received it.

## Test-Document

```yaml
{a: 1, # c
 b: 2, a: 3}
```

## Expected-Document

```yaml
{
  # c
  b: 2,
  a: 3
  }
```
