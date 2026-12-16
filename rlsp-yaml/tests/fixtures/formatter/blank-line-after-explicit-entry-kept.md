---
test-name: blank-line-after-explicit-entry-kept
category: blank-lines
---

# Test: Blank Lines After an Explicit Entry Are Kept

The explicit entry prints as `a: 1`. The blank lines of the entries after
it stay: they follow the positions of the entries, not the text of the lines.

## Test-Document

```yaml
? a
: 1

b: 1

c: 2
```

## Expected-Document

```yaml
a: 1

b: 1

c: 2
```
