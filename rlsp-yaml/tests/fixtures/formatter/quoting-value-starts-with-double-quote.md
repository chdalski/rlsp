---
test-name: quoting-value-starts-with-double-quote
category: quoting
---

# Test: Scalar Value Starting with Double Quote Stays Quoted

A scalar whose value starts with a double quote character (`"`) must remain in
a quoted form: as a plain scalar it would look like the start of a double-quoted
string to a parser. Its text holds `\"` and no other escape, so it prints in
single quotes, where the `"` needs no escape, as Prettier prints it.

## Test-Document

```yaml
"\"value starting with double quote"
```

## Expected-Document

```yaml
'"value starting with double quote'
```
