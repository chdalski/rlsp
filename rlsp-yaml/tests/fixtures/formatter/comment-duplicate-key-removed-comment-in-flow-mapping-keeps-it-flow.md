---
test-name: comment-duplicate-key-removed-comment-in-flow-mapping-keeps-it-flow
category: comments
settings:
  format_remove_duplicate_keys: true
---

# Test: A flow mapping that receives a moved comment stays a flow mapping

A flow mapping that receives a moved comment stays a flow mapping and prints the comment above the entry that received it.

## Test-Document

```yaml
x: {a: 1, # c
 b: 2, a: 3}
y: 1
```

## Expected-Document

```yaml
x: {
    # c
    b: 2,
    a: 3,
  }
y: 1
```
