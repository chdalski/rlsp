---
test-name: comment-key-and-value-each-keep-their-comment
category: comments
---

# Test: The Comments Of A Key And Of Its Value Each Stay On Their Line

The value stands on the line below the key, as written. The comment after the key stays on the key's line and the comment after the value on the value's line.

## Test-Document

```yaml
k: # c
  v # d
```

## Expected-Document

```yaml
k: # c
  v # d
```
