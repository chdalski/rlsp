---
test-name: tab-to-spaces-keeps-tabs-after-the-indentation
category: tab-to-spaces
cursor: 1:0
applies-action: tabs to spaces
---

# Test: Only the tabs in the blanks at the start of the line are replaced

The tab between the key and its value, the tab in the quoted scalar and the
tab in the comment stay.

## Test-Document

```yaml
key:
	inner:	"a	b" #	note
```

## Expected-Document

```yaml
key:
  inner:	"a	b" #	note
```
