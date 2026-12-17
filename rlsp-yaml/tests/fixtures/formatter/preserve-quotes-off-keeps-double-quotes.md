---
test-name: preserve-quotes-off-keeps-double-quotes
category: quoting
---

# Test: Default Behavior Keeps The Quotes Of A Double-Quoted Scalar

When `preserve_quotes` is `false` (the default), a double-quoted scalar keeps
its quotes, also where the value would read the same without them.

## Test-Document

```yaml
key: "python"
```

## Expected-Document

```yaml
key: "python"
```
