---
test-name: quoting-single-quoted-greeting-stripped
category: quoting
settings:
  format_remove_unneeded_quotes: true
---

# Test: Single-Quoted Greeting Value Stripped to Plain

The word "hello" has no special meaning in YAML and does not need quoting.
The formatter strips the single quotes.

The fixture sets `format_remove_unneeded_quotes`; without it every quoted
scalar keeps its quotes.

## Test-Document

```yaml
greeting: 'hello'
```

## Expected-Document

```yaml
greeting: hello
```
