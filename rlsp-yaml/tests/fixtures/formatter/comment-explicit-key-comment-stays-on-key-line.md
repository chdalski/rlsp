---
test-name: comment-explicit-key-comment-stays-on-key-line
category: comments
---

# Test: A Comment On An Explicit Key's Line Stays On The Key's Line

The explicit key is printed as an implicit key. The comment stays after the key, and the value goes on the line below it: after the value the comment would read as the value's.

## Test-Document

```yaml
? k # c
: v
```

## Expected-Document

```yaml
k: # c
  v
```
