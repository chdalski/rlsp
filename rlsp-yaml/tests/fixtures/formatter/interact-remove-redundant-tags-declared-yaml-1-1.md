---
test-name: interact-remove-redundant-tags-declared-yaml-1-1
category: interaction
settings:
  format_remove_redundant_tags: true
  format_remove_unneeded_quotes: true
---

# Test: format_remove_redundant_tags + a Document That Declares YAML 1.1

A document that starts with `%YAML 1.1` is read as YAML 1.1 whatever
`yaml_version` says: the `!!str` of `yes` stays, and so do the quotes of
`"on"` under `format_remove_unneeded_quotes`.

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
