---
test-name: quoting-single-quote-key-needs-quoting
category: quoting
settings:
  single_quote: true
---

# Test: A Quoted Key Prints In Single Quotes With `single_quote: true`

`single_quote` chooses the kind of quotes for every quoted scalar, keys
included, as Prettier's `singleQuote` does. The key `"123"` needs its quotes
(plain, it is a number) and prints as `'123'`. The plain value stays plain.

## Test-Document

```yaml
"123": value
```

## Expected-Document

```yaml
'123': value
```
