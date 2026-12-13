---
test-name: block-scalar-disabled-by-line-of-spaces
category: block-scalar
cursor: 0:0
disables-action: Convert to block scalar (folded)
disabled-reason: A block scalar cannot hold this value
---

# Test: A value with a line of spaces disables the action

The formatter prints such a value double-quoted, so the action has no block
scalar to offer.

## Test-Document

```yaml
description: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n   "
```
