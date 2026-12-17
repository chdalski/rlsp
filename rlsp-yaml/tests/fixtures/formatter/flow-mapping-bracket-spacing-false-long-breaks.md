---
test-name: flow-mapping-bracket-spacing-false-long-breaks
category: flow-style
settings:
  print_width: 20
  bracket_spacing: false
---

# Test: Long Flow Mapping Without Bracket Spacing Breaks as with It

With `bracket_spacing: false` a broken flow mapping has no padding inside the
braces, and it breaks as with the default `bracket_spacing: true`: the mapping
moves to the line below its key, each entry ends in a comma, and the closing
brace stands on a line of its own, one level deeper than the key.

## Test-Document

```yaml
meta: {alpha: one, bravo: two, charlie: three}
```

## Expected-Document

```yaml
meta:
  {
    alpha: one,
    bravo: two,
    charlie: three,
  }
```
