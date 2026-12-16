---
test-name: blank-line-below-key-removed
category: blank-lines
---

# Test: Blank Line Between a Key and Its Content Is Removed

A blank line between a key and the collection below it separates nothing.
It is removed, as Prettier removes it; the blank line between two entries
stays.

## Test-Document

```yaml
g:

  h: 1

  i: 2
k:

  - a

  - b
```

## Expected-Document

```yaml
g:
  h: 1

  i: 2
k:
  - a

  - b
```
