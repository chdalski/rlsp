---
test-name: comment-flow-collection-with-nested-comment-keeps-siblings-on-one-line
category: comments
---

# Test: Only The Flow Collections Around A Comment Print On Several Lines

A comment ends at the line break, so every flow collection around a comment prints one item per line. The flow collection next to it, with no comment inside, stays on one line.

## Test-Document

```yaml
[[1, 2], [ # c
  3]]
```

## Expected-Document

```yaml
[
  [1, 2],
  [
    # c
    3
    ]
  ]
```
