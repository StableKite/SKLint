//! Python source checks used by filesystem refactors.
use crate::lexical_bindings::{KnownBinding, ScopeDefinitions};
use crate::python_ast::PythonAst;
use rustpython_parser::ast::Stmt;
use std::collections::BTreeSet;

mod imports;
pub use imports::{module_bindings, rewrite_imports, InitReexports, ModuleMove};

#[derive(Clone, Copy, PartialEq, Eq)]
enum NameOnly {}

impl KnownBinding for NameOnly {
    fn imported(_: Option<&str>, _: &str, _: bool) -> Option<Self> {
        None
    }

    fn attribute(self, _: &str) -> Option<Self> {
        match self {}
    }

    fn module(self) -> Option<&'static str> {
        match self {}
    }
}

pub fn append_to_init(path: &str, existing: &str, incoming: &str) -> Result<String, String> {
    let first = PythonAst::parse(existing, path).map_err(|error| error.to_string())?;
    let second = PythonAst::parse(incoming, path).map_err(|error| error.to_string())?;
    if first.suite.iter().chain(&second.suite).any(|stmt| {
        matches!(stmt, Stmt::ImportFrom(node)
            if node.module.as_ref().is_some_and(|module| module.as_str() == "__future__"))
    }) {
        return Err("a future import changes how the combined module is compiled".into());
    }
    let existing_names = ScopeDefinitions::<NameOnly>::collect(&first.suite, None);
    let incoming_scope = ScopeDefinitions::<NameOnly>::collect(&second.suite, None);
    if existing_names.has_star_import() || incoming_scope.has_star_import() {
        return Err("a star import makes the module bindings ambiguous".into());
    }
    let incoming_names: BTreeSet<_> = incoming_scope.names().collect();
    if let Some(name) = existing_names
        .names()
        .filter(|name| incoming_names.contains(name))
        .min()
    {
        return Err(format!("both files bind {name}"));
    }

    let mut joined = existing.to_owned();
    if !existing.is_empty() && !incoming.is_empty() {
        let newline = if existing.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        if !existing.ends_with('\n') {
            joined.push_str(newline);
        }
        joined.push_str(newline);
    }
    joined.push_str(incoming);
    PythonAst::parse(&joined, path).map_err(|error| error.to_string())?;
    Ok(joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_after_the_original_contents_and_rejects_rebinding() {
        let existing = "OPENED = True\r\n";
        let incoming = "def open_port():\n    return OPENED\n";
        assert_eq!(
            append_to_init("__init__.py", existing, incoming).unwrap(),
            format!("{existing}\r\n{incoming}"),
        );
        assert!(append_to_init("__init__.py", existing, "OPENED = False\n").is_err());
        assert!(append_to_init(
            "__init__.py",
            existing,
            "from __future__ import annotations\n"
        )
        .is_err());
        assert!(append_to_init("__init__.py", existing, "from .other import *\n").is_err());
    }
}
