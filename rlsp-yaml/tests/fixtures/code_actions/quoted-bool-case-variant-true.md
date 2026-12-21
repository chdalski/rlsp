---
test-name: quoted-bool-case-variant-true
category: quoted-bool
cursor: 0:7
applies-action: Convert quoted
---

# Test: Bool conversion offered for "True", a boolean of YAML 1.2 in title case

## Test-Document

```yaml
flag: "True"
```

## Expected-Document

```yaml
flag: True
```
