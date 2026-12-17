---
test-name: comment-flow-sequence-stays-flow
category: comments
---

# Test: A Flow Sequence That Holds A Comment Stays A Flow Sequence

A flow sequence with a comment inside is printed in flow style, one item per line, and the comment stays above the item it preceded. The output reads the same data.

## Test-Document

```yaml
a: [
  # c
  1
  ]
```

## Expected-Document

```yaml
a: [
    # c
    1,
  ]
```
