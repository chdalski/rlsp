---
test-name: tag-shorthand-and-directives-stay
category: tag
---

# Test: A Shorthand Tag and Its `%TAG` Line Stay

A shorthand tag loads only below the `%TAG` line that declares its handle, so
both stay as written, and so does the `%YAML` line. A document with
directives starts with `---`.

## Test-Document

```yaml
%YAML 1.2
%TAG !e! tag:example.com,2000:app/
---
item: !e!foo "bar"
```

## Expected-Document

```yaml
%YAML 1.2
%TAG !e! tag:example.com,2000:app/
---
item: !e!foo "bar"
```
