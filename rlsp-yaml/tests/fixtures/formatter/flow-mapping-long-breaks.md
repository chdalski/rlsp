---
test-name: flow-mapping-long-breaks
category: flow-style
settings:
  print_width: 20
---

# Test: Long Flow Mapping Breaks Across Lines

When a flow mapping is too wide for the `print_width`, the Wadler-Lindig
pretty-printer breaks it across lines as Prettier does: the mapping moves to
the line below its key, each entry ends in a comma, and the closing brace
stands on a line of its own, one level deeper than the key.

## Test-Document

```yaml
meta: {alpha: one, bravo: two, charlie: three, delta: four}
```

## Expected-Document

```yaml
meta:
  {
    alpha: one,
    bravo: two,
    charlie: three,
    delta: four,
  }
```
