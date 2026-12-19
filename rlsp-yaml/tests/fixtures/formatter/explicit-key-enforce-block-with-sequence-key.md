---
test-name: explicit-key-enforce-block-with-sequence-key
category: explicit-key
settings:
  format_enforce_block_style: true
---

# Test: `enforce_block_style` Prints a Key That Holds an Explicit Entry in Block Form

When `format_enforce_block_style: true` and the key is a mapping with a flow
sequence key (`[a]: x`), the key prints in block form after the outer `? `.
Its own key `[a]` was written in flow style and stays flow, and like every
flow collection key that fits on its line it prints without `? `, as Prettier
prints it. The outer entry has no value, so it prints as `? key` alone, with no
`:` line, as Prettier prints it. The output loads as the same structure and is stable on every
format.

The parser produces: outer-mapping{key=inner-mapping{key=[a], value=x}, value=""}.

## Test-Document

```yaml
? [a]: x
```

## Expected-Document

```yaml
? [a]: x
```
