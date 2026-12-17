---
test-name: comment-sequence-item-first-key-comment-stays-on-key-line
category: comments
---

# Test: The Key Comment Of A Sequence Item's First Entry Stays On The Key's Line

The first entry of the item starts on the dash line. Its key's comment stays after the key, and the value stays on the line below with its own comment.

## Test-Document

```yaml
- k: # c
    v # d
```

## Expected-Document

```yaml
- k: # c
    v # d
```
