---
test-name: comment-key-line-anchored-value-below
category: comments
---

# Test: The Anchor Of A Value Below A Key With A Comment Stays On The Key's Line

The comment stays on the key's line and the value on the line below it. The anchor, written on the key's line before the comment, stays there.

## Test-Document

```yaml
a: &x # c
  v
```

## Expected-Document

```yaml
a: &x # c
  v
```
