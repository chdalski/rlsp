---
test-name: blank-line-between-key-and-value-removed
category: blank-lines
---

# Test: Blank Line Between a Key and Its Value Is Removed

A value that stands below its key after a blank line moves to the line of
the key, and the blank line goes.

## Test-Document

```yaml
a: 1
b:

  2
c: 3
```

## Expected-Document

```yaml
a: 1
b: 2
c: 3
```
