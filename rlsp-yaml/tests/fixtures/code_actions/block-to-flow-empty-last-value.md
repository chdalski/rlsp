---
test-name: block-to-flow-empty-last-value
category: block-to-flow
cursor: 0:0
applies-action: Convert block to flow style
---

# Test: An empty last value ends the edit right after its colon; the comment stays.

An entry with an empty value prints as its key alone in the flow mapping. The fixture pins the range of the edit and the text around it.

## Test-Document

```yaml
a:
  b: 1
  c:
# n
d: 1
```

## Expected-Document

```yaml
a: { b: 1, c }
# n
d: 1
```
