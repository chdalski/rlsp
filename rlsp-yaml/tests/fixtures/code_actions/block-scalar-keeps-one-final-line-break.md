---
test-name: block-scalar-keeps-one-final-line-break
category: block-scalar
cursor: 0:0
applies-action: literal
---

# Test: A value that ends in one line break gets the header without an indicator

The header `|` keeps one final line break (YAML 1.2.2 §8.1.1.2, clip
chomping), which is the end of this value.

## Test-Document

```yaml
description: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n"
other: 1
```

## Expected-Document

```yaml
description: |
  aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
other: 1
```
