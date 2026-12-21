---
test-name: quoted-bool-anchor-and-user-tag-omits
category: quoted-bool
cursor: 0:19
omits-action: Convert quoted
---

# Test: No bool conversion offered on a scalar with an anchor and a written tag

## Test-Document

```yaml
enabled: &a !mytag "true"
```
