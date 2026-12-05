//! Python source checks used by filesystem refactors.
use crate::lexical_bindings::{KnownBinding, ScopeDefinitions};
use crate::python_ast::{qualified_name, PythonAst};
use rustpython_ast::Visitor;
use rustpython_parser::ast::{self, Stmt};
use std::collections::BTreeSet;

pub fn module_references(
    path: &str,
    source: &str,
    package: &[&str],
) -> Result<BTreeSet<ModuleReference>, String> {
    let ast = PythonAst::parse(source, path).map_err(|error| error.to_string())?;
    let mut references = References {
        package,
        names: BTreeSet::new(),
    };
    for stmt in ast.suite {
        references.visit_stmt(stmt);
    }
    Ok(references.names)
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ModuleReference {
    pub name: String,
    pub relative_anchor: Option<String>,
}

struct References<'a> {
    package: &'a [&'a str],
    names: BTreeSet<ModuleReference>,
}

impl References<'_> {
    fn record(&mut self, module: &str, relative_anchor: Option<&str>) {
        if !module.is_empty() {
            self.names.insert(ModuleReference {
                name: module.to_owned(),
                relative_anchor: relative_anchor.map(str::to_owned),
            });
        }
    }

    fn qualify_import(&self, level: usize, module: &str) -> Option<(String, Option<String>)> {
        if level == 0 {
            return Some((module.to_owned(), None));
        }
        let length = self.package.len().checked_sub(level - 1)?;
        let anchor = self.package[..length].join(".");
        let qualified = if anchor.is_empty() {
            module.to_owned()
        } else if module.is_empty() {
            anchor.clone()
        } else {
            format!("{anchor}.{module}")
        };
        Some((qualified, Some(anchor)))
    }
}

impl Visitor for References<'_> {
    fn visit_stmt_import(&mut self, node: ast::StmtImport) {
        for alias in node.names {
            self.record(alias.name.as_str(), None);
        }
    }

    fn visit_stmt_import_from(&mut self, node: ast::StmtImportFrom) {
        let level = node.level.map_or(0, |level| level.to_usize());
        let module = node.module.as_ref().map_or("", |name| name.as_str());
        if let Some((base, anchor)) = self.qualify_import(level, module) {
            self.record(&base, anchor.as_deref());
            for alias in node.names {
                if alias.name.as_str() != "*" {
                    let qualified = if base.is_empty() {
                        alias.name.to_string()
                    } else {
                        format!("{base}.{}", alias.name)
                    };
                    self.record(&qualified, anchor.as_deref());
                }
            }
        }
    }

    fn visit_stmt_match(&mut self, node: ast::StmtMatch) {
        self.visit_expr(*node.subject);
        for case in node.cases {
            if let Some(guard) = case.guard {
                self.visit_expr(*guard);
            }
            for stmt in case.body {
                self.visit_stmt(stmt);
            }
        }
    }

    fn visit_keyword(&mut self, node: ast::Keyword) {
        self.visit_expr(node.value);
    }

    fn visit_expr_attribute(&mut self, node: ast::ExprAttribute) {
        if let Some(receiver) = qualified_name(&node.value) {
            self.record(&format!("{receiver}.{}", node.attr), None);
        }
        self.visit_expr(*node.value);
    }

    fn visit_expr_constant(&mut self, node: ast::ExprConstant) {
        if let ast::Constant::Str(value) = node.value {
            let name = value.trim_start_matches('.');
            if !name.is_empty()
                && name.chars().all(|ch| {
                    matches!(ch, '.' | '-') || crate::identifier::is_identifier_continue(ch)
                })
            {
                let level = value.len() - name.len();
                if let Some((module, _)) = self.qualify_import(level, name) {
                    self.record(&module, None);
                }
            }
        }
    }
}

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
    fn resolves_relative_and_absolute_module_references() {
        let refs = module_references(
            "example.py",
            "from . import sibling\nfrom ..serial import serial_socket\nimport serial.serial_other\n",
            &["serial", "serial_wire"],
        )
        .expect("valid source");
        assert!(refs.contains(&ModuleReference {
            name: "serial.serial_wire.sibling".into(),
            relative_anchor: Some("serial.serial_wire".into())
        }));
        assert!(refs.contains(&ModuleReference {
            name: "serial.serial_other".into(),
            relative_anchor: None
        }));
    }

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
