---
test-name: comment-directive-line-moves-above-directives
category: comments
---

# Test: Comment on a Directive Line Moves Above the Directives

The `%YAML` line stays, and the comment at its end moves to a line of its own
above it: the parser keeps the directives as data without their lines, so a
comment has no place among them.

## Test-Document

```yaml
%YAML 1.2 # c
---
a: 1
```

## Expected-Document

```yaml
# c
%YAML 1.2
---
a: 1
```
