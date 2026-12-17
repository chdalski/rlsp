---
test-name: comment-flow-mapping-stays-flow
category: comments
---

# Test: A Flow Mapping That Holds A Comment Stays A Flow Mapping

A flow mapping with a comment inside is printed in flow style, one entry per line, and the comment stays above the key it preceded. The output reads the same data.

## Test-Document

```yaml
a: {
  # c
  b: 1
  }
```

## Expected-Document

```yaml
a: {
    # c
    b: 1,
  }
```
