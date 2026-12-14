---
test-name: tab-to-spaces-converts
category: tab-to-spaces
cursor: 0:0
applies-action: tabs to spaces
---

# Test: Convert the tab at the start of a line to spaces

The tab in the indentation keeps the document from loading. The action
replaces it with two spaces and leaves the rest of the line as it is.

## Test-Document

```yaml
	key: value
```

## Expected-Document

```yaml
  key: value
```
