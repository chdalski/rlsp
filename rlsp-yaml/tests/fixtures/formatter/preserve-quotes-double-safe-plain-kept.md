---
test-name: preserve-quotes-double-safe-plain-kept
category: quoting
settings:
  preserve_quotes: true
---

# Test: Double-Quoted Safe-Plain Scalar Is Kept Quoted

With `preserve_quotes: true`, a double-quoted scalar whose value would also read
as a plain scalar stays double-quoted. The default options print the same; the
fixture pins that the setting changes nothing here.

## Test-Document

```yaml
key: "python"
```

## Expected-Document

```yaml
key: "python"
```
