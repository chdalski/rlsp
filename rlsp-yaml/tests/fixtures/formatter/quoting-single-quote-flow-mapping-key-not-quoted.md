---
test-name: quoting-single-quote-flow-mapping-key-not-quoted
category: quoting
settings:
  single_quote: true
---

# Test: `single_quote: true` Does Not Quote Flow-Mapping Keys

When `single_quote: true` is set, plain keys and plain values in flow-style
mappings stay plain. The `single_quote` option chooses the kind of quotes for
quoted scalars only.

## Test-Document

```yaml
{key: value}
```

## Expected-Document

```yaml
{ key: value }
```
