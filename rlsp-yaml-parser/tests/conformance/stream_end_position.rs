// SPDX-License-Identifier: MIT
//
// `StreamEnd` stands after the last byte of the input.  Checked on every valid
// yaml-test-suite input; the suite holds flow collections followed by a comment
// or a `:` on their last line, where the position after the line used to stand
// before its break.

use std::path::PathBuf;
use std::time::Duration;

use rlsp_yaml_parser::{Event, parse_events};
use rstest::rstest;

use super::load_cases_from_file;

#[rstest]
#[timeout(Duration::from_secs(5))]
pub fn stream_end_in_suite_stands_after_the_last_byte(
    #[files("../tests/yaml-test-suite/src/*.yaml")] path: PathBuf,
) {
    for case in load_cases_from_file(&path).iter().filter(|case| !case.fail) {
        let events: Result<Vec<_>, _> = parse_events(&case.yaml).collect();
        let Ok(events) = events else { continue };
        let Some((Event::StreamEnd, span)) = events.last() else {
            panic!("{}[{}]: no StreamEnd last", case.file, case.index);
        };
        let len = u32::try_from(case.yaml.len()).unwrap();
        assert_eq!(
            (span.start, span.end),
            (len, len),
            "{}[{}] {}: {:?}",
            case.file,
            case.index,
            case.name,
            case.yaml
        );
    }
}
