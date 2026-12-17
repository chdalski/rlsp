---
test-name: block-scalar-tab-only-content-line
category: block-scalar
---

# Test: Literal Block Scalar Whose First Line Is Only A Tab Gets No Indentation Indicator

A tab is content, not indentation. The line that holds only a tab is the first
line of content and gives the indentation of the scalar, so the header needs no
indentation indicator.

## Test-Document

```yaml
foo: |
 	
bar: 1
```

## Expected-Document

```yaml
foo: |
  	
bar: 1
```
