//! Prove the narrow SK502 exception for an explicit re-export of stdlib ast.
use crate::python_ast::{string_constant, PythonAst};
use rustpython_ast::Visitor;
use rustpython_parser::ast::{self, Expr, ExprContext, Ranged, Stmt};
use rustpython_parser::text_size::TextRange;
use rustpython_parser::{lexer, Mode, Tok};
use std::collections::HashSet;

pub(crate) fn reexport_line(source: &str, path: &str) -> Option<usize> {
    let parsed = PythonAst::parse(source, path).ok()?;
    let import = parsed.suite.iter().find_map(|stmt| match stmt {
        Stmt::Import(node)
            if matches!(node.names.as_slice(), [alias] if alias.name.as_str() == "ast" && alias.asname.is_none()) =>
        {
            Some(node)
        }
        _ => None,
    })?;
    let exports = parsed.suite.iter().find_map(export_target)?;
    let mut uses = Uses {
        exports,
        reads: HashSet::new(),
        ambiguous: false,
    };
    for stmt in &parsed.suite {
        uses.visit_stmt(stmt.clone());
    }
    if uses.ambiguous {
        return None;
    }

    // The AST stores some bindings (import aliases, parameters, pattern
    // captures) as strings. Check their tokens as well as expression uses.
    // The embedded lexer retains source spellings, so a Unicode identifier
    // that CPython could normalize to one of these names is left to SK502.
    for token in lexer::lex(source, Mode::Module) {
        let (token, range) = token.ok()?;
        let Tok::Name { name } = token else {
            continue;
        };
        match name.as_str() {
            "ast" if !import.range.contains_range(range) && !uses.reads.contains(&range) => {
                return None
            }
            "__all__" if range != exports => return None,
            _ if !name.is_ascii() || reflective_name(&name) => return None,
            _ => {}
        }
    }
    Some(parsed.location_of(import).line)
}

fn export_target(stmt: &Stmt) -> Option<TextRange> {
    let (target, value) = match stmt {
        Stmt::Assign(node) => match node.targets.as_slice() {
            [target] => (target, node.value.as_ref()),
            _ => return None,
        },
        Stmt::AnnAssign(node) if node.simple => (node.target.as_ref(), node.value.as_deref()?),
        _ => return None,
    };
    let Expr::Name(name) = target else {
        return None;
    };
    if name.id.as_str() != "__all__" {
        return None;
    }
    let values = match value {
        Expr::Tuple(tuple) => &tuple.elts,
        Expr::List(list) => &list.elts,
        _ => return None,
    };
    let mut exports_ast = false;
    for item in values {
        exports_ast |= string_constant(item)? == "ast";
    }
    exports_ast.then(|| target.range())
}

fn reflective_name(name: &str) -> bool {
    matches!(
        name,
        "exec" | "eval" | "globals" | "locals" | "vars" | "__dict__"
    )
}

struct Uses {
    exports: TextRange,
    reads: HashSet<TextRange>,
    ambiguous: bool,
}

impl Visitor for Uses {
    fn visit_expr_name(&mut self, name: ast::ExprName) {
        match name.id.as_str() {
            "ast" if name.ctx == ExprContext::Load => {
                self.reads.insert(name.range());
            }
            "ast" => self.ambiguous = true,
            "__all__" if name.range() != self.exports => self.ambiguous = true,
            other if !other.is_ascii() || reflective_name(other) => self.ambiguous = true,
            _ => {}
        }
    }

    fn visit_stmt_import_from(&mut self, node: ast::StmtImportFrom) {
        self.ambiguous |= node.names.iter().any(|alias| alias.name.as_str() == "*");
    }

    fn visit_arguments(&mut self, args: ast::Arguments) {
        for parameter in args
            .posonlyargs
            .into_iter()
            .chain(args.args)
            .chain(args.kwonlyargs)
        {
            self.visit_arg(parameter.def);
            if let Some(default) = parameter.default {
                self.visit_expr(*default);
            }
        }
        for parameter in args.vararg.into_iter().chain(args.kwarg) {
            self.visit_arg(*parameter);
        }
    }

    fn visit_arg(&mut self, parameter: ast::Arg) {
        if let Some(annotation) = parameter.annotation {
            self.visit_expr(*annotation);
        }
    }

    fn visit_keyword(&mut self, keyword: ast::Keyword) {
        self.visit_expr(keyword.value);
    }

    fn visit_comprehension(&mut self, item: ast::Comprehension) {
        self.visit_expr(item.target);
        self.visit_expr(item.iter);
        for condition in item.ifs {
            self.visit_expr(condition);
        }
    }

    fn visit_withitem(&mut self, item: ast::WithItem) {
        self.visit_expr(item.context_expr);
        if let Some(target) = item.optional_vars {
            self.visit_expr(*target);
        }
    }

    fn visit_match_case(&mut self, case: ast::MatchCase) {
        self.visit_pattern(case.pattern);
        if let Some(guard) = case.guard {
            self.visit_expr(*guard);
        }
        for stmt in case.body {
            self.visit_stmt(stmt);
        }
    }
}
