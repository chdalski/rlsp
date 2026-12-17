---
test-name: quoting-single-quote-key-not-quoted
category: quoting
settings:
  single_quote: true
---

# Test: `single_quote: true` Does Not Quote Plain-Safe Keys

When `single_quote: true` is set, a plain mapping key and a plain value stay
plain. The `single_quote` option chooses the kind of quotes for quoted scalars
only.

## Test-Document

```yaml
key: hello
```

## Expected-Document

```yaml
key: hello
```
