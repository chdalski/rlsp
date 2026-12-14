---
test-name: tab-to-spaces-between-tokens-omits
category: tab-to-spaces
cursor: 0:0
omits-action: tabs to spaces
---

# Test: A tab between tokens gets no action

The action replaces only the tabs in the blanks at the start of the line. A
tab between two tokens stays, so a line whose only tab lies there gets no
action.

## Test-Document

```yaml
items: [a,	b]
```
