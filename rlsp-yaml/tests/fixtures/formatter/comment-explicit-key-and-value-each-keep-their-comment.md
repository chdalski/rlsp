---
test-name: comment-explicit-key-and-value-each-keep-their-comment
category: comments
---

# Test: The Comments Of An Explicit Key And Of Its Value Each Stay On Their Line

The explicit key is printed as an implicit key. The comment after the key stays on the key's line, and the value stays on the line below it with its own comment.

## Test-Document

```yaml
? k # c
: v # d
```

## Expected-Document

```yaml
k: # c
  v # d
```
