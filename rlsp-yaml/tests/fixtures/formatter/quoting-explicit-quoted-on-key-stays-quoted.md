---
test-name: quoting-explicit-quoted-on-key-stays-quoted
category: quoting
---

# Test: Explicitly Quoted `"on"` Key Stays Quoted

A double-quoted key keeps its quotes, as every quoted string does without
`format_remove_unneeded_quotes`, in a file of either YAML version. For `"on"`
the quotes also say something: YAML 1.1 reads the plain word as a boolean.

Ref: https://yaml.org/type/bool.html

## Test-Document

```yaml
"on": push
```

## Expected-Document

```yaml
"on": push
```
