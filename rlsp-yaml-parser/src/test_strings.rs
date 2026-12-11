// SPDX-License-Identifier: MIT

//! Short strings over one character of every class the plain scalar scanner
//! tells apart, for tests that check all of them.

/// One character of every class the scanner tells apart.
pub const ALPHABET: [char; 21] = [
    'a',
    ' ',
    '\t',
    ':',
    '#',
    '-',
    '?',
    '"',
    '\'',
    '&',
    '\u{E9}',    // two bytes
    '\u{65E5}',  // three bytes
    '\u{1F600}', // four bytes
    '\u{1}',     // C0 control
    '\u{80}',    // C1 control
    '\u{7F}',    // DEL
    '\u{85}',    // NEL
    '\u{A0}',
    '\u{FEFF}', // BOM
    '\u{2028}',
    '\u{FFFE}',
];

/// Every string of at most four characters of [`ALPHABET`].
pub fn short_strings() -> impl Iterator<Item = String> {
    (0..=4u32).flat_map(|len| {
        (0..ALPHABET.len().pow(len)).map(move |number| {
            (0..len)
                .scan(number, |rest, _| {
                    let ch = ALPHABET[*rest % ALPHABET.len()];
                    *rest /= ALPHABET.len();
                    Some(ch)
                })
                .collect()
        })
    })
}
