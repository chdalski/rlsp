---
test-name: block-scalar-line-of-spaces-converts
category: block-scalar
cursor: 0:0
applies-action: literal
---

# Test: A value with a line of spaces becomes a block scalar

A line of spaces is content of a block scalar. The value ends without a line
break, so the header is `|-`.

## Test-Document

```yaml
description: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n   "
```

## Expected-Document

```yaml
description: |-
  aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
     
```
