---
test-name: quoted-bool-user-tag-omits
category: quoted-bool
cursor: 0:16
omits-action: Convert quoted
---

# Test: No bool conversion offered on a scalar with a written tag: the tag fixes its type

## Test-Document

```yaml
enabled: !mytag "true"
```
