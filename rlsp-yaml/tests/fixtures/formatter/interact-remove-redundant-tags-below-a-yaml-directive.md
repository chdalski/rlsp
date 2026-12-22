---
test-name: interact-remove-redundant-tags-below-a-yaml-directive
category: interaction
settings:
  format_remove_redundant_tags: true
  format_remove_unneeded_quotes: true
---

# Test: format_remove_redundant_tags + format_remove_unneeded_quotes Below a `%YAML` Directive

A `%YAML` directive decides what the document is read as, not what the
formatter removes: below it, as in every file, the `!!str` of `yes` and the
quotes of `"on"` stay, because YAML 1.1 reads the plain words as booleans,
and the `!!str` of `web` goes.

## Test-Document

```yaml
%YAML 1.1
---
enabled: !!str yes
switch: "on"
name: !!str web
```

## Expected-Document

```yaml
%YAML 1.1
---
enabled: !!str yes
switch: "on"
name: web
```
