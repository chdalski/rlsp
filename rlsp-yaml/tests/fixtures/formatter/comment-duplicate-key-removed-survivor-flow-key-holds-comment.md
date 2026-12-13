---
test-name: comment-duplicate-key-removed-survivor-flow-key-holds-comment
category: comments
settings:
  format_remove_duplicate_keys: true
---

# Test: The moved comment goes above the entry whose flow collection key holds a comment

The moved comment goes above the entry. The comment inside the flow collection key stays inside the key.

## Test-Document

```yaml
a: 1 # x
? [b, # in
  c]
: v
a: 2
```

## Expected-Document

```yaml
# x
? [
    b,  # in
    c
    ]
: v
a: 2
```
