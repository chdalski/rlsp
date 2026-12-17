---
test-name: flow-sequence-long-breaks
category: flow-style
settings:
  print_width: 20
---

# Test: Long Flow Sequence Breaks Across Lines

When a flow sequence is too wide to fit on one line within `print_width`, the
Wadler-Lindig pretty-printer breaks it across lines as Prettier does: the
sequence moves to the line below its key, each item ends in a comma, and the
closing bracket stands on a line of its own, one level deeper than the key.

## Test-Document

```yaml
items: [alpha, bravo, charlie]
```

## Expected-Document

```yaml
items:
  [
    alpha,
    bravo,
    charlie,
  ]
```
