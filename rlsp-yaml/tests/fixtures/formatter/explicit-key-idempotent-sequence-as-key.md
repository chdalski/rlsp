---
test-name: explicit-key-idempotent-sequence-as-key
category: explicit-key
idempotent: true
---

# Test: Block Sequence Key Formatting Is Idempotent

Formatting a block sequence key twice gives the same result. The block
sequence value starts on the `:` line, as Prettier prints it.

## Test-Document

```yaml
? - a
  - b
: - c
  - d
```
