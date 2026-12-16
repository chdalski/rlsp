// SPDX-License-Identifier: MIT
//
// Reads a fenced section of a formatter fixture file
// (`tests/fixtures/formatter/*.md`), for the test crates that read those files.
// Imported via `mod fixture_sections;`.

/// Extract the YAML content from a fenced code block under a given `## Section` heading.
///
/// Returns `Err` with a clear message when the section or fenced block is not found.
pub fn extract_section(body: &str, section: &str, path_str: &str) -> Result<String, String> {
    // Find the section heading.
    let heading = format!("## {section}");
    let section_start = body
        .find(&heading)
        .ok_or_else(|| format!("missing '## {section}' section (required for {path_str})"))?;

    let after_heading = &body[section_start + heading.len()..];

    // Find the opening fence.
    let fence_open = after_heading.find("```").ok_or_else(|| {
        format!("missing opening '```' fence in '## {section}' section ({path_str})")
    })?;

    let after_fence = &after_heading[fence_open + 3..];

    // Skip an optional language tag on the same line as the fence (e.g., "yaml\n").
    let content_start = after_fence
        .find('\n')
        .ok_or_else(|| format!("no newline after opening fence in '## {section}' ({path_str})"))?;
    let content = &after_fence[content_start + 1..];

    // Find the closing fence.
    let fence_close = content.find("```").ok_or_else(|| {
        format!("missing closing '```' fence in '## {section}' section ({path_str})")
    })?;

    Ok(content[..fence_close].to_string())
}
