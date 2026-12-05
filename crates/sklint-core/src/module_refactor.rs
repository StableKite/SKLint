//! Python source checks used by filesystem refactors.
use crate::lexical_bindings::{KnownBinding, ScopeDefinitions};
use crate::python_ast::PythonAst;
use rustpython_ast::Visitor;
use rustpython_parser::ast::{self, Expr, ExprContext, Stmt};
use std::collections::BTreeSet;

mod imports;
pub use imports::{
    eager_imports, module_bindings, mutates_member, rewrite_imports, InitReexports, ModuleMove,
};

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

pub fn check_merge_source(path: &str, existing: &str, incoming: &str) -> Result<(), String> {
    let first = PythonAst::parse(existing, path).map_err(|error| error.to_string())?;
    let second = PythonAst::parse(incoming, path).map_err(|error| error.to_string())?;
    if !second.suite.iter().all(inert_definition) {
        return Err("merging would run the source's executable code during package import".into());
    }
    if !first
        .suite
        .iter()
        .all(|stmt| inert_definition(stmt) || matches!(stmt, Stmt::Import(_) | Stmt::ImportFrom(_)))
    {
        return Err(
            "the initializer executes code before the source declarations can be appended".into(),
        );
    }

    let before = ScopeDefinitions::<NameOnly>::collect(&first.suite, None);
    let after = ScopeDefinitions::<NameOnly>::collect(&second.suite, None);
    if let Some(name) = after.names().find(|name| {
        matches!(
            *name,
            "__all__" | "__getattr__" | "__dir__" | "__builtins__" | "__path__"
        )
    }) {
        return Err(format!("merging would change the package's {name}"));
    }

    let original_uses = Loads::collect(first.suite);
    let added_uses = Loads::collect(second.suite);
    if let Some(name) = added_uses.0.iter().find(|name| {
        matches!(
            name.as_str(),
            "__name__"
                | "__file__"
                | "__doc__"
                | "__spec__"
                | "__loader__"
                | "__path__"
                | "__annotations__"
                | "__builtins__"
                | "globals"
                | "eval"
                | "exec"
                | "vars"
        ) || (before.names().any(|binding| binding == *name)
            && !after.names().any(|binding| binding == *name))
    }) {
        return Err(format!(
            "the source's access to {name} would use the combined package namespace"
        ));
    }
    if let Some(name) = after.names().find(|name| {
        original_uses.0.contains(*name) && !before.names().any(|binding| binding == *name)
    }) {
        return Err(format!(
            "the initializer's access to {name} would acquire a new binding"
        ));
    }
    if ["globals", "eval", "exec", "vars"]
        .iter()
        .any(|name| original_uses.0.contains(*name))
    {
        return Err("the initializer observes the package namespace dynamically".into());
    }
    Ok(())
}

fn inert_definition(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Pass(_) => true,
        Stmt::Expr(node) => matches!(node.value.as_ref(), Expr::Constant(_)),
        Stmt::Assign(node) => {
            node.targets
                .iter()
                .all(|target| matches!(target, Expr::Name(_)))
                && inert_value(&node.value)
        }
        Stmt::FunctionDef(node) => inert_function(
            &node.args,
            node.returns.as_deref(),
            &node.decorator_list,
            &node.type_params,
        ),
        Stmt::AsyncFunctionDef(node) => inert_function(
            &node.args,
            node.returns.as_deref(),
            &node.decorator_list,
            &node.type_params,
        ),
        Stmt::ClassDef(node) => {
            node.bases.is_empty()
                && node.keywords.is_empty()
                && node.decorator_list.is_empty()
                && node.type_params.is_empty()
                && node.body.iter().all(inert_definition)
        }
        _ => false,
    }
}

fn inert_function(
    args: &ast::Arguments,
    returns: Option<&Expr>,
    decorators: &[Expr],
    type_params: &[ast::TypeParam],
) -> bool {
    decorators.is_empty()
        && type_params.is_empty()
        && returns.is_none()
        && args
            .posonlyargs
            .iter()
            .chain(&args.args)
            .chain(&args.kwonlyargs)
            .all(|arg| {
                arg.def.annotation.is_none() && arg.default.as_deref().is_none_or(inert_value)
            })
        && args
            .vararg
            .iter()
            .chain(&args.kwarg)
            .all(|arg| arg.annotation.is_none())
}

fn inert_value(expr: &Expr) -> bool {
    match expr {
        Expr::Constant(_) => true,
        Expr::Tuple(node) => node.elts.iter().all(inert_value),
        Expr::List(node) => node.elts.iter().all(inert_value),
        Expr::Set(node) => node.elts.iter().all(|elt| matches!(elt, Expr::Constant(_))),
        Expr::Dict(node) => {
            node.keys
                .iter()
                .all(|key| matches!(key, Some(Expr::Constant(_))))
                && node.values.iter().all(inert_value)
        }
        _ => false,
    }
}

#[derive(Default)]
struct Loads(BTreeSet<String>);

impl Loads {
    fn collect(suite: Vec<Stmt>) -> Self {
        let mut loads = Self::default();
        for stmt in suite {
            loads.visit_stmt(stmt);
        }
        loads
    }
}

impl Visitor for Loads {
    fn visit_expr_name(&mut self, node: ast::ExprName) {
        if node.ctx == ExprContext::Load {
            self.0.insert(node.id.to_string());
        }
    }

    fn visit_match_case(&mut self, node: ast::MatchCase) {
        if let Some(guard) = node.guard {
            self.visit_expr(*guard);
        }
        for stmt in node.body {
            self.visit_stmt(stmt);
        }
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
    fn refuses_earlier_execution_or_changes_to_global_name_resolution() {
        let init = "OFFSET = 8\n";
        assert!(check_merge_source("serial.py", init, "class Worker: pass\nVALUE = 1\n").is_ok());
        assert!(
            check_merge_source("serial.py", init, "print('child ran')\n")
                .unwrap_err()
                .contains("executable code")
        );
        assert!(
            check_merge_source("serial.py", init, "def worker():\n    return OFFSET\n")
                .unwrap_err()
                .contains("access to OFFSET")
        );
        assert!(
            check_merge_source("serial.py", "", "def worker():\n    return __name__\n")
                .unwrap_err()
                .contains("access to __name__")
        );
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
