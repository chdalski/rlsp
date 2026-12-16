---
test-name: comment-trailing-one-space
category: comments
---

# Test: One Space Stands Before a Comment at the End of a Line

However many spaces or tabs the input has before a comment at the end of
a line, the output has one space, as Prettier prints it. The comment stays
at its entry.

## Test-Document

```yaml
a: 1   # c
b:     # d
  - x      # e
s: |  # f
  t
```

## Expected-Document

```yaml
a: 1 # c
b: # d
  - x # e
s: | # f
  t
```
