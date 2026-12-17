---
test-name: block-scalar-whitespace-only-mixed-whitespace
category: block-scalar
---

# Test: Literal Block Scalar With A Line Of A Space And Tabs Keeps Its Indentation Indicator

The indentation indicator `1` makes the second space of the line part of the
value: without it the content indentation is that of the line itself, and the
value starts with the tab. The value starts with a space, so the formatter
prints an indentation indicator too, with its own indentation width.

## Test-Document

```yaml
key: |1
  	  
```

## Expected-Document

```yaml
key: |2
   	  
```
