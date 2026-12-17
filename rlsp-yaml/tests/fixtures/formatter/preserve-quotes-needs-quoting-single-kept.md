---
test-name: preserve-quotes-needs-quoting-single-kept
category: quoting
settings:
  preserve_quotes: true
---

# Test: Needs-Quoting Single-Quoted Scalar Stays Single-Quoted

A single-quoted scalar whose value needs quotes (here: `-m` starts with a dash)
stays single-quoted.

## Test-Document

```yaml
key: '-m'
```

## Expected-Document

```yaml
key: '-m'
```
