//! Syntax-aware import edits for the SK516 filesystem plan.
use super::NameOnly;
use crate::lexical_bindings::ScopeDefinitions;
use crate::python_ast::{qualified_name, PythonAst};
use rustpython_ast::Visitor;
use rustpython_parser::ast::{self, ExprContext, Ranged};
use rustpython_parser::text_size::{TextRange, TextSize};
use rustpython_parser::{lexer, Mode, Tok};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct ModuleMove {
    pub old: String,
    pub new: String,
    pub into_init: bool,
}

pub struct InitReexports<'a> {
    pub old_module: &'a str,
    pub exported: &'a BTreeSet<String>,
}

pub fn module_bindings(path: &str, source: &str) -> Result<BTreeSet<String>, String> {
    let ast = PythonAst::parse(source, path).map_err(|error| error.to_string())?;
    let definitions = ScopeDefinitions::<NameOnly>::collect(&ast.suite, None);
    if definitions.has_star_import() {
        return Err("cannot resolve names exported by a star import".into());
    }
    Ok(definitions.names().map(str::to_owned).collect())
}

/// Module names and qualified package members referenced during initialization.
pub fn eager_imports(
    path: &str,
    source: &str,
    package: &str,
    inspect_bodies: bool,
) -> Result<(BTreeSet<String>, bool), String> {
    let ast = PythonAst::parse(source, path).map_err(|error| error.to_string())?;
    let mut imports = EagerImports {
        package,
        modules: BTreeSet::new(),
        aliases: BTreeMap::new(),
        inspect_bodies,
        calls_code: false,
    };
    for stmt in &ast.suite {
        imports.visit_stmt(stmt.clone());
    }
    if imports.calls_code && !inspect_bodies {
        // A top-level call may invoke a function defined in this module.
        imports.inspect_bodies = true;
        for stmt in ast.suite {
            imports.visit_stmt(stmt);
        }
    }
    Ok((imports.modules, imports.calls_code || inspect_bodies))
}

struct EagerImports<'a> {
    package: &'a str,
    modules: BTreeSet<String>,
    aliases: BTreeMap<String, BTreeSet<String>>,
    inspect_bodies: bool,
    calls_code: bool,
}

impl Visitor for EagerImports<'_> {
    fn visit_stmt_import(&mut self, node: ast::StmtImport) {
        for alias in node.names {
            let local = binding(&alias, true);
            let name = alias.asname.as_ref().map_or(local, |_| alias.name.as_str());
            self.aliases
                .entry(local.to_owned())
                .or_default()
                .insert(name.to_owned());
            self.modules.insert(alias.name.to_string());
        }
    }

    fn visit_stmt_import_from(&mut self, node: ast::StmtImportFrom) {
        let level = node.level.map_or(0, |level| level.to_usize());
        let module = node.module.as_ref().map_or("", |name| name.as_str());
        if let Some(base) = absolute(self.package, level, module) {
            for alias in node.names {
                let name = format!("{base}.{}", alias.name);
                self.aliases
                    .entry(binding(&alias, false).to_owned())
                    .or_default()
                    .insert(name.clone());
                self.modules.insert(name);
            }
            self.modules.insert(base);
        }
    }

    fn visit_expr_attribute(&mut self, node: ast::ExprAttribute) {
        if let Some(qualifier) = qualified_name(&node.value) {
            let (root, suffix) = qualifier.split_once('.').unwrap_or((&qualifier, ""));
            if let Some(aliases) = self.aliases.get(root) {
                let suffix = if suffix.is_empty() {
                    String::new()
                } else {
                    format!(".{suffix}")
                };
                self.modules.extend(
                    aliases
                        .iter()
                        .map(|name| format!("{name}{suffix}.{}", node.attr)),
                );
            }
        }
        self.generic_visit_expr_attribute(node);
    }

    fn visit_expr_call(&mut self, node: ast::ExprCall) {
        self.calls_code = true;
        self.generic_visit_expr_call(node);
    }

    fn visit_stmt_function_def(&mut self, mut node: ast::StmtFunctionDef) {
        self.calls_code |= !node.decorator_list.is_empty();
        if !self.inspect_bodies {
            node.body.clear();
        }
        self.generic_visit_stmt_function_def(node);
    }

    fn visit_stmt_async_function_def(&mut self, mut node: ast::StmtAsyncFunctionDef) {
        self.calls_code |= !node.decorator_list.is_empty();
        if !self.inspect_bodies {
            node.body.clear();
        }
        self.generic_visit_stmt_async_function_def(node);
    }

    fn visit_match_case(&mut self, node: ast::MatchCase) {
        for stmt in node.body {
            self.visit_stmt(stmt);
        }
    }
}

