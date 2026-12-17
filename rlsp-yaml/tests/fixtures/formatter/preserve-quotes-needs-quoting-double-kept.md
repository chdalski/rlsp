---
test-name: preserve-quotes-needs-quoting-double-kept
category: quoting
settings:
  preserve_quotes: true
---

# Test: Needs-Quoting Double-Quoted Scalar Stays Double-Quoted

A double-quoted scalar whose value would read as another type without quotes
(here: `5000` would be a number) stays double-quoted.

## Test-Document

```yaml
key: "5000"
```

## Expected-Document

```yaml
key: "5000"
```
