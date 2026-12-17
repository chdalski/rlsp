---
test-name: interact-preserve-quotes-single-quote
category: quoting
settings:
  preserve_quotes: true
  single_quote: true
---

# Test: preserve_quotes and single_quote Interaction

`single_quote` chooses the kind of quotes where the formatter has a choice, and
`preserve_quotes` leaves it none: every quoted scalar keeps the kind it was
written with. So `"double"` stays double, `'single'` stays single, and `plain`
stays plain.

## Test-Document

```yaml
a: "double"
b: 'single'
c: plain
```

## Expected-Document

```yaml
a: "double"
b: 'single'
c: plain
```
