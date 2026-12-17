---
test-name: quoting-double-quoted-embedded-quote-stays-quoted
category: quoting
---

# Test: Double-Quoted Scalar With Escaped Double Quotes Prints In Single Quotes

A double-quoted scalar whose text holds `\"` and no other escape prints in
single quotes, where the `"` needs no escape. Prettier prints it the same way.
The value starts with a `"`, so it cannot be a plain scalar.

## Test-Document

```yaml
key: "\"hello\""
```

## Expected-Document

```yaml
key: '"hello"'
```
