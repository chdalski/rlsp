---
test-name: comment-explicit-key-kept-form-has-two-slots
category: comments
---

# Test: The Comments After a Flow Collection Key and After Its Value Both Stay

A flow collection key prints without `?`, as Prettier prints it. The comment
after the key stays on the key's line, and the value goes to the line below
with its own comment.

## Test-Document

```yaml
? [a, b] # c
: v # d
```

## Expected-Document

```yaml
[a, b]: # c
  v # d
```
