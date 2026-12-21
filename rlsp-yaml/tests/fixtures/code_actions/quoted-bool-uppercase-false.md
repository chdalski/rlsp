---
test-name: quoted-bool-uppercase-false
category: quoted-bool
cursor: 0:7
applies-action: Convert quoted
---

# Test: Bool conversion offered for "FALSE", a boolean of YAML 1.2 in upper case

## Test-Document

```yaml
flag: "FALSE"
```

## Expected-Document

```yaml
flag: FALSE
```
