---
test-name: interact-preserve-quotes-yaml-version-v1-1
category: quoting
settings:
  preserve_quotes: true
  yaml_version: "1.1"
---

# Test: preserve_quotes With YAML 1.1 Reserved Keywords

Under YAML 1.1, `yes` and `no` read as booleans without quotes, so they need
theirs. With `preserve_quotes: true` they also keep the kind they were written
with: single quotes stay single.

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