pub fn mutates_member(path: &str, source: &str, members: &[&str]) -> Result<bool, String> {
    let ast = PythonAst::parse(source, path).map_err(|error| error.to_string())?;
    let mut visitor = MemberWrites {
        members,
        found: false,
    };
    for stmt in ast.suite {
        visitor.visit_stmt(stmt);
        if visitor.found {
            return Ok(true);
        }
    }
    Ok(false)
}

struct MemberWrites<'a> {
    members: &'a [&'a str],
    found: bool,
}

impl MemberWrites<'_> {
    fn possibly_matches(&self, key: &ast::Expr) -> bool {
        match key {
            ast::Expr::Constant(node) => {
                matches!(&node.value, ast::Constant::Str(name) if self.members.contains(&name.as_str()))
            }
            _ => true,
        }
    }
}

impl Visitor for MemberWrites<'_> {
    fn visit_expr_attribute(&mut self, node: ast::ExprAttribute) {
        self.found |= node.ctx != ExprContext::Load && self.members.contains(&node.attr.as_str());
        self.generic_visit_expr_attribute(node);
    }

    fn visit_expr_subscript(&mut self, node: ast::ExprSubscript) {
        self.found |= node.ctx != ExprContext::Load
            && matches!(node.value.as_ref(), ast::Expr::Attribute(attr) if attr.attr.as_str() == "__dict__")
            && self.possibly_matches(&node.slice);
        self.generic_visit_expr_subscript(node);
    }

    fn visit_expr_call(&mut self, node: ast::ExprCall) {
        self.found |= matches!(
            crate::python_ast::final_name(&node.func),
            Some("setattr" | "delattr")
        ) && node
            .args
            .get(1)
            .is_none_or(|key| self.possibly_matches(key));
        self.generic_visit_expr_call(node);
    }

    fn visit_match_case(&mut self, node: ast::MatchCase) {
        for stmt in node.body {
            self.visit_stmt(stmt);
        }
    }
}

/// Map an original dotted name directly to its final location.
fn destination<'a>(name: &str, moves: &'a [ModuleMove]) -> Option<(&'a ModuleMove, String)> {
    let (movement, suffix) = moves
        .iter()
        .filter_map(|movement| {
            let suffix = name.strip_prefix(&movement.old)?;
            (suffix.is_empty() || suffix.starts_with('.')).then_some((movement, suffix))
        })
        .max_by_key(|(movement, _)| movement.old.len())?;
    Some((movement, format!("{}{suffix}", movement.new)))
}

fn absolute(package: &str, level: usize, module: &str) -> Option<String> {
    if level == 0 {
        return Some(module.to_owned());
    }
    let parts: Vec<_> = package.split('.').filter(|part| !part.is_empty()).collect();
    let length = parts.len().checked_sub(level - 1)?;
    if length == 0 {
        return None;
    }
    let mut name = parts[..length].join(".");
    if !module.is_empty() {
        name.push('.');
        name.push_str(module);
    }
    Some(name)
}

fn written_module(name: &str, package: &str, relative: bool) -> String {
    if !relative || package.is_empty() {
        return name.to_owned();
    }
    let package_parts: Vec<_> = package.split('.').collect();
    let names: Vec<_> = name.split('.').collect();
    let common = package_parts
        .iter()
        .zip(&names)
        .take_while(|(left, right)| left == right)
        .count();
    if common == 0 {
        return name.to_owned();
    }
    format!(
        "{}{}",
        ".".repeat(package_parts.len() - common + 1),
        names[common..].join(".")
    )
}

