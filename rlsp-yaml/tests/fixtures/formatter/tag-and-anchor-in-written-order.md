---
test-name: tag-and-anchor-in-written-order
category: tag
---

# Test: Tag and Anchor Stay in the Order Written

A node may have its tag before or after its anchor (YAML 1.2.2, section
6.9). Each node keeps the order it was written in.

## Test-Document

```yaml
a: &x !t v
b: !t &y v
c: *y
```

## Expected-Document

```yaml
a: &x !t v
b: !t &y v
c: *y
```
