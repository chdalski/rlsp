---
test-name: interact-preserve-quotes-yaml-1-1-boolean
category: quoting
settings:
  preserve_quotes: true
---

# Test: preserve_quotes With YAML 1.1 Boolean Words

Without `format_remove_unneeded_quotes` every quoted string keeps its quotes,
in a file of either YAML version. With `preserve_quotes: true` the words `yes`
and `no` also keep the kind of quotes they were written with: single quotes
stay single.

## Test-Document

```yaml
flag: 'yes'
other: 'no'
```

## Expected-Document

```yaml
flag: 'yes'
other: 'no'
```
