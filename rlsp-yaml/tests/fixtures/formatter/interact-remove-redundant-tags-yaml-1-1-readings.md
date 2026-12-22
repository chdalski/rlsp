---
test-name: interact-remove-redundant-tags-yaml-1-1-readings
category: interaction
settings:
  format_remove_redundant_tags: true
---

# Test: format_remove_redundant_tags — A Tag One YAML Version Needs Stays

`format_remove_redundant_tags` removes a core schema tag only where YAML 1.2
and YAML 1.1 both read its type and value from the text without it. YAML 1.1
reads the plain `yes` as a boolean, and both versions read the plain `012` as
an integer, so their `!!str` stays in every file, while the `!!str` of `web`
goes. The YAML version of the file changes nothing.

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
