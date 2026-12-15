// SPDX-License-Identifier: MIT

use crate::chars::is_ns_anchor_char;
use crate::pos::Pos;

use super::properties::{PropertyContext, scan_tag, separates_property};

/// True when `trimmed` (content after stripping leading spaces) represents
/// an implicit mapping key: it contains `: `, `:\t`, or ends with `:`.
pub(in crate::event_iter) fn is_implicit_mapping_line(trimmed: &str) -> bool {
    find_value_indicator_offset(trimmed).is_some()
}

/// True when `s` starts with a block sequence indicator: a `-` followed by a
/// space, a tab or the end of `s` ([200] `s-l+block-collection` and [201]
/// `seq-space` read `-` that way; `-x` and `---` are plain scalar text).
///
/// `s` is a line without its indentation, so the `-` is its first byte.  The
/// callers that refuse a `-` on the line of a node property (`&a - b`,
/// `!t - b`, `k: - b`) and the one that finds a sequence entry all ask here.
pub(in crate::event_iter) fn starts_with_block_sequence_indicator(s: &str) -> bool {
    s.strip_prefix('-')
        .is_some_and(|after| after.is_empty() || after.starts_with([' ', '\t']))
}

/// Returns `true` when `s` is a block structure indicator that cannot appear
/// at tab-based indentation: a block sequence entry (`-` followed by
/// whitespace or EOL), an explicit key marker (`?` followed by whitespace or
/// EOL), or an implicit mapping key (contains a `:` value indicator).
///
/// Used to detect tab-as-block-indentation violations (YAML 1.2 §6.1).
pub(in crate::event_iter) fn is_tab_indented_block_indicator(s: &str) -> bool {
    if s.starts_with('-') {
        return starts_with_block_sequence_indicator(s);
    }
    if s.starts_with('?') {
        return starts_with_explicit_key_indicator(s);
    }
    is_implicit_mapping_line(s)
}

/// True when `s` starts with an explicit key indicator: a `?` followed by a
/// space, a tab or the end of `s` ([126] `ns-plain-first` reads `?` that way:
/// `?b` and `??` are plain scalar text).
///
/// `s` is a line without its indentation, so the `?` is its first byte.
pub(in crate::event_iter) fn starts_with_explicit_key_indicator(s: &str) -> bool {
    s.strip_prefix('?')
        .is_some_and(|after| after.is_empty() || after.starts_with([' ', '\t']))
}

/// True when `inline`, the text on the line of a block mapping's `:`, starts a
/// block collection: a block sequence entry (`- b`), an explicit key (`? b`,
/// also after properties), or a node that is the implicit key of a mapping of
/// its own (`b: c`, `"q": c`, `[x] : c`, `*a : c`, `&a b: c`).
///
/// A block collection needs a line break before it ([200] `s-l+block-collection`
/// starts with `s-l-comments`), and a flow node as the value ([197]
/// `s-l+flow-in-block`) is followed by comments only, so [194]
/// `c-l-block-map-implicit-value` rejects all of these on the `:` line.
///
/// A value starts at its first property (`&a b: c` reports at `&`), and the
/// properties belong to the node that follows them, so the explicit key and
/// the first node are looked for after them; a `-` entry after properties
/// (`!t - b`) is not decided here but by the property branches in `step.rs`,
/// which report it with their own message.  The first node is an
/// alias or a flow collection closed on this line, whose next token must then
/// be a value indicator (`[x]: 2`, not `[x]:2`, `[x] y` or `[x]]`: those are
/// errors the flow and alias handlers report), or a plain or quoted scalar
/// with a value indicator after it.
pub fn starts_block_collection(inline: &str) -> bool {
    if starts_with_block_sequence_indicator(inline) {
        return true;
    }
    let node = skip_properties(inline);
    if starts_with_block_sequence_indicator(node) {
        return false;
    }
    if starts_with_explicit_key_indicator(node) {
        return true;
    }
    after_first_node(node).map_or_else(
        || find_value_indicator_offset(node).is_some(),
        starts_with_value_indicator,
    )
}

/// The part of `inline` that follows its leading anchor and tag tokens.
///
/// `&a !!map [x]: v` yields `[x]: v`: the properties belong to the node that
/// starts there, so its first byte says what the node is.
pub(in crate::event_iter) fn skip_properties(inline: &str) -> &str {
    let mut rest = inline.trim_start_matches([' ', '\t']);
    while rest.starts_with(['&', '!']) {
        let token_end = rest.find([' ', '\t']).unwrap_or(rest.len());
        rest = rest[token_end..].trim_start_matches([' ', '\t']);
    }
    rest
}

