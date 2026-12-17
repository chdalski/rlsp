---
test-name: flow-sequence-quoted-items
category: flow-style
---

# Test: Flow Sequence With Quoted Items

Quoted items keep their quotes in a flow sequence: those that need them (a
string starting with `-`) and those that do not ("python", "http.server").

## Test-Document

```yaml
cmd: ["python", "-m", "http.server"]
```

## Expected-Document

```yaml
cmd: ["python", "-m", "http.server"]
```
