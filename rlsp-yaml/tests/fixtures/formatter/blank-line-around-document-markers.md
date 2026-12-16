---
test-name: blank-line-around-document-markers
category: blank-lines
---

# Test: Blank Lines Around Document Markers

A blank line above a `---` or `...` stays, also where Prettier removes it:
below a document of one entry, and above the `...` that ends the file. A blank
line below a `---` is removed, as Prettier removes it.

## Test-Document

```yaml
a: 1

b: 2

---

c: 3

---

d: 4

...
```

## Expected-Document

```yaml
a: 1

b: 2

---
c: 3

---
d: 4

...
```
