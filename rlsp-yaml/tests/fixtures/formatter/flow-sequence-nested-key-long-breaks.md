---
test-name: flow-sequence-nested-key-long-breaks
category: flow-style
settings:
  print_width: 20
---

# Test: Long Flow Sequence Under a Nested Key Closes Deeper Than the Key

A broken flow sequence moves to the line below its key, one level in, and its
closing bracket stands on a line of its own, one level deeper than the key. A bracket at the key's
column is not valid YAML, because flow content inside a block collection must
be indented deeper than the parent.

## Test-Document

```yaml
k:
  items: [alpha, bravo, charlie]
```

## Expected-Document

```yaml
k:
  items:
    [
      alpha,
      bravo,
      charlie,
    ]
```
