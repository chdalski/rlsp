---
test-name: single-quote-option
category: quoting
settings:
  single_quote: true
---

# Test: Single Quote Option

When `single_quote: true`, a quoted string whose text allows both kinds of
quotes prints in single quotes. A plain scalar stays plain.

## Test-Document

```yaml
key: "hello"
name: plain
```

## Expected-Document

```yaml
key: 'hello'
name: plain
```
