---
test-name: explicit-key-null-value-prints-key-alone
category: explicit-key
---

# Test: Explicit Key with Null Value Prints `? key` Alone

When the key requires explicit form (e.g. a literal block scalar) and the value
is null/empty, the entry prints as `? key` alone, with no `:` line, as Prettier
prints it: YAML 1.2.2 section 8.2.2 lets an explicit entry leave out its value,
which is then null.

## Test-Document

```yaml
? |
  lit key
:
```

## Expected-Document

```yaml
? |
  lit key
```
