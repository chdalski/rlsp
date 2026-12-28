// SPDX-License-Identifier: MIT
//! One version diagnostic per scalar.
//!
//! A scalar that YAML 1.1 and YAML 1.2 read differently can get a hint from
//! the hint validator and an explained error or a warning from schema
//! validation.  The schema's diagnostic says more than the hint, so the
//! weaker ones are dropped beside it (rule 5 of "The Type of a Scalar",
//! `rlsp-yaml/AGENTS.md`).

use std::collections::BTreeSet;

use tower_lsp::lsp_types::{Diagnostic, NumberOrString, Position};

/// What a version diagnostic is, the strongest first.
#[derive(Clone, Copy)]
enum Kind {
    ExplainedError,
    SchemaWarning,
    Hint,
}

/// The kind of `diagnostic`, by its exact code; `None` for every diagnostic
/// that is no version diagnostic.
fn kind(diagnostic: &Diagnostic) -> Option<Kind> {
    let Some(NumberOrString::String(code)) = &diagnostic.code else {
        return None;
    };
    match code.as_str() {
        "schemaUnquotedString" | "schemaYaml11BooleanType" | "schemaYaml11NumberType" => {
            Some(Kind::ExplainedError)
        }
        "schemaYaml11Boolean" => Some(Kind::SchemaWarning),
        "yaml11Boolean" | "yaml11Octal" | "yaml11Number" => Some(Kind::Hint),
        _ => None,
    }
}

/// Where a diagnostic stands: two diagnostics are about the same scalar when
/// they start and end at the same place.
const fn place(diagnostic: &Diagnostic) -> (Position, Position) {
    (diagnostic.range.start, diagnostic.range.end)
}