fn binding(alias: &ast::Alias, plain: bool) -> &str {
    alias.asname.as_ref().map_or_else(
        || {
            if plain {
                alias.name.as_str().split('.').next().unwrap_or("")
            } else {
                alias.name.as_str()
            }
        },
        |name| name.as_str(),
    )
}

fn with_alias(name: &str, local: &str) -> String {
    if name == local {
        name.to_owned()
    } else {
        format!("{name} as {local}")
    }
}

fn known_module(name: &str, moves: &[ModuleMove]) -> bool {
    moves.iter().any(|movement| {
        movement.old == name
            || movement
                .old
                .strip_prefix(name)
                .is_some_and(|suffix| suffix.starts_with('.'))
    })
}

struct ImportNamespaces<'a> {
    package: &'a str,
    moves: &'a [ModuleMove],
    names: BTreeMap<String, BTreeSet<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_package_member_writes_through_module_objects() {
        let members = ["serial_socket", "socket"];
        assert!(mutates_member(
            "probe.py",
            "import sys\nsys.modules[__package__].socket = 'marker'\n",
            &members,
        )
        .unwrap());
        assert!(mutates_member(
            "probe.py",
            "import serial as package\nsetattr(package, 'serial_socket', 'marker')\n",
            &members,
        )
        .unwrap());
        assert!(!mutates_member(
            "probe.py",
            "import serial as package\nvalue = package.socket\npackage.buffer = value\n",
            &members,
        )
        .unwrap());
    }

    fn movement(old: &str, new: &str, into_init: bool) -> ModuleMove {
        ModuleMove {
            old: old.into(),
            new: new.into(),
            into_init,
        }
    }

    #[test]
    fn renames_grouped_relative_imports_and_qualified_access() {
        let moves = [movement("serial.serial_socket", "serial.socket", false)];
        let source = "from . import (\n    serial_socket,  # keep\n)\nimport serial as api\nresult = api.serial_socket.VALUE\n";
        assert_eq!(
            rewrite_imports("probe.py", source, "serial", "serial", &moves, None).unwrap(),
            "from . import (\n    socket as serial_socket,  # keep\n)\nimport serial as api\nresult = api.socket.VALUE\n"
        );
    }

    #[test]
    fn import_of_merged_module_retains_the_original_local_binding() {
        let moves = [movement("app.serial.serial", "app.serial", true)];
        let source = "from .serial import serial, Marker\nfrom .serial.serial import Worker\n";
        assert_eq!(
            rewrite_imports("probe.py", source, "app", "app", &moves, None).unwrap(),
            "import app.serial as serial\nfrom .serial import Marker\nfrom .serial import Worker\n"
        );
    }

    #[test]
    fn initializer_reexport_cannot_be_removed_if_its_binding_is_used() {
        let moves = [movement("serial.serial", "serial", true)];
        let exported = BTreeSet::from(["Worker".to_owned()]);
        let reexports = || {
            Some(InitReexports {
                old_module: "serial.serial",
                exported: &exported,
            })
        };
        assert_eq!(
            rewrite_imports(
                "probe.py",
                "from .serial import Worker  # keep\n__all__ = ['Worker']\n",
                "serial",
                "serial",
                &moves,
                reexports()
            )
            .unwrap(),
            "  # keep\n__all__ = ['Worker']\n"
        );
        assert!(rewrite_imports(
            "probe.py",
            "from .serial import Worker\nvalue = Worker()\n",
            "serial",
            "serial",
            &moves,
            reexports()
        )
        .is_err());
    }
}

impl Visitor for ImportNamespaces<'_> {
    fn visit_stmt_import(&mut self, node: ast::StmtImport) {
        for alias in &node.names {
            let local = binding(alias, true);
            let name = alias.asname.as_ref().map_or(local, |_| alias.name.as_str());
            self.names
                .entry(local.to_owned())
                .or_default()
                .insert(name.to_owned());
        }
    }

    fn visit_stmt_import_from(&mut self, node: ast::StmtImportFrom) {
        let level = node.level.map_or(0, |level| level.to_usize());
        let module = node.module.as_ref().map_or("", |name| name.as_str());
        if let Some(base) = absolute(self.package, level, module) {
            for alias in &node.names {
                let name = format!("{base}.{}", alias.name);
                if known_module(&name, self.moves) {
                    self.names
                        .entry(binding(alias, false).to_owned())
                        .or_default()
                        .insert(name);
                }
            }
        }
    }

    fn visit_match_case(&mut self, node: ast::MatchCase) {
        for stmt in node.body {
            self.visit_stmt(stmt);
        }
    }
}

