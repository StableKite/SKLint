//! SKLint core API.
//!
//! The core uses a real Python parser (`rustpython-parser`) for semantic rules.
//! Diagnostics remain plain structs, and CLI/VSCode integration stays outside
//! the syntax layer so consumers can embed the analyzer directly.

pub mod analyzer;
mod ast_reexport;
pub mod blank_lines;
pub mod comments;
pub mod config;
pub mod dataclass_model;
pub mod diagnostic;
pub mod docstring_presence;
pub mod docstrings;
pub mod dynamic_attrs;
mod exception_factories;
mod exception_values;
pub mod formatter;
mod identifier;
mod lazy_imports;
mod lexical_bindings;
pub mod magic_constants;
pub mod module_refactor;
pub mod path_rules;
#[cfg(test)]
mod pep758_tests;
mod pep810;
pub mod pydoclint;
pub mod pydoclint_doc;
pub mod python_ast;
pub mod rules;
mod strong_cycles;
pub mod suppression;
pub mod syntax_rules;
mod weak_references;

pub use analyzer::{analyze, AnalysisInput, AnalysisReport};
pub use config::{
    EffectiveConfig, FileInlineConfig, PyProjectConfig, PydoclintCliOverrides, VscodeConfig,
};
pub use diagnostic::{Diagnostic, Fix};
pub use rules::{Rule, RuleLevel, ALL_RULES};
