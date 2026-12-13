---
test-name: block-scalar-disabled-by-comment-line-below
category: block-scalar
cursor: 0:0
disables-action: Convert to block scalar (literal)
disabled-reason: The block scalar would change the value or the comments of the document
---

# Test: An indented comment line below the value disables the action

After the edit the comment line would be content of the block scalar.

## Test-Document

```yaml
description: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
  # note
other: 1
```