pub fn rewrite_imports(
    path: &str,
    source: &str,
    before_package: &str,
    after_package: &str,
    moves: &[ModuleMove],
    reexports: Option<InitReexports<'_>>,
) -> Result<String, String> {
    let ast = PythonAst::parse(source, path).map_err(|error| error.to_string())?;
    let mut namespaces = ImportNamespaces {
        package: before_package,
        moves,
        names: BTreeMap::new(),
    };
    for stmt in &ast.suite {
        namespaces.visit_stmt(stmt.clone());
    }
    let mut rewrite = Rewrite {
        source,
        before_package,
        after_package,
        moves,
        reexports,
        top_level: ast.suite.iter().map(Ranged::start).collect(),
        changes: Vec::new(),
        safe_root_tokens: BTreeMap::new(),
        namespaces: namespaces.names,
        required_roots: BTreeSet::new(),
        written_names: BTreeSet::new(),
        has_star_import: false,
        removed_exports: BTreeMap::new(),
        error: None,
    };
    for stmt in ast.suite {
        rewrite.visit_stmt(stmt);
        if let Some(error) = rewrite.error {
            return Err(error);
        }
    }
    rewrite.validate_name_bindings()?;

    let mut changes = rewrite.changes;
    changes.sort_by_key(|(range, _)| range.start());
    let mut content = String::new();
    let mut previous = 0;
    for (range, replacement) in changes {
        let start = usize::from(range.start());
        let end = usize::from(range.end());
        if start < previous {
            return Err("overlapping import changes".into());
        }
        content.push_str(&source[previous..start]);
        content.push_str(&replacement);
        previous = end;
    }
    content.push_str(&source[previous..]);
    if content != source {
        PythonAst::parse(&content, path).map_err(|error| error.to_string())?;
    }
    Ok(content)
}

struct Rewrite<'a> {
    source: &'a str,
    before_package: &'a str,
    after_package: &'a str,
    moves: &'a [ModuleMove],
    reexports: Option<InitReexports<'a>>,
    top_level: BTreeSet<TextSize>,
    changes: Vec<(TextRange, String)>,
    safe_root_tokens: BTreeMap<TextSize, String>,
    namespaces: BTreeMap<String, BTreeSet<String>>,
    required_roots: BTreeSet<String>,
    written_names: BTreeSet<String>,
    has_star_import: bool,
    removed_exports: BTreeMap<String, TextRange>,
    error: Option<String>,
}

