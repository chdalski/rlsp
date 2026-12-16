---
test-name: structure-nested-sequence-in-sequence
category: structure
---

# Test: Nested Sequence in Sequence

A sequence-in-sequence (using `- - item` syntax) is preserved: the first
inner item stays on the line of the outer dash, the others follow in its column.

## Test-Document

```yaml
outer:
  - - inner1
    - inner2
  - simple
```

## Expected-Document

```yaml
outer:
  - - inner1
    - inner2
  - simple
```
