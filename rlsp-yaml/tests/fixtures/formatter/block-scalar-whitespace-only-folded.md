---
test-name: block-scalar-whitespace-only-folded
category: block-scalar
idempotent: true
---

# Test: A Double-Quoted Value Of A Space And A Line Break Stays As Written

The value is a line that holds one space. Written in double quotes it stays in
double quotes: the formatter does not turn a quoted scalar into a block scalar,
and formatting the output again changes nothing.

## Test-Document

```yaml
key: " \n"
```
