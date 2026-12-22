---
test-name: quoting-yes-stays-quoted
category: quoting
---

# Test: Quoted `yes` Value Stays Quoted

Without `format_remove_unneeded_quotes` every quoted string keeps its quotes,
in a file of either YAML version. For `"yes"` the quotes also say something:
YAML 1.1 reads the plain word as a boolean.

Ref: https://yaml.org/type/bool.html

## Test-Document

```yaml
value: "yes"
```

## Expected-Document

```yaml
value: "yes"
```
