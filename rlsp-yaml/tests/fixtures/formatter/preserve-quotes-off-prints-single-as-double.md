---
test-name: preserve-quotes-off-prints-single-as-double
category: quoting
---

# Test: Default Behavior Prints A Single-Quoted Scalar In Double Quotes

When `preserve_quotes` is `false` (the default), a quoted scalar keeps quotes,
and their kind is the one the formatter prefers: double quotes, unless
`single_quote` is set.

## Test-Document

```yaml
key: 'python'
```

## Expected-Document

```yaml
key: "python"
```