/// Where the first property that starts `inline` and is not separated from
/// what follows it ends ([`separates_property`] in block context: `&a[x]`,
/// `&a !t"x"`): the byte offset of the first character after it.  `None` when
/// every property is separated.
///
/// A node needs white space between its properties and its content (YAML
/// 1.2.2 [161]).  The anchor and tag scanners end a property at the first
/// character that cannot be part of it, while [`skip_properties`] ends it at
/// white space only: it takes `&a[x]:` for one property, so that
/// [`is_implicit_key_line`] misses the key in `&a[x]: v`.  A caller that must
/// not miss a key rejects a line this function reports, at that character.
///
/// A property the scanners reject (an anchor without a name, an invalid tag)
/// is not reported: the scanner gives its own error.
pub fn glued_property_end(inline: &str) -> Option<usize> {
    let mut rest = inline;
    loop {
        let token_len = if let Some(after_amp) = rest.strip_prefix('&') {
            let name_len: usize = after_amp
                .chars()
                .take_while(|&ch| is_ns_anchor_char(ch))
                .map(char::len_utf8)
                .sum();
            if name_len == 0 {
                return None;
            }
            1 + name_len
        } else {
            let after_bang = rest.strip_prefix('!')?;
            let (_, tag_len) = scan_tag(after_bang, rest, Pos::ORIGIN).ok()?;
            1 + tag_len
        };
        let after_token = rest.get(token_len..).unwrap_or("");
        if !separates_property(after_token, PropertyContext::Block) {
            return Some(inline.len() - after_token.len());
        }
        let after_separation = after_token.trim_start_matches([' ', '\t']);
        if after_separation.is_empty() {
            return None;
        }
        rest = after_separation;
    }
}

/// Like `find_value_indicator_offset`, but skips any leading anchor (`&name`)
/// and/or tag (`!tag`) tokens before checking for a mapping key indicator.
///
/// This handles cases like `&anchor key: value` or `!!str &a key: value`
/// where the actual key content starts after the properties.
pub(in crate::event_iter) fn inline_contains_mapping_key(inline: &str) -> bool {
    if find_value_indicator_offset(inline).is_some() {
        return true;
    }
    // Skip leading anchor/tag tokens and retry
    let mut s = inline;
    loop {
        let trimmed = s.trim_start_matches([' ', '\t']);
        if let Some(after_amp) = trimmed.strip_prefix('&') {
            // skip anchor name (non-space chars)
            let name_end = after_amp.find([' ', '\t']).unwrap_or(after_amp.len());
            s = &after_amp[name_end..];
        } else if trimmed.starts_with('!') {
            // skip tag token (non-space chars)
            let tag_end = trimmed.find([' ', '\t']).unwrap_or(trimmed.len());
            s = &trimmed[tag_end..];
        } else {
            break;
        }
        if find_value_indicator_offset(s.trim_start_matches([' ', '\t'])).is_some() {
            return true;
        }
    }
    false
}

/// True when a block line that starts with a flow collection, alias, anchor or
/// tag is an implicit mapping key (`[x]: v`, `*a : v`, `&a k: v`); false when
/// it is a node (`[x]`, `*a`, `&a w`) or carries only properties (`&a`,
/// `!!str # c`), whose node follows on a later line.
///
/// Where the line is ambiguous it counts as a key: callers use `false` to
/// reject the line, so a key must never be taken for a node.
///
/// `trimmed` has no leading blank: the callers cut the indentation and the
/// separation before the first token off.
pub fn is_implicit_key_line(trimmed: &str) -> bool {
    let rest = skip_properties(trimmed);
    if rest.is_empty() || rest.starts_with('#') {
        return false;
    }
    if !rest.starts_with(['*', '[', '{']) {
        return find_value_indicator_offset(rest).is_some();
    }
    // `None` is a flow collection unclosed on this line: a multi-line value (a
    // multi-line key is an error the flow handler reports).
    after_first_node(rest).is_some_and(|after| !(after.is_empty() || after.starts_with('#')))
}

/// True when `inline` holds a complete alias or flow collection, also after
/// properties, and more content after it on the line that is no comment and
/// no value indicator (`*a b`, `[x] [y]`, `&a [x] y`).  The node is complete
/// there, so the content is an error of its own, which the alias and the flow
/// handler report at that content.
pub fn has_content_after_complete_node(inline: &str) -> bool {
    after_first_node(skip_properties(inline)).is_some_and(|after| {
        !(after.is_empty() || after.starts_with('#') || starts_with_value_indicator(after))
    })
}

/// True when `s` starts with a value indicator: a `:` followed by a space, a
/// tab or the end of `s` (YAML 1.2.2 [c-mapping-value] and [ns-plain-safe]
/// read `:` that way; `:x` is plain scalar text).
///
/// `s` is a line without its indentation, or the rest of a line after a plain
/// scalar's text and the blanks after it, so the `:` is its first byte.  A line
/// holds no line break, so the end of the line is the end of `s`.
pub fn starts_with_value_indicator(s: &str) -> bool {
    s.strip_prefix(':')
        .is_some_and(|after| after.is_empty() || after.starts_with([' ', '\t']))
}

/// The part of `rest` that follows its first node, an alias (`*a`) or a flow
/// collection (`[x]`, `{x: 1}`) closed on this line, without the blanks between
/// them; `None` when `rest` starts with neither or the collection stays open.
fn after_first_node(rest: &str) -> Option<&str> {
    let node_end = match rest.as_bytes().first()? {
        b'*' => rest.find([' ', '\t']).unwrap_or(rest.len()),
        b'[' | b'{' => flow_collection_end(rest)?,
        _ => return None,
    };
    Some(rest[node_end..].trim_start_matches([' ', '\t']))
}

