---
test-name: block-scalar-line-of-spaces-stays-content
category: block-scalar
---

# Test: A Line Of Spaces In A Literal Block Scalar Stays Content

A line of a block scalar that holds more spaces than the indentation of the
content is content: the spaces beyond the indentation are part of the value.
The formatter prints the scalar as a block scalar and keeps those spaces.

## Test-Document

```yaml
- |
  x
    
  y
```

## Expected-Document

```yaml
- |
  x
    
  y
```
