---
test-name: quoting-trailing-space-preserved
category: quoting
---

# Test: Single-Quoted Scalar with Trailing Space Preserves Quoting

A single-quoted scalar whose value ends with a space must remain quoted after
formatting. Plain scalars have trailing whitespace stripped on re-parse, so
emitting unquoted would drop the trailing space and break idempotency.

The quotes are of the kind the formatter prefers: double quotes.

## Test-Document

```yaml
---
'value with trailing space '
```

## Expected-Document

```yaml
---
"value with trailing space "
```
