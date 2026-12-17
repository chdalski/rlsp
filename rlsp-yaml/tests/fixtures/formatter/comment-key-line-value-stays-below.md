---
test-name: comment-key-line-value-stays-below
category: comments
---

# Test: A Value Below A Key With A Comment Stays Below It

The value is on the line below the key in the source and stays there in the output. The comment stays on the key's line.

## Test-Document

```yaml
k: # c
  v
```

## Expected-Document

```yaml
k: # c
  v
```
