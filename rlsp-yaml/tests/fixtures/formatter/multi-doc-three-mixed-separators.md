---
test-name: multi-doc-three-mixed-separators
category: structure
---

# Test: Three-Document File with Mixed `---` and `...` Separators

A three-document file using a mix of `...` and `---` separators is parsed as
three separate documents. The formatter keeps each marker as written, as
Prettier does: doc1 ends with `...`; doc2 starts after it without `---`, which
YAML 1.2.2 section 9.2 allows; doc3 starts with `---`.

## Test-Document

```yaml
key: value
...
key2: value2
---
key3: value3
```

## Expected-Document

```yaml
key: value
...
key2: value2
---
key3: value3
```