/// Byte offset just past the flow collection that opens `s`, if it closes on
/// this line.  Quoted scalars are skipped; a quote only opens one at the start
/// of a scalar, so `it's` inside a plain scalar does not.
fn flow_collection_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0_usize;
    let mut pos = 0;
    let mut scalar_start = true;
    while let Some(&byte) = bytes.get(pos) {
        match byte {
            b'"' | b'\'' if scalar_start => {
                pos += 1;
                while let Some(&inner) = bytes.get(pos) {
                    pos += 1;
                    if byte == b'"' && inner == b'\\' {
                        pos += 1;
                    } else if inner == byte {
                        if byte == b'\'' && bytes.get(pos) == Some(&b'\'') {
                            pos += 1;
                        } else {
                            break;
                        }
                    }
                }
                scalar_start = false;
                continue;
            }
            b'[' | b'{' => {
                depth += 1;
                scalar_start = true;
            }
            b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(pos + 1);
                }
                scalar_start = false;
            }
            b',' | b':' | b' ' | b'\t' => scalar_start = true,
            _ => scalar_start = false,
        }
        pos += 1;
    }
    None
}

/// Return the byte offset of the `:` value indicator within `trimmed`, or
/// `None` if the line is not a mapping entry.
///
/// The `:` must be followed by a space, tab, newline/CR, or end-of-string to
/// count as a value indicator (YAML 1.2 §7.4).  A `:` immediately followed by
/// a non-space `ns-char` is part of a plain scalar.
///
/// Double-quoted and single-quoted spans are skipped correctly: a `:` inside
/// quotes is not a value indicator.
///
/// Lines that begin with YAML indicator characters that cannot start a plain
/// scalar (e.g. `%`, `@`, `` ` ``, `,`, `[`, `]`, `{`, `}`, `#`, `&`, `*`,
/// `!`, `|`, `>`) are rejected immediately — they are not implicit mapping
/// keys.  Quoted-scalar starts (`"`, `'`) and bare-indicator starts (`?`, `-`,
/// `:`) are handled specially.
pub fn find_value_indicator_offset(trimmed: &str) -> Option<usize> {
    // Reject lines that start with indicator characters that cannot begin a
    // plain scalar (and are thus not valid implicit mapping keys).
    // Also reject lines starting with `\t`: YAML 1.2 §6.1 forbids tabs as
    // indentation, so a line beginning with a tab cannot be a mapping entry.
    if matches!(
        trimmed.as_bytes().first().copied(),
        Some(
            b'\t'
                | b'%'
                | b'@'
                | b'`'
                | b','
                | b'['
                | b']'
                | b'{'
                | b'}'
                | b'#'
                | b'&'
                | b'*'
                | b'!'
                | b'|'
                | b'>'
        )
    ) {
        return None;
    }

    let bytes = trimmed.as_bytes();
    let mut pos = 0;

    // Handle leading double-quoted span at byte 0.
    // Only treat `"` as a quoted-span delimiter when it appears at the very
    // start of the key (pos == 0) — in YAML, `"key": value` has a
    // double-quoted key, but `a"b": value` has a literal `"` inside a plain
    // scalar key, which must not be mistaken for a quoted span.
    if bytes.first().copied() == Some(b'"') {
        pos = 1; // skip opening `"`
        while let Some(&inner) = bytes.get(pos) {
            match inner {
                b'\\' => pos += 2, // skip escape sequence (two bytes)
                b'"' => {
                    pos += 1; // skip closing `"`
                    break;
                }
                _ => pos += 1,
            }
        }
        // After a quoted span, fall through to the memchr scan below.
        // `prev_was_space` context: the closing `"` is not whitespace, so
        // a `#` immediately after is not a comment boundary.
    }
    // Handle leading single-quoted span at byte 0.
    else if bytes.first().copied() == Some(b'\'') {
        pos = 1; // skip opening `'`
        while let Some(&inner) = bytes.get(pos) {
            pos += 1;
            if inner == b'\'' {
                // `''` is an escaped single-quote; a lone `'` ends the span.
                if bytes.get(pos).copied() == Some(b'\'') {
                    pos += 1; // consume the second `'` of the `''` escape
                } else {
                    break; // lone `'` — end of quoted span
                }
            }
        }
        // After a quoted span, fall through to the memchr scan below.
    }

    // Main scan: use memchr2 to jump to the next `:` or `#` candidate.
    // Everything between `pos` and the candidate is safe content that
    // cannot terminate the scan — skip it in bulk.
    //
    // `prev_was_space` tracks whether the byte immediately before `pos` was
    // whitespace; used only when memchr lands on a `#`. We reconstruct it
    // lazily: after a quoted span the preceding byte is `"` or `'`
    // (non-whitespace), so `prev_was_space` starts false.
    let mut prev_was_space = false;

    while pos < bytes.len() {
        let rel = memchr::memchr2(b':', b'#', bytes.get(pos..).unwrap_or_default())?;
        let hit = pos + rel;

        // Scan the bytes between `pos` and `hit` to update `prev_was_space`.
        // All bytes in this range are neither `:` nor `#`, so they are safe
        // content. We only need the *last* byte's whitespace status.
        if rel > 0 {
            // UTF-8 continuation bytes (0x80–0xBF) are never whitespace.
            // hit - 1 is valid: rel > 0 implies hit > pos >= 0, so hit >= 1.
            let last = bytes.get(hit - 1).copied().unwrap_or(0);
            prev_was_space = last == b' ' || last == b'\t';
        }

        let Some(&b) = bytes.get(hit) else { break };
        if b == b'#' {
            // A `#` at position 0 is already rejected by the fast-path above
            // (hit==0 means pos==0 and rel==0, possible only if the string
            // starts with `#` — but those are caught by the indicator-prefix
            // check before we reach here; if somehow hit==0 treat as comment).
            if hit == 0 || prev_was_space {
                return None;
            }
            // `#` not preceded by whitespace: it is part of the content.
            // Continue scanning from the byte after `#`.
            prev_was_space = false;
            pos = hit + 1;
        } else {
            // b == b':'
            match bytes.get(hit + 1).copied() {
                None | Some(b' ' | b'\t' | b'\n' | b'\r') => return Some(hit),
                _ => {
                    // `:` followed by ns-char: not a value indicator; skip.
                    prev_was_space = false;
                    pos = hit + 1;
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{
        after_first_node, find_value_indicator_offset, has_content_after_complete_node,
        inline_contains_mapping_key, is_implicit_key_line, is_implicit_mapping_line,
        is_tab_indented_block_indicator, skip_properties, starts_block_collection,
        starts_with_block_sequence_indicator, starts_with_explicit_key_indicator,
        starts_with_value_indicator,
    };
    use rstest::rstest;

    /// Every line that `is_implicit_mapping_line` accepts must also produce
    /// `Some` from `find_value_indicator_offset`.  This is the contract
    /// enforced by the `unreachable!` at the `consume_mapping_entry` call site —
    /// if the two ever diverge a future change will trigger a runtime panic
    /// under `#[deny(clippy::panic)]`.
    ///
    /// The table covers: trailing colon, colon-space, colon-tab, colon in
    /// quoted spans (must be accepted by peek but offset still returned),
    /// multi-byte characters before the colon, and lines that should not
    /// be accepted.
    #[test]
    fn find_value_indicator_agrees_with_is_implicit_mapping_line() {
        let accepted = [
            "key:",
            "key: value",
            "key:\t",
            "key:  multiple spaces",
            "\"quoted key\": val",
            "'single quoted': val",
            "key with spaces: val",
            "k:",
            "longer-key-with-dashes: v",
            "unicode_\u{00e9}: v",
        ];
        for line in accepted {
            assert!(
                is_implicit_mapping_line(line),
                "expected is_implicit_mapping_line to accept: {line:?}"
            );
            assert!(
                find_value_indicator_offset(line).is_some(),
                "find_value_indicator_offset must return Some for accepted line: {line:?}"
            );
        }

        let rejected = [
            "plain scalar",
            "http://example.com",
            "no colon here",
            "# comment: not a key",
            "",
        ];
        for line in rejected {
            assert!(
                !is_implicit_mapping_line(line),
                "expected is_implicit_mapping_line to reject: {line:?}"
            );
            assert!(
                find_value_indicator_offset(line).is_none(),
                "find_value_indicator_offset must return None for rejected line: {line:?}"
            );
        }
    }

    // Group A: basic acceptance — verify correct byte offset returned
    #[rstest]
    #[case::trailing_colon("key:", 3)]
    #[case::colon_space("key: value", 3)]
    #[case::colon_tab("key:\tv", 3)]
    #[case::single_char_key("k:", 1)]
    #[case::key_with_spaces("key with spaces: v", 15)]
    #[case::dashes_in_key("a-b-c: v", 5)]
    #[case::unicode_before_colon("é: v", 2)] // U+00E9 = 2 UTF-8 bytes
    #[case::colon_at_start_of_value("a: b: c", 1)] // first `:` wins
    fn find_value_indicator_offset_returns_correct_byte_offset(
        #[case] input: &str,
        #[case] expected_offset: usize,
    ) {
        assert_eq!(find_value_indicator_offset(input), Some(expected_offset));
    }

    // Group B: rejection cases — returns None
    #[rstest]
    #[case::plain_scalar("plain scalar")]
    #[case::url("http://example.com")]
    #[case::colon_in_middle_of_word("abc:def")]
    #[case::comment_at_start("# comment: not a key")]
    #[case::comment_after_space("text # comment: x")]
    #[case::empty("")]
    #[case::starts_with_tab("\tkey: v")]
    #[case::starts_with_percent("%TAG")]
    #[case::starts_with_at("@node")]
    #[case::starts_with_backtick("`raw`")]
    #[case::starts_with_comma(",")]
    #[case::starts_with_open_bracket("[a: b]")]
    #[case::starts_with_close_bracket("]")]
    #[case::starts_with_open_brace("{a: b}")]
    #[case::starts_with_close_brace("}")]
    #[case::starts_with_hash_indicator("#")]
    #[case::starts_with_ampersand("&anchor")]
    #[case::starts_with_asterisk("*alias")]
    #[case::starts_with_bang("!tag")]
    #[case::starts_with_pipe("|")]
    #[case::starts_with_gt(">")]
    fn find_value_indicator_offset_rejects(#[case] input: &str) {
        assert!(find_value_indicator_offset(input).is_none());
    }

    // Group C: quoted span handling — colons inside quotes are not indicators
    #[rstest]
    #[case::double_quoted_key_colon_inside("\"ke:y\": val", 6)]
    #[case::single_quoted_key_colon_inside("'ke:y': val", 6)]
    // "ke\"y": val → bytes: " k e \ " y " : SP → colon at byte 7
    #[case::double_quoted_key_escaped_quote("\"ke\\\"y\": val", 7)]
    // 'ke''y': val → bytes: ' k e ' ' y ' : SP → colon at byte 7
    #[case::single_quoted_key_escaped_quote("'ke''y': val", 7)]
    // a"b": val → bytes: a " b " : SP → colon at byte 4 (quote not at pos 0)
    #[case::double_quote_not_at_start("a\"b\": val", 4)]
    fn find_value_indicator_offset_skips_quoted_colons(
        #[case] input: &str,
        #[case] expected_offset: usize,
    ) {
        assert_eq!(find_value_indicator_offset(input), Some(expected_offset));
    }

    // Group D: multi-byte UTF-8 — memchr must advance correctly past non-ASCII
    #[rstest]
    #[case::two_byte_char("é:", 2)] // U+00E9: 2 bytes
    #[case::three_byte_char("中:", 3)] // U+4E2D: 3 bytes
    #[case::four_byte_char("\u{1F600}:", 4)] // U+1F600: 4 bytes
    #[case::mixed_multibyte("é中\u{1F600}:", 9)] // 2+3+4=9 bytes
    fn find_value_indicator_offset_multibyte_utf8(
        #[case] input: &str,
        #[case] expected_offset: usize,
    ) {
        assert_eq!(find_value_indicator_offset(input), Some(expected_offset));
    }

    // Group E: is_implicit_mapping_line agrees extended
    #[test]
    fn is_implicit_mapping_line_agrees_with_find_value_indicator_offset() {
        let accepted = [
            "é:",
            "中:",
            "\u{1F600}:",
            "\"ke:y\": val",
            "'ke:y': val",
            "a\"b\": v", // plain `"` not at pos 0; colon after is indicator
        ];
        for line in accepted {
            assert!(
                is_implicit_mapping_line(line),
                "expected is_implicit_mapping_line to accept: {line:?}"
            );
            assert!(
                find_value_indicator_offset(line).is_some(),
                "find_value_indicator_offset must return Some for: {line:?}"
            );
        }

        let rejected = ["http://example.com", "\tkey: v"];
        for line in rejected {
            assert!(
                !is_implicit_mapping_line(line),
                "expected is_implicit_mapping_line to reject: {line:?}"
            );
            assert!(
                find_value_indicator_offset(line).is_none(),
                "find_value_indicator_offset must return None for: {line:?}"
            );
        }
    }

    // Group G: is_implicit_key_line
    #[rstest]
    #[case::flow_seq_node("[x]", false)]
    #[case::flow_map_node("{x: 1}", false)]
    #[case::flow_seq_node_with_comment("[x] # c", false)]
    #[case::flow_seq_key("[x]: 2", true)]
    #[case::flow_map_key("{x: 1}: 2", true)]
    #[case::flow_key_space_before_colon("[x] : 2", true)]
    #[case::flow_key_with_quoted_bracket("[\"a]\"]: 2", true)]
    #[case::flow_key_with_apostrophe("[it's]: 2", true)]
    #[case::flow_key_nested("[[a], b]: 2", true)]
    #[case::flow_unclosed_is_multiline_node("[a,", false)]
    #[case::flow_then_text_is_ambiguous_key("[x] y", true)]
    #[case::alias_node("*y", false)]
    #[case::alias_with_comment("*y # c", false)]
    #[case::alias_key("*y : 2", true)]
    #[case::alias_then_text_is_ambiguous_key("*y: 2", true)]
    #[case::anchor_plain_node("&x w", false)]
    #[case::anchor_key("&x b: 2", true)]
    #[case::tag_plain_node("!!str w", false)]
    #[case::tag_key("!!str b: 2", true)]
    #[case::anchor_and_tag_key("&x !!str b: 2", true)]
    #[case::anchor_flow_node("&x [a]", false)]
    #[case::anchor_flow_key("&x [a]: 2", true)]
    #[case::anchor_alone_is_standalone("&x", false)]
    #[case::tag_with_comment_is_standalone("!!str # c", false)]
    #[case::anchor_and_tag_alone_is_standalone("&x !!str", false)]
    #[case::flow_key_tab_before_colon("[x]\t: 2", true)]
    #[case::alias_key_tab_before_colon("*y\t: 2", true)]
    #[case::tag_tab_separated_key("!!str\tb: 2", true)]
    #[case::anchor_tab_separated_flow_key("&x\t[a]: 2", true)]
    #[case::anchor_tab_separated_flow_node("&x\t[a]", false)]
    #[case::flow_followed_by_spaces_is_node("[x]   ", false)]
    #[case::alias_followed_by_spaces_is_node("*y   ", false)]
    #[case::alias_name_ends_at_blank_not_at_flow_indicator("*a,b: 1", true)]
    #[case::flow_closed_then_unclosed_flow("[a][b", true)]
    #[case::flow_nested_unclosed_inner("[[a]", false)]
    #[case::flow_stray_closer("]: 2", false)]
    #[case::quoted_key("\"a\": 2", true)]
    #[case::plain_text_is_no_key("text", false)]
    fn is_implicit_key_line_cases(#[case] line: &str, #[case] expected: bool) {
        assert_eq!(is_implicit_key_line(line), expected);
    }

    // Group F: inline_contains_mapping_key with anchors and tags
    #[rstest]
    #[case::no_anchor_plain_key("key: v", true)]
    #[case::anchor_before_key("&a key: v", true)]
    #[case::tag_before_key("!str key: v", true)]
    #[case::anchor_and_tag("&a !str key: v", true)]
    #[case::anchor_no_key("&a plain", false)]
    #[case::no_mapping_at_all("plain scalar", false)]
    fn inline_contains_mapping_key_with_anchors_and_tags(
        #[case] input: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(inline_contains_mapping_key(input), expected);
    }

    #[rstest]
    #[case::no_properties("[x]: v", "[x]: v")]
    #[case::anchor("&a [x]: v", "[x]: v")]
    #[case::tag("!!seq [x]: v", "[x]: v")]
    #[case::anchor_and_tag("&a !!map {x: 1}: v", "{x: 1}: v")]
    #[case::tag_and_anchor("!!map &a {x: 1}: v", "{x: 1}: v")]
    #[case::properties_only("&a !!str", "")]
    #[case::plain_scalar_after_property("&a plain", "plain")]
    #[case::empty("", "")]
    fn skip_properties_returns_the_node_after_its_properties(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(skip_properties(input), expected);
    }

    #[rstest]
    #[case::bare_dash_at_the_end("-", true)]
    #[case::dash_and_space("- b", true)]
    #[case::dash_and_tab("-\tb", true)]
    #[case::dash_and_trailing_space("- ", true)]
    #[case::dash_and_trailing_tab("-\t", true)]
    #[case::dash_then_empty_entry("- :", true)]
    #[case::empty_line("", false)]
    #[case::dash_then_text("-b", false)]
    #[case::document_marker("--- b", false)]
    #[case::two_dashes("-- b", false)]
    #[case::dash_then_hash("-#", false)]
    #[case::dash_after_text("b -", false)]
    #[case::explicit_key_indicator("?", false)]
    #[case::value_indicator(":", false)]
    #[case::indented_dash_is_not_stripped(" - b", false)]
    fn starts_with_block_sequence_indicator_cases(#[case] line: &str, #[case] expected: bool) {
        assert_eq!(starts_with_block_sequence_indicator(line), expected);
    }

    #[rstest]
    #[case::bare_colon_at_the_end(":", true)]
    #[case::colon_and_space(": v", true)]
    #[case::colon_and_tab(":\tv", true)]
    #[case::colon_and_trailing_space(": ", true)]
    #[case::colon_and_trailing_tab(":\t", true)]
    #[case::colon_then_spaced_comment(": # c", true)]
    #[case::colon_then_text(":v", false)]
    #[case::colon_then_dash(":-", false)]
    #[case::colon_then_comma_is_plain_in_block(":,", false)]
    #[case::colon_then_closing_bracket_is_plain_in_block(":]", false)]
    #[case::colon_then_closing_brace_is_plain_in_block(":}", false)]
    #[case::colon_then_comment_without_space(":#c", false)]
    #[case::colon_then_no_break_space(":\u{a0}x", false)]
    #[case::colon_then_next_line_char(":\u{85}x", false)]
    #[case::leading_tab_is_not_stripped("\t: v", false)]
    #[case::two_colons("::", false)]
    #[case::empty_line("", false)]
    #[case::colon_after_text("k:", false)]
    #[case::indented_colon_is_not_stripped(" : v", false)]
    #[case::explicit_key_indicator("? v", false)]
    fn starts_with_value_indicator_cases(#[case] line: &str, #[case] expected: bool) {
        assert_eq!(starts_with_value_indicator(line), expected);
    }

    #[rstest]
    #[case::alias_at_the_end("*a", Some(""))]
    #[case::alias_then_value_indicator("*a : v", Some(": v"))]
    #[case::alias_name_takes_the_adjacent_colon("*a: v", Some("v"))]
    #[case::alias_then_tab("*a\t: v", Some(": v"))]
    #[case::alias_then_comment("*a # c", Some("# c"))]
    #[case::alias_then_text("*a b", Some("b"))]
    #[case::flow_seq_at_the_end("[x]", Some(""))]
    #[case::flow_map_then_value_indicator("{x: 1} : v", Some(": v"))]
    #[case::flow_seq_then_adjacent_colon("[x]: v", Some(": v"))]
    #[case::flow_seq_then_adjacent_text("[x]y", Some("y"))]
    #[case::flow_seq_then_tab("[x]\t: v", Some(": v"))]
    #[case::nested_flow("[[a], {b: c}] : v", Some(": v"))]
    #[case::quoted_bracket_inside_flow("[\"a]\"] : v", Some(": v"))]
    #[case::flow_unclosed("[a,", None)]
    #[case::flow_closes_too_often("[a]]", Some("]"))]
    #[case::plain_scalar("a : v", None)]
    #[case::quoted_scalar("'a' : v", None)]
    #[case::anchor("&a [x]", None)]
    #[case::value_indicator(": v", None)]
    #[case::empty("", None)]
    fn after_first_node_cases(#[case] line: &str, #[case] expected: Option<&str>) {
        assert_eq!(after_first_node(line), expected);
    }

    #[rstest]
    #[case::text_after_an_alias("*a b", true)]
    #[case::flow_sequence_after_a_flow_sequence("[x] [y]", true)]
    #[case::text_after_an_anchored_flow_sequence("&a [x] y", true)]
    #[case::value_indicator_after_a_flow_sequence("[x] : v", false)]
    #[case::comment_after_a_flow_sequence("[x] # c", false)]
    #[case::alias_alone("*a", false)]
    #[case::plain_key("a: b", false)]
    fn has_content_after_complete_node_cases(#[case] line: &str, #[case] expected: bool) {
        assert_eq!(has_content_after_complete_node(line), expected);
    }

    #[rstest]
    #[case::sequence_entry("- b", true)]
    #[case::bare_dash("-", true)]
    #[case::dash_text_with_colon("-x: v", false)]
    #[case::explicit_key("? b", true)]
    #[case::bare_explicit_key("?", true)]
    #[case::question_text("?x", false)]
    #[case::explicit_key_after_a_tab("?\tb", true)]
    #[case::implicit_key("k: v", true)]
    #[case::plain_text("text", false)]
    fn is_tab_indented_block_indicator_cases(#[case] line: &str, #[case] expected: bool) {
        assert_eq!(is_tab_indented_block_indicator(line), expected);
    }

    #[rstest]
    #[case::bare_question_mark_at_the_end("?", true)]
    #[case::question_mark_and_space("? b", true)]
    #[case::question_mark_and_tab("?\tb", true)]
    #[case::question_mark_and_trailing_space("? ", true)]
    #[case::question_mark_then_text("?b", false)]
    #[case::two_question_marks("??", false)]
    #[case::question_mark_then_hash("?#c", false)]
    #[case::empty_line("", false)]
    #[case::question_mark_after_text("b ?", false)]
    #[case::indented_question_mark_is_not_stripped(" ? b", false)]
    #[case::sequence_indicator("- b", false)]
    fn starts_with_explicit_key_indicator_cases(#[case] line: &str, #[case] expected: bool) {
        assert_eq!(starts_with_explicit_key_indicator(line), expected);
    }

    #[rstest]
    // A sequence entry.
    #[case::sequence_entry("- b", true)]
    #[case::bare_dash("-", true)]
    #[case::dash_and_tab("-\tb", true)]
    #[case::dash_and_trailing_space("- ", true)]
    // An explicit key, also after properties.
    #[case::explicit_key("? b", true)]
    #[case::bare_explicit_key("?", true)]
    #[case::explicit_key_and_trailing_space("? ", true)]
    #[case::explicit_key_and_tab("?\tb", true)]
    #[case::anchored_explicit_key("&x ? v", true)]
    #[case::tagged_explicit_key("!t ? b", true)]
    #[case::anchored_bare_explicit_key("&x ?", true)]
    // A flow collection or an alias that is the key of a mapping of its own.
    #[case::flow_sequence_key_after_a_space("[x] : 2", true)]
    #[case::flow_sequence_key_after_a_tab("[x]\t: 2", true)]
    #[case::flow_sequence_key_without_a_space("[x]: 2", true)]
    #[case::flow_sequence_key_with_a_bare_colon("[x]:", true)]
    #[case::flow_mapping_key("{b: c}: d", true)]
    #[case::alias_key("*b : c", true)]
    #[case::alias_key_without_a_value("*z :", true)]
    #[case::alias_key_after_a_tab("*z\t: c", true)]
    #[case::nested_flow_key("[[x]] : 2", true)]
    #[case::flow_key_and_a_comment("[x] : 2 # c", true)]
    #[case::flow_key_with_a_second_colon("[x]: 2: 3", true)]
    #[case::flow_key_with_a_quoted_bracket("[\"]\"]: 2", true)]
    #[case::flow_key_with_an_apostrophe("[it's] : 2", true)]
    #[case::flow_key_with_a_quoted_bracket_after_an_apostrophe_start("['a]'] : 2", true)]
    #[case::flow_key_with_multibyte_text("[\u{e9}] : 2", true)]
    // Properties before the key.
    #[case::anchored_flow_key("&x [q]: v", true)]
    #[case::tagged_flow_key("!t [q]: v", true)]
    #[case::anchor_and_tag_before_a_flow_key("&x !t [q]: v", true)]
    #[case::tag_and_anchor_before_a_flow_key("!t &x [q]: v", true)]
    #[case::anchored_plain_key("&x q: v", true)]
    #[case::tagged_plain_key("!t q: v", true)]
    #[case::anchored_quoted_key("&x \"q\": v", true)]
    #[case::anchor_and_a_tab_before_a_flow_key("&x\t[q]: v", true)]
    // A plain or quoted scalar that is the key of a mapping of its own.
    #[case::plain_key("b: c", true)]
    #[case::plain_key_without_a_value("b:", true)]
    #[case::double_quoted_key("\"q\" : v", true)]
    #[case::single_quoted_key("'q': v", true)]
    #[case::single_quoted_key_with_an_escaped_quote("'it''s' : v", true)]
    #[case::multibyte_double_quoted_key("\"\u{e9}\" : v", true)]
    // A node that is a value.
    #[case::flow_sequence("[x]", false)]
    #[case::flow_mapping("{b: c}", false)]
    #[case::double_quoted("\"q\"", false)]
    #[case::single_quoted("'q'", false)]
    #[case::alias("*z", false)]
    #[case::plain("plain text", false)]
    #[case::flow_sequence_with_a_pair("[x: 1]", false)]
    #[case::flow_sequence_with_items("[x, y]", false)]
    #[case::double_quoted_with_a_colon("\"q: v\"", false)]
    #[case::single_quoted_with_a_colon("'q: v'", false)]
    #[case::url("http://h:80", false)]
    // A comment after the first node.
    #[case::flow_sequence_and_a_comment("[x] # c", false)]
    #[case::flow_sequence_and_spaces("[x]  ", false)]
    #[case::flow_sequence_and_a_tab_comment("[x]\t# c", false)]
    #[case::alias_and_a_comment("*z # c", false)]
    #[case::flow_sequence_and_a_comment_with_a_colon("[x] #: 2", false)]
    #[case::double_quoted_and_a_comment_with_a_colon("\"q\" # c: d", false)]
    #[case::plain_and_a_comment_with_a_colon("plain # c: d", false)]
    // The text after the first node is no value indicator.
    #[case::alias_name_takes_the_colon("*z:", false)]
    #[case::alias_name_takes_the_colon_and_a_value("*z: c", false)]
    #[case::flow_sequence_and_a_glued_colon("[x]:2", false)]
    #[case::quoted_and_a_glued_colon("\"q\":v", false)]
    #[case::plain_and_a_glued_colon("plain:x", false)]
    #[case::flow_sequence_and_a_bracket("[x]]", false)]
    #[case::flow_sequence_and_text("[x] y", false)]
    #[case::alias_and_text("*z x", false)]
    #[case::two_flow_sequences("[x] [y]", false)]
    #[case::quoted_and_text("\"q\" x", false)]
    // A flow collection not closed on this line is a multi-line value.
    #[case::unclosed_flow_sequence("[x", false)]
    #[case::unclosed_flow_mapping("{b: c", false)]
    #[case::unclosed_flow_sequence_after_a_comma("[x,", false)]
    #[case::unclosed_flow_sequence_holding_a_colon("[x : 1", false)]
    #[case::unclosed_nested_flow_sequence("[[x]", false)]
    #[case::stray_closing_bracket("]", false)]
    #[case::stray_closing_brace("}", false)]
    #[case::two_stray_closing_brackets("]]", false)]
    // Properties alone, or followed by a `-` entry, are left to the property branches.
    #[case::anchor_alone("&x", false)]
    #[case::tag_alone("!t", false)]
    #[case::anchor_and_tag_alone("&x !t", false)]
    #[case::anchor_and_a_comment("&x # c", false)]
    #[case::anchor_and_a_trailing_tab("&x\t", false)]
    #[case::anchored_sequence_entry("&x - b", false)]
    #[case::tagged_sequence_entry("!t - b", false)]
    #[case::tagged_bare_dash("!t -", false)]
    #[case::tagged_empty_entry("!t - :", false)]
    // `?` and `-` that are text.
    #[case::question_mark_text("?b", false)]
    #[case::two_question_marks("??", false)]
    #[case::question_mark_and_a_hash("?#c", false)]
    #[case::dash_text("-b", false)]
    #[case::dash_and_a_hash("-#", false)]
    #[case::two_dashes("-- b", false)]
    #[case::anchored_question_mark_text("&x ?b", false)]
    #[case::empty("", false)]
    fn starts_block_collection_cases(#[case] inline: &str, #[case] expected: bool) {
        assert_eq!(starts_block_collection(inline), expected, "{inline:?}");
    }

    // Long lines: the scan is linear and does not stop early on the wrong
    // side of the line.
    #[test]
    fn starts_block_collection_reads_a_long_flow_key() {
        let key = format!("[{}x] : 2", "x, ".repeat(10_000));
        assert!(starts_block_collection(&key));
    }

    #[test]
    fn starts_block_collection_reads_a_long_unclosed_flow_sequence_as_a_value() {
        assert!(!starts_block_collection(&"[x, ".repeat(10_000)));
    }

    #[test]
    fn starts_block_collection_reads_many_properties() {
        assert!(starts_block_collection(&format!(
            "{}q: v",
            "&x ".repeat(10_000)
        )));
        assert!(!starts_block_collection(&"!t ".repeat(10_000)));
    }
}
