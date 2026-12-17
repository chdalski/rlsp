---
test-name: flow-sequence-in-sequence-item-long-breaks
category: flow-style
settings:
  print_width: 20
---

# Test: Long Flow Sequence in a Sequence Item Closes Deeper Than the Dash

A flow sequence that breaks inside a block sequence item stays on the line of
the dash; its items stand one level deeper than the bracket, and the closing
bracket one level deeper than the dash.

## Test-Document

```yaml
- [alpha, bravo, charlie]
```

## Expected-Document

```yaml
- [
    alpha,
    bravo,
    charlie,
  ]
```
