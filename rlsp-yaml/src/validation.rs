// SPDX-License-Identifier: MIT

/// Typed settings view used by configurable validators.
pub mod settings;
/// Diagnostic suppression logic (e.g. `# yaml-language-server: disable`).
pub mod suppression;
/// Diagnostic validators (duplicate keys, schema violations, etc.).
pub mod validators;
/// One version diagnostic per scalar.
pub mod version_diagnostics;

pub use settings::{DiagnosticCategory, ValidationSettings};