/// Keep, for each scalar, the strongest version diagnostic it has.
///
/// The explained error goes before the schema warning, the schema warning
/// before the hint, and the schema warning stands once; schema validation
/// already reports an explained error once for a scalar.  Every other
/// diagnostic stays, and the order of those that stay does not change.
///
/// Call it with the diagnostics that are reported: one that a comment
/// suppressed must not drop another.
pub fn keep_the_strongest_per_scalar(diagnostics: &mut Vec<Diagnostic>) {
    let places_of = |wanted: fn(Kind) -> bool| -> BTreeSet<(Position, Position)> {
        diagnostics
            .iter()
            .filter(|d| kind(d).is_some_and(wanted))
            .map(place)
            .collect()
    };
    let errors = places_of(|kind| matches!(kind, Kind::ExplainedError));
    let warnings = places_of(|kind| matches!(kind, Kind::SchemaWarning));
    if errors.is_empty() && warnings.is_empty() {
        return;
    }

    let mut warned = BTreeSet::new();
    diagnostics.retain(|diagnostic| {
        let place = place(diagnostic);
        match kind(diagnostic) {
            Some(Kind::Hint) => !errors.contains(&place) && !warnings.contains(&place),
            Some(Kind::SchemaWarning) => !errors.contains(&place) && warned.insert(place),
            Some(Kind::ExplainedError) | None => true,
        }
    });
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::Range;

    use super::*;

    const ERROR: &str = "schemaYaml11BooleanType";
    const WARNING: &str = "schemaYaml11Boolean";
    const HINT: &str = "yaml11Boolean";

    fn at(line: u32, start: u32, end: u32) -> Range {
        Range::new(Position::new(line, start), Position::new(line, end))
    }

    fn diagnostic(code: Option<NumberOrString>, range: Range) -> Diagnostic {
        Diagnostic {
            range,
            code,
            ..Diagnostic::default()
        }
    }

    fn coded(code: &str, range: Range) -> Diagnostic {
        diagnostic(Some(NumberOrString::String(code.to_string())), range)
    }

    /// The codes that stay of `codes`, each given as `(code, range)`.
    fn kept(given: &[(&str, Range)]) -> Vec<String> {
        let mut diagnostics: Vec<Diagnostic> = given
            .iter()
            .map(|(code, range)| coded(code, *range))
            .collect();
        keep_the_strongest_per_scalar(&mut diagnostics);
        diagnostics
            .iter()
            .map(|d| match &d.code {
                Some(NumberOrString::String(code)) => code.clone(),
                _ => String::new(),
            })
            .collect()
    }

    #[rstest]
    #[case::error_warning_hint([ERROR, WARNING, HINT])]
    #[case::error_hint_warning([ERROR, HINT, WARNING])]
    #[case::warning_error_hint([WARNING, ERROR, HINT])]
    #[case::warning_hint_error([WARNING, HINT, ERROR])]
    #[case::hint_error_warning([HINT, ERROR, WARNING])]
    #[case::hint_warning_error([HINT, WARNING, ERROR])]
    fn of_an_error_a_warning_and_a_hint_on_one_scalar_the_error_stays(#[case] order: [&str; 3]) {
        let scalar = at(0, 3, 6);

        let found = kept(&order.map(|code| (code, scalar)));

        assert_eq!(found, [ERROR]);
    }

    #[rstest]
    #[case::unquoted_string_before_the_octal_hint("schemaUnquotedString", "yaml11Octal")]
    #[case::unquoted_string_before_the_number_hint("schemaUnquotedString", "yaml11Number")]
    #[case::boolean_type_before_the_boolean_hint("schemaYaml11BooleanType", "yaml11Boolean")]
    #[case::number_type_before_the_number_hint("schemaYaml11NumberType", "yaml11Number")]
    #[case::the_warning_before_the_boolean_hint("schemaYaml11Boolean", "yaml11Boolean")]
    #[case::unquoted_string_before_the_warning("schemaUnquotedString", "schemaYaml11Boolean")]
    #[case::boolean_type_before_the_warning("schemaYaml11BooleanType", "schemaYaml11Boolean")]
    #[case::number_type_before_the_warning("schemaYaml11NumberType", "schemaYaml11Boolean")]
    fn the_stronger_of_two_on_one_scalar_stays(#[case] stronger: &str, #[case] weaker: &str) {
        let scalar = at(2, 0, 4);

        assert_eq!(kept(&[(weaker, scalar), (stronger, scalar)]), [stronger]);
    }

    #[test]
    fn a_scalar_keeps_the_first_of_its_schema_warnings() {
        let scalar = at(0, 3, 6);
        let mut diagnostics = vec![coded(WARNING, scalar), coded(WARNING, scalar)];
        diagnostics[0].message = "first".to_string();
        diagnostics[1].message = "second".to_string();

        keep_the_strongest_per_scalar(&mut diagnostics);

        let messages: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(messages, ["first"]);
    }

    #[rstest]
    #[case::the_same_start_and_another_end(at(0, 3, 6), at(0, 3, 7))]
    #[case::the_same_end_and_another_start(at(0, 3, 6), at(0, 2, 6))]
    #[case::the_same_columns_on_another_line(at(0, 3, 6), at(1, 3, 6))]
    #[case::the_same_start_and_an_end_on_another_line(
        at(0, 3, 6),
        Range::new(Position::new(0, 3), Position::new(1, 6))
    )]
    fn a_diagnostic_at_another_place_drops_nothing(#[case] stronger: Range, #[case] weaker: Range) {
        let found = kept(&[
            (HINT, weaker),
            (WARNING, weaker),
            (ERROR, stronger),
            (WARNING, stronger),
            (HINT, stronger),
        ]);

        assert_eq!(found, [WARNING, ERROR]);
    }

    #[test]
    fn a_hint_alone_and_a_warning_alone_stay() {
        let found = kept(&[(HINT, at(0, 0, 2)), (WARNING, at(1, 0, 2))]);

        assert_eq!(found, [HINT, WARNING]);
    }

    // Only the seven codes are version diagnostics: an ordinary schema error
    // drops nothing and is never dropped, whatever its code begins with.
    #[rstest]
    #[case::an_ordinary_type_error(Some(NumberOrString::String("schemaType".to_string())))]
    #[case::a_code_that_only_starts_like_a_hint(Some(NumberOrString::String("yaml11".to_string())))]
    #[case::a_code_that_only_starts_like_the_warning(Some(NumberOrString::String(
        "schemaYaml11".to_string()
    )))]
    #[case::a_number_as_code(Some(NumberOrString::Number(11)))]
    #[case::no_code(None)]
    fn a_diagnostic_that_is_no_version_diagnostic_stays_and_drops_nothing(
        #[case] code: Option<NumberOrString>,
    ) {
        let scalar = at(0, 3, 6);
        let mut beside_a_hint = vec![diagnostic(code.clone(), scalar), coded(HINT, scalar)];
        let mut beside_an_error = vec![coded(ERROR, scalar), diagnostic(code.clone(), scalar)];

        keep_the_strongest_per_scalar(&mut beside_a_hint);
        keep_the_strongest_per_scalar(&mut beside_an_error);

        assert_eq!(
            beside_a_hint,
            [diagnostic(code.clone(), scalar), coded(HINT, scalar)]
        );
        assert_eq!(
            beside_an_error,
            [coded(ERROR, scalar), diagnostic(code, scalar)]
        );
    }

    #[test]
    fn the_diagnostics_that_stay_keep_their_order() {
        let (a, b, c) = (at(0, 0, 2), at(1, 0, 2), at(2, 0, 2));

        let found = kept(&[
            (HINT, a),
            ("unusedAnchor", b),
            (HINT, b),
            (HINT, c),
            (ERROR, b),
            (WARNING, c),
            ("schemaType", a),
        ]);

        assert_eq!(found, [HINT, "unusedAnchor", ERROR, WARNING, "schemaType"]);
    }
}
