---
test-name: interact-remove-redundant-tags-yaml-version-v1-1
category: interaction
settings:
  format_remove_redundant_tags: true
  yaml_version: "1.1"
---

# Test: format_remove_redundant_tags + yaml_version V1.1 — A Tag a YAML 1.1 Reader Needs Stays

`format_remove_redundant_tags` removes a core schema tag the value has
without it. Under YAML 1.1 the plain `yes` is a boolean and the plain `012` an
octal integer, so their `!!str` stays, while the `!!str` of `web` goes.

## Test-Document

```yaml
enabled: !!str yes
mode: !!str 012
name: !!str web
```

## Expected-Document

```yaml
enabled: !!str yes
mode: !!str 012
name: web
```
