---
test-name: tab-to-spaces-disabled-in-block-scalar-content
category: tab-to-spaces
cursor: 1:0
disables-action: Convert tabs to spaces
disabled-reason: Replacing the tabs would change the value or the comments of the document
---

# Test: A tab at the start of a block scalar's content disables the action

After the indentation of the block scalar the tab is content: with spaces for
it the value would change.

## Test-Document

```yaml
key: |
  	content
```