impl Rewrite<'_> {
    fn text(&self, range: TextRange) -> &str {
        &self.source[usize::from(range.start())..usize::from(range.end())]
    }

    fn replace(&mut self, range: TextRange, replacement: String) {
        let original = self.text(range);
        if original != replacement {
            if original.contains('#') {
                self.error = Some("splitting this import would discard an internal comment".into());
            } else {
                self.changes.push((range, replacement));
            }
        }
    }

    fn import_tokens(&mut self, range: TextRange) {
        let tokens: Vec<_> = lexer::lex(self.text(range), Mode::Module)
            // An import header can end just after an opening parenthesis.
            .take_while(Result::is_ok)
            .filter_map(|token| match token.ok()? {
                (Tok::Name { name }, offset) => Some((range.start() + offset.start(), name)),
                _ => None,
            })
            .collect();
        self.safe_root_tokens.extend(tokens);
    }

    fn validate_name_bindings(&self) -> Result<(), String> {
        if self.required_roots.is_empty() && self.removed_exports.is_empty() {
            return Ok(());
        }
        if !self.required_roots.is_empty() && self.has_star_import {
            return Err("a star import makes the package binding ambiguous".into());
        }
        for root in &self.required_roots {
            if self.written_names.contains(root)
                || !self
                    .namespaces
                    .get(root)
                    .is_some_and(|names| names.len() == 1)
            {
                return Err(format!("cannot resolve the package binding {root}"));
            }
        }
        for token in lexer::lex(self.source, Mode::Module) {
            let (token, range) = token.map_err(|error| format!("{error:?}"))?;
            if let Tok::Name { name } = token {
                if self.required_roots.contains(&name)
                    && self.safe_root_tokens.get(&range.start()) != Some(&name)
                {
                    return Err(format!(
                        "package binding {name} has a competing declaration"
                    ));
                }
                if let Some(import) = self.removed_exports.get(&name) {
                    if !import.contains_range(range) {
                        return Err(format!("the initializer uses re-exported binding {name} before the appended code"));
                    }
                }
            }
        }
        Ok(())
    }

    fn import_from_range(&self, head: TextRange) -> Option<TextRange> {
        let mut start = None;
        let mut end = None;
        let mut module = false;
        for token in lexer::lex(self.text(head), Mode::Module) {
            let (token, range) = token.ok()?;
            match token {
                Tok::From => module = true,
                Tok::Import if module => break,
                _ if module => {
                    start.get_or_insert(head.start() + range.start());
                    end = Some(head.start() + range.end());
                }
                _ => {}
            }
        }
        Some(TextRange::new(start?, end?))
    }

    fn separator(&self, start: TextSize) -> String {
        let prefix = self.source[..usize::from(start)]
            .rsplit('\n')
            .next()
            .unwrap_or("");
        if prefix.chars().all(|ch| ch == ' ' || ch == '\t') {
            let newline = if self.source.contains("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            format!("{newline}{prefix}")
        } else {
            "; ".to_owned()
        }
    }

    fn collapse_reexports(&mut self, node: &ast::StmtImportFrom, base: &str) -> bool {
        let Some(reexports) = &self.reexports else {
            return false;
        };
        if reexports.old_module != base {
            return false;
        }
        if !self.top_level.contains(&node.start())
            || self.text(node.range).starts_with("lazy")
            || node.names.iter().any(|alias| {
                binding(alias, false) != alias.name.as_str()
                    || !reexports.exported.contains(alias.name.as_str())
            })
        {
            self.error = Some("this initializer re-export needs an explicit merge".into());
            return true;
        }
        // Remove the entire physical import line (or lines) so the appended
        // declarations supply these bindings. Keeping a trailing comment is safe.
        let start = usize::from(node.start());
        let line = self.source[..start]
            .rfind('\n')
            .map_or(0, |offset| offset + 1);
        let suffix = self.source[usize::from(node.end())..]
            .split('\n')
            .next()
            .unwrap_or("");
        if line != start || !(suffix.trim().is_empty() || suffix.trim_start().starts_with('#')) {
            self.error = Some("cannot remove an initializer re-export from a compound line".into());
            return true;
        }
        for alias in &node.names {
            if self
                .removed_exports
                .insert(alias.name.to_string(), node.range)
                .is_some()
            {
                self.error = Some(format!(
                    "initializer re-exports {} more than once",
                    alias.name
                ));
                return true;
            }
        }
        self.replace(node.range, String::new());
        true
    }
}

#[derive(PartialEq, Eq)]
enum ImportKind {
    From(String),
    Module,
}

impl Visitor for Rewrite<'_> {
    fn visit_stmt_import(&mut self, node: ast::StmtImport) {
        for alias in &node.names {
            let name = alias.name.as_str();
            let local = binding(alias, true);
            self.import_tokens(alias.range);
            if self
                .reexports
                .as_ref()
                .is_some_and(|merge| merge.old_module == name)
            {
                self.error = Some(
                    "the initializer imports its source module before the appended code".into(),
                );
                return;
            }
            if let Some((_, new)) = destination(name, self.moves) {
                let unaliased_dotted = alias.asname.is_none() && name.contains('.');
                if unaliased_dotted && new.split('.').next() != Some(local) {
                    self.error = Some(format!(
                        "rewriting {name} would change its top-level binding"
                    ));
                    return;
                }
                let replacement = if unaliased_dotted {
                    new
                } else {
                    with_alias(&new, local)
                };
                self.replace(alias.range, replacement);
            }
        }
    }

    fn visit_stmt_import_from(&mut self, node: ast::StmtImportFrom) {
        let level = node.level.map_or(0, |level| level.to_usize());
        let module = node.module.as_ref().map_or("", |name| name.as_str());
        let Some(base) = absolute(self.before_package, level, module) else {
            return;
        };
        if let Some(first) = node.names.first() {
            self.import_tokens(TextRange::new(node.start(), first.start()));
        }
        self.has_star_import |= node.names.iter().any(|alias| alias.name.as_str() == "*");
        if self.collapse_reexports(&node, &base) {
            return;
        }
        let base_move = destination(&base, self.moves);
        let new_base = base_move.as_ref().map_or(base.as_str(), |(_, new)| new);
        let mut aliases = Vec::new();
        for alias in &node.names {
            let name = alias.name.as_str();
            if name == "*"
                && self
                    .moves
                    .iter()
                    .any(|movement| movement.into_init && movement.new == new_base)
            {
                self.error = Some(format!(
                    "star import from {base} could acquire different package members"
                ));
                return;
            }
            let full = format!("{base}.{name}");
            if self
                .reexports
                .as_ref()
                .is_some_and(|merge| merge.old_module == full)
            {
                self.error = Some(
                    "the initializer imports its source module before the appended code".into(),
                );
                return;
            }
            let local = binding(alias, false);
            if known_module(&full, self.moves) {
                self.import_tokens(alias.range);
            } else if alias.asname.is_some() {
                self.safe_root_tokens
                    .insert(alias.start(), alias.name.to_string());
            }
            let unchanged_member = (
                ImportKind::From(new_base.to_owned()),
                with_alias(name, local),
            );
            let (kind, item) = match destination(&full, self.moves) {
                Some((_, target)) if target != format!("{new_base}.{name}") => {
                    match target.rsplit_once('.') {
                        Some((parent, member)) if target != new_base => (
                            ImportKind::From(parent.to_owned()),
                            with_alias(member, local),
                        ),
                        _ => (ImportKind::Module, with_alias(&target, local)),
                    }
                }
                _ => unchanged_member,
            };
            aliases.push((alias, kind, item));
        }
        let Some((first, first_kind, _)) = aliases.first() else {
            return;
        };
        if let ImportKind::From(new_from) = first_kind {
            if aliases.iter().all(|(_, kind, _)| kind == first_kind) {
                if new_from == &base
                    && self.before_package == self.after_package
                    && aliases.iter().all(|(alias, _, rendered)| {
                        *rendered == with_alias(alias.name.as_str(), binding(alias, false))
                    })
                {
                    return;
                }
                let new_module = written_module(new_from, self.after_package, level != 0);
                if new_module != format!("{}{module}", ".".repeat(level)) {
                    let head = TextRange::new(node.start(), first.start());
                    let Some(range) = self.import_from_range(head) else {
                        self.error = Some("cannot locate the from-import's module name".into());
                        return;
                    };
                    self.replace(range, new_module);
                }
                for (alias, _, new_alias) in aliases {
                    if new_alias != with_alias(alias.name.as_str(), binding(alias, false)) {
                        self.replace(alias.range, new_alias);
                    }
                }
                return;
            }
        }

        if self.text(node.range).starts_with("lazy") {
            self.error = Some("splitting a native lazy import requires manual review".into());
            return;
        }
        let statements: Vec<_> = aliases
            .into_iter()
            .map(|(_, kind, item)| match kind {
                ImportKind::From(module) => format!(
                    "from {} import {item}",
                    written_module(&module, self.after_package, level != 0)
                ),
                ImportKind::Module => format!("import {item}"),
            })
            .collect();
        self.replace(node.range, statements.join(&self.separator(node.start())));
    }

    fn visit_expr_name(&mut self, node: ast::ExprName) {
        if node.ctx == ExprContext::Load {
            self.safe_root_tokens
                .insert(node.start(), node.id.to_string());
        } else {
            self.written_names.insert(node.id.to_string());
        }
    }

    fn visit_expr_attribute(&mut self, node: ast::ExprAttribute) {
        if let Some(receiver) = qualified_name(&node.value) {
            let name = format!("{receiver}.{}", node.attr);
            if self.text(node.range) == name {
                let mut offset = node.start();
                for part in name.split('.') {
                    self.safe_root_tokens.insert(offset, part.to_owned());
                    offset += TextSize::of(part) + TextSize::from(1);
                }
            }
            if let Some((root, suffix)) = name.split_once('.') {
                let namespaces = self.namespaces.get(root);
                let mut replacements = BTreeSet::new();
                for namespace in namespaces
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .chain(namespaces.is_none().then_some(root))
                {
                    if let Some((_, new)) =
                        destination(&format!("{namespace}.{suffix}"), self.moves)
                    {
                        let target = destination(namespace, self.moves)
                            .map_or_else(|| namespace.to_owned(), |(_, new)| new);
                        if let Some(tail) = new
                            .strip_prefix(&target)
                            .filter(|tail| tail.is_empty() || tail.starts_with('.'))
                        {
                            replacements.insert(format!("{root}{tail}"));
                        } else {
                            self.error = Some(format!("cannot keep the binding for {name}"));
                        }
                    }
                }
                if let Some(replacement) = replacements.into_iter().next() {
                    if replacement == name && namespaces.is_some_and(|items| items.len() == 1) {
                        self.visit_expr(*node.value);
                        return;
                    }
                    if self.text(node.range) == name
                        && (node.ctx == ExprContext::Load || replacement.contains('.'))
                    {
                        self.required_roots.insert(root.to_owned());
                        self.safe_root_tokens.insert(node.start(), root.to_owned());
                        self.replace(node.range, replacement);
                        return;
                    }
                    self.error = Some(format!("cannot safely rewrite qualified reference {name}"));
                }
            }
        }
        self.visit_expr(*node.value);
    }

    fn visit_expr_constant(&mut self, node: ast::ExprConstant) {
        if let ast::Constant::Str(value) = node.value {
            let name = value.trim_start_matches('.');
            if name.is_empty()
                || !name.chars().all(|ch| {
                    matches!(ch, '.' | '-') || crate::identifier::is_identifier_continue(ch)
                })
            {
                return;
            }
            if let Some(full) = absolute(self.before_package, value.len() - name.len(), name) {
                if destination(&full, self.moves).is_some() {
                    self.error = Some(format!("a string references the old module {full}"));
                }
            }
        }
    }

    fn visit_arguments(&mut self, args: ast::Arguments) {
        for arg in args
            .posonlyargs
            .into_iter()
            .chain(args.args)
            .chain(args.kwonlyargs)
        {
            self.visit_arg(arg.def);
            if let Some(default) = arg.default {
                self.visit_expr(*default);
            }
        }
        for arg in args.vararg.into_iter().chain(args.kwarg) {
            self.visit_arg(*arg);
        }
    }

    fn visit_arg(&mut self, arg: ast::Arg) {
        if let Some(annotation) = arg.annotation {
            self.visit_expr(*annotation);
        }
    }

    fn visit_keyword(&mut self, keyword: ast::Keyword) {
        self.visit_expr(keyword.value);
    }

    fn visit_withitem(&mut self, node: ast::WithItem) {
        self.visit_expr(node.context_expr);
        if let Some(target) = node.optional_vars {
            self.visit_expr(*target);
        }
    }

    fn visit_comprehension(&mut self, node: ast::Comprehension) {
        self.visit_expr(node.target);
        self.visit_expr(node.iter);
        for condition in node.ifs {
            self.visit_expr(condition);
        }
    }

    fn visit_match_case(&mut self, node: ast::MatchCase) {
        self.visit_pattern(node.pattern);
        if let Some(guard) = node.guard {
            self.visit_expr(*guard);
        }
        for stmt in node.body {
            self.visit_stmt(stmt);
        }
    }
}
