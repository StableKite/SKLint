use crate::blank_lines::run_blank_line_rules;
use crate::comments::run_comment_rules;
use crate::config::{load_pyproject_for_file, parse_inline_config, EffectiveConfig, VscodeConfig};
use crate::diagnostic::{Diagnostic, Fix, Span};
use crate::docstring_presence::run_docstring_presence_rules;
use crate::docstrings::run_docstring_rules;
use crate::dynamic_attrs::run_dynamic_attribute_rules;
use crate::magic_constants::run_magic_constant_rule;
use crate::pydoclint::run_pydoclint_rules;
use crate::python_ast::{cpython_syntax_status, PythonAst, SyntaxOracleStatus};
use crate::rules::rule_by_code;
use crate::suppression::{python_comment_starts, unused_selector_replacement, SuppressionState};
use crate::syntax_rules::run_syntax_rules;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AnalysisInput {
    pub path: PathBuf,
    pub source: String,
    pub vscode_config: VscodeConfig,
}

#[derive(Debug, Clone)]
pub struct AnalysisReport {
    pub diagnostics: Vec<Diagnostic>,
    pub config: EffectiveConfig,
}

pub fn analyze(input: AnalysisInput) -> AnalysisReport {
    let inline = parse_inline_config(&input.source);
    let pyproject = load_pyproject_for_file(&input.path);
    let config = EffectiveConfig::resolve(&input.vscode_config, &pyproject, &inline);
    let mut suppressions = SuppressionState::parse(&input.source);
    let mut visible = Vec::new();

    let (diagnostics, parsed) = run_rules(&input.path, &input.source, &config);

    for diagnostic in diagnostics {
        if diagnostic.code == "SK805" {
            visible.push(diagnostic);
            continue;
        }

        let suppression_line = diagnostic.suppression_line.unwrap_or(diagnostic.line);
        if let Some(responsible) =
            suppressions.responsible_match_for(suppression_line, &diagnostic.code, None)
        {
            suppressions.mark_match(responsible);
        } else {
            visible.push(diagnostic);
        }
    }

    if parsed && config.is_enabled("SK900") {
        for suppression in suppressions.suppressions.clone() {
            let selectors = if suppression.codes.is_empty() {
                vec![None]
            } else {
                (0..suppression.codes.len()).map(Some).collect::<Vec<_>>()
            };

            for selector_index in selectors {
                if suppressions.selector_is_used(suppression.id, selector_index) {
                    continue;
                }
                if suppressions
                    .responsible_match_for(suppression.line, "SK900", Some(suppression.id))
                    .is_some()
                {
                    continue;
                }

                let selector_label = selector_index
                    .and_then(|index| suppression.codes.get(index))
                    .map(String::as_str)
                    .unwrap_or("ALL");
                let rule = rule_by_code("SK900").expect("SK900 exists");
                let source_line = input
                    .source
                    .lines()
                    .nth(suppression.line.saturating_sub(1))
                    .unwrap_or_default();
                let mut diagnostic = Diagnostic::new(
                    rule.code,
                    format!(
                        "Unused SKLint suppression selector `{selector_label}` in `{}`",
                        suppression.text
                    ),
                    input.path.display().to_string(),
                    Span::new(
                        suppression.line,
                        1,
                        suppression.line,
                        source_line.chars().count().saturating_add(1).max(1),
                    ),
                    "warning",
                );
                if let Some(replacement) =
                    unused_selector_replacement(source_line, &suppression, selector_index)
                {
                    diagnostic = diagnostic.with_fix(Fix {
                        safe: true,
                        message: format!(
                            "Remove unused SKLint suppression selector `{selector_label}`"
                        ),
                        replacement,
                        start_line: suppression.line,
                        start_column: 1,
                        end_line: suppression.line,
                        end_column: source_line.chars().count() + 1,
                    });
                }
                visible.push(diagnostic);
            }
        }
    }

    sort_diagnostics_preserving_pydoclint_order(&mut visible);

    AnalysisReport {
        diagnostics: visible,
        config,
    }
}

fn sort_diagnostics_preserving_pydoclint_order(diagnostics: &mut [Diagnostic]) {
    let pydoclint_order = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code.starts_with("SKD"))
        .cloned()
        .collect::<Vec<_>>();

    diagnostics.sort_by(|a, b| {
        (a.path.as_str(), a.line, a.column, a.code.as_str()).cmp(&(
            b.path.as_str(),
            b.line,
            b.column,
            b.code.as_str(),
        ))
    });

    // Upstream pydoclint exposes Visitor emission order, which is not always
    // numeric-code order (for example DOC107 can precede DOC103 on the same
    // function). Preserve SKLint's normal sorted diagnostic slots while
    // restoring the relative SKD sequence inside those slots.
    let mut pydoclint_order = pydoclint_order.into_iter();
    for diagnostic in diagnostics
        .iter_mut()
        .filter(|diagnostic| diagnostic.code.starts_with("SKD"))
    {
        *diagnostic = pydoclint_order
            .next()
            .expect("pydoclint diagnostic count is unchanged by sorting");
    }
}

fn is_allowed_docstring_markdown_break(lines: &[&str], idx: usize) -> bool {
    let Some((start, end)) = docstring_range_containing(lines, idx) else {
        return false;
    };
    if idx <= start || idx + 1 >= end {
        return false;
    }
    let Some(next_idx) = (idx + 1..end).find(|line_idx| !lines[*line_idx].trim().is_empty()) else {
        return false;
    };
    let current = lines[idx].trim_end_matches([' ', '\t']);
    let next = lines[next_idx];
    let next_trimmed = next.trim_start();
    if next_trimmed.is_empty() || next_trimmed.ends_with(':') {
        return false;
    }
    if next_trimmed.chars().next().is_some_and(is_cyrillic_lower) {
        return false;
    }
    indent_width(next) >= indent_width(current)
}

fn docstring_range_containing(lines: &[&str], idx: usize) -> Option<(usize, usize)> {
    let mut scan = 0usize;
    while scan < lines.len() {
        let trimmed = lines[scan].trim_start();
        let quote = if trimmed.starts_with("\"\"\"") {
            "\"\"\""
        } else if trimmed.starts_with("'''") {
            "'''"
        } else {
            scan += 1;
            continue;
        };

        if trimmed[quote.len()..].contains(quote) {
            scan += 1;
            continue;
        }

        for (end, line) in lines.iter().enumerate().skip(scan + 1) {
            if line.contains(quote) {
                if scan <= idx && idx <= end {
                    return Some((scan, end));
                }
                scan = end + 1;
                break;
            }
        }
        scan += 1;
    }
    None
}

fn indent_width(line: &str) -> usize {
    line.chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .map(|ch| if ch == '\t' { 4 } else { 1 })
        .sum()
}

fn is_cyrillic_lower(ch: char) -> bool {
    (('\u{0400}'..='\u{04FF}').contains(&ch) || ('\u{0500}'..='\u{052F}').contains(&ch))
        && ch.is_lowercase()
}

fn run_file_wide_suppression_rule(path: &Path, source: &str) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let display_path = path.display().to_string();
    let lines: Vec<&str> = source.lines().collect();
    let mut idx = 0usize;

    while idx < lines.len() {
        let trimmed = lines[idx].trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            inspect_file_wide_suppression_line(
                &mut diagnostics,
                &display_path,
                idx + 1,
                lines[idx],
            );
            idx += 1;
            continue;
        }
        break;
    }

    if let Some(end_idx) = module_docstring_end(&lines, idx) {
        idx = end_idx + 1;
        while idx < lines.len() {
            let trimmed = lines[idx].trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                inspect_file_wide_suppression_line(
                    &mut diagnostics,
                    &display_path,
                    idx + 1,
                    lines[idx],
                );
                idx += 1;
                continue;
            }
            break;
        }
    }

    diagnostics
}

fn inspect_file_wide_suppression_line(
    diagnostics: &mut Vec<Diagnostic>,
    display_path: &str,
    line_no: usize,
    line: &str,
) {
    let Some(comment_start) = line.find('#') else {
        return;
    };

    if !line[..comment_start].trim().is_empty() {
        return;
    }

    for (segment_start, segment_end, segment) in hash_comment_segments(&line[comment_start..]) {
        let Some(kind) = file_wide_suppression_kind(segment) else {
            continue;
        };
        let absolute_start = comment_start + segment_start;
        let absolute_end = comment_start + segment_end;
        let column = line[..absolute_start].chars().count() + 1;
        let segment_end_column = line[..absolute_end].chars().count() + 1;
        let replacement = remove_hash_comment_segment(line, absolute_start, absolute_end);
        diagnostics.push(
            Diagnostic::new(
                "SK805",
                format!("File-wide `{kind}` suppression is forbidden in strict mode"),
                display_path.to_string(),
                Span::new(line_no, column, line_no, segment_end_column.max(column + 1)),
                "warning",
            )
            .with_fix(Fix {
                safe: true,
                message: format!("Remove forbidden file-wide `{kind}` suppression"),
                replacement,
                start_line: line_no,
                start_column: 1,
                end_line: line_no,
                end_column: line.chars().count() + 1,
            }),
        );
    }
}

fn module_docstring_end(lines: &[&str], start_idx: usize) -> Option<usize> {
    let first = lines.get(start_idx)?.trim_start();
    let quote = triple_quote_prefix(first)?;
    let after_opening = &first[quote.len()..];
    if after_opening.contains(quote) {
        return Some(start_idx);
    }
    (start_idx + 1..lines.len()).find(|idx| lines[*idx].contains(quote))
}

fn triple_quote_prefix(trimmed: &str) -> Option<&'static str> {
    let without_prefix = trimmed
        .strip_prefix('r')
        .or_else(|| trimmed.strip_prefix('R'))
        .or_else(|| trimmed.strip_prefix('u'))
        .or_else(|| trimmed.strip_prefix('U'))
        .unwrap_or(trimmed);
    if without_prefix.starts_with("\"\"\"") {
        Some("\"\"\"")
    } else if without_prefix.starts_with("'''") {
        Some("'''")
    } else {
        None
    }
}

fn hash_comment_segments(comment: &str) -> Vec<(usize, usize, &str)> {
    let starts = comment
        .match_indices('#')
        .map(|(idx, _)| idx)
        .collect::<Vec<_>>();
    starts
        .iter()
        .enumerate()
        .map(|(position, start)| {
            let end = starts.get(position + 1).copied().unwrap_or(comment.len());
            (*start, end, &comment[*start..end])
        })
        .collect()
}

fn remove_hash_comment_segment(line: &str, start: usize, end: usize) -> String {
    let leading_indent = line
        .chars()
        .take_while(|ch| matches!(ch, ' ' | '\t'))
        .collect::<String>();
    let before = line[..start].trim_end_matches([' ', '\t']);
    let after = line[end..].trim_start_matches([' ', '\t']);

    match (before.trim().is_empty(), after.is_empty()) {
        (true, true) => String::new(),
        (true, false) => format!("{leading_indent}{after}"),
        (false, true) => before.to_string(),
        (false, false) => format!("{before}  {after}"),
    }
}

fn file_wide_suppression_kind(comment: &str) -> Option<&'static str> {
    let text = comment.trim_start().strip_prefix('#')?.trim_start();
    let text = text.split('#').next().unwrap_or(text).trim();
    let lower = text.to_ascii_lowercase();

    if is_noqa_file_suppression(&lower) {
        return Some("noqa");
    }
    if let Some(body) = lower.strip_prefix("pylint:") {
        let body = body.trim_start();
        if starts_directive_name(body, "disable") || starts_directive_name(body, "skip-file") {
            return Some("pylint");
        }
    }
    if let Some(body) = lower.strip_prefix("pyright:") {
        let body = body.trim_start();
        if body.starts_with("ignore") || contains_disabled_pyright_report(body) {
            return Some("pyright");
        }
    }
    if lower.starts_with("type: ignore") {
        return Some("type-ignore");
    }
    if let Some(body) = lower.strip_prefix("mypy:") {
        let body = body.trim_start();
        if body.contains("ignore-errors") || body.contains("disable-error-code") {
            return Some("mypy");
        }
    }
    if let Some(body) = lower.strip_prefix("pytype:") {
        let body = body.trim_start();
        if starts_directive_name(body, "disable") || starts_directive_name(body, "skip-file") {
            return Some("pytype");
        }
    }
    if lower.starts_with("pyre-ignore-all-errors") {
        return Some("pyre");
    }
    if lower
        .strip_prefix("isort:")
        .is_some_and(|body| body.trim_start().starts_with("skip_file"))
    {
        return Some("isort");
    }
    if let Some(body) = lower.strip_prefix("sklint") {
        let body = body.trim_start();
        if let Some(body) = body.strip_prefix(':') {
            let body = body.trim_start();
            if starts_directive_name(body, "noqa")
                || starts_directive_name(body, "ignore")
                || starts_directive_name(body, "disable")
            {
                return Some("sklint");
            }
        }
    }

    None
}

fn is_noqa_file_suppression(lower: &str) -> bool {
    starts_directive_name(lower, "noqa")
        || starts_directive_name(lower, "flake8: noqa")
        || starts_directive_name(lower, "ruff: noqa")
}

fn starts_directive_name(text: &str, name: &str) -> bool {
    if text == name {
        return true;
    }
    let Some(rest) = text.strip_prefix(name) else {
        return false;
    };
    rest.starts_with(':')
        || rest.starts_with('=')
        || rest.chars().next().is_some_and(char::is_whitespace)
}

fn contains_disabled_pyright_report(body: &str) -> bool {
    body.split(',').any(|part| {
        let part = part.trim();
        part.starts_with("report")
            && (part.ends_with("=false")
                || part.ends_with("=none")
                || part.ends_with("=\"none\"")
                || part.ends_with("='none'"))
    })
}

fn run_rules(path: &Path, source: &str, config: &EffectiveConfig) -> (Vec<Diagnostic>, bool) {
    let mut diagnostics = Vec::new();
    let display_path = path.display().to_string();

    if config.strict {
        diagnostics.extend(run_file_wide_suppression_rule(path, source));
    }

    if config.is_enabled(crate::path_rules::CODE) {
        diagnostics.extend(crate::path_rules::check_module(path));
    }

    if config.is_enabled("SK001") {
        let source_lines: Vec<&str> = source.lines().collect();
        for (idx, line) in source_lines.iter().enumerate() {
            let line_no = idx + 1;
            let trimmed = line.trim_end_matches([' ', '\t']);
            if trimmed.len() != line.len() {
                let trailing = &line[trimmed.len()..];
                if trailing == "  " && is_allowed_docstring_markdown_break(&source_lines, idx) {
                    continue;
                }
                let start_column = trimmed.chars().count() + 1;
                let end_column = line.chars().count() + 1;
                diagnostics.push(
                    Diagnostic::new(
                        "SK001",
                        "Trailing spaces or tabs are not allowed",
                        display_path.clone(),
                        Span::new(line_no, start_column, line_no, end_column),
                        "information",
                    )
                    .with_fix(Fix {
                        safe: true,
                        message: "Remove trailing whitespace".to_string(),
                        replacement: String::new(),
                        start_line: line_no,
                        start_column,
                        end_line: line_no,
                        end_column,
                    }),
                );
            }
        }
    }

    if config.is_enabled("SK101") {
        // Share the lexer used by SKLint suppressions: a `#` inside a Python
        // string literal is not the beginning of a real comment.
        let comment_starts = python_comment_starts(source);
        for (idx, line) in source.lines().enumerate() {
            if let Some(comment_idx) = comment_starts.get(idx).copied().flatten() {
                let comment = &line[comment_idx..];
                if let Some(todo_idx) = comment.to_ascii_lowercase().find("todo") {
                    let line_no = idx + 1;
                    // `find` returns a byte offset; diagnostic columns count
                    // Unicode scalar values, including non-ASCII comment text.
                    let column = line[..comment_idx].chars().count()
                        + comment[..todo_idx].chars().count()
                        + 1;
                    diagnostics.push(Diagnostic::new(
                        "SK101",
                        "TODO comments are not allowed in strict mode",
                        display_path.clone(),
                        Span::new(line_no, column, line_no, column + 4),
                        "warning",
                    ));
                }
            }
        }
    }

    let ast = PythonAst::parse(source, &display_path);
    let parsed = ast.is_ok();
    match ast {
        Ok(ast) => {
            if config.is_enabled("SK512") {
                diagnostics.extend(crate::strong_cycles::check(&ast, source, &display_path, config.strong_cycle_fixes));
            }
            if config.is_enabled("SK513") {
                diagnostics.extend(crate::weak_references::check(&ast, source, &display_path));
            }
            if config.is_enabled("SK511") {
                diagnostics.extend(crate::lazy_imports::check(ast, source, &display_path));
            }
        }
        Err(_) => match cpython_syntax_status(source) {
            SyntaxOracleStatus::Valid if config.is_enabled("SK902") => diagnostics.push(
                Diagnostic::new(
                    "SK902",
                    "Python syntax is valid, but SKLint's embedded parser cannot provide full AST analysis for this file",
                    display_path.clone(),
                    Span::new(1, 1, 1, 1),
                    "warning",
                ),
            ),
            SyntaxOracleStatus::Unavailable if config.is_enabled("SK903") => diagnostics.push(
                Diagnostic::new(
                    "SK903",
                    "SKLint's embedded parser cannot parse this file and no compatible external syntax oracle was available to determine whether the source is valid",
                    display_path.clone(),
                    Span::new(1, 1, 1, 1),
                    "warning",
                ),
            ),
            _ => {}
        },
    }

    diagnostics.extend(run_comment_rules(path, source, config));
    diagnostics.extend(run_blank_line_rules(path, source, config));
    diagnostics.extend(run_docstring_rules(path, source, config));
    diagnostics.extend(run_docstring_presence_rules(path, source, config));
    diagnostics.extend(run_pydoclint_rules(path, source, config));
    diagnostics.extend(run_dynamic_attribute_rules(path, source, config));
    diagnostics.extend(run_magic_constant_rule(path, source, config));
    diagnostics.extend(run_syntax_rules(path, source, config));

    (diagnostics, parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn input(source: &str) -> AnalysisInput {
        AnalysisInput {
            path: PathBuf::from("example.py"),
            source: source.to_string(),
            vscode_config: VscodeConfig::default(),
        }
    }

    #[test]
    fn sk101_ignores_hash_and_todo_inside_python_string_literals() {
        let report = analyze(input(
            r###"# sklint: strict
single = '# TODO: inside string'
double = "# TODO: inside string"
raw = r"# TODO: inside raw string"
formatted = f"# TODO: inside f-string"
multiline = """
# TODO: inside triple-quoted text
"""
"###,
        ));
        assert!(report.diagnostics.iter().all(|d| d.code != "SK101"));
    }

    #[test]
    fn sk101_reports_real_todo_comment_after_quoted_hash_with_unicode_column() {
        let line = "value = '# TODO: string'  # пояснение TODO: real";
        let report = analyze(input(&format!("# sklint: strict\n{line}\n")));
        let warnings = report
            .diagnostics
            .iter()
            .filter(|d| d.code == "SK101")
            .collect::<Vec<_>>();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].line, 2);
        let byte_offset = line.rfind("TODO").expect("real TODO");
        assert_eq!(warnings[0].column, line[..byte_offset].chars().count() + 1);
    }

    #[test]
    fn sk101_is_strict_only_and_respects_noqa() {
        let ordinary = analyze(input("value = 1  # TODO: ordinary mode\n"));
        assert!(ordinary.diagnostics.iter().all(|d| d.code != "SK101"));

        let suppressed = analyze(input(
            "# sklint: strict\nvalue = 1  # TODO: real  # noqa: SK101\n",
        ));
        assert!(suppressed.diagnostics.iter().all(|d| d.code != "SK101"));
        assert!(suppressed.diagnostics.iter().all(|d| d.code != "SK900"));

        let unsuppressed = analyze(input("# sklint: strict\nvalue = 1  # TODO: real\n"));
        assert_eq!(
            unsuppressed
                .diagnostics
                .iter()
                .filter(|d| d.code == "SK101")
                .count(),
            1
        );
    }

    #[test]
    fn valid_but_unparsed_python_never_silently_goes_green() {
        // Match/case is supported by RustPython, so use a syntax fragment that
        // only exercises this contract when the local CPython accepts it and
        // the embedded parser does not. Common PEP 701 is handled by the
        // compatibility rewrite and therefore should not emit SK902.
        let source = "value = f\"{data[\"key\"]}\"\n";
        let report = analyze(input(source));
        assert!(!report.diagnostics.iter().any(|diag| diag.code == "SK902"));
    }

    #[test]
    fn pep810_full_ast_keeps_numeric_negative_for_both_import_forms() {
        for import in [
            "from collections.abc import Callable",
            "import collections.abc",
        ] {
            for prefix in ["", "lazy "] {
                for (value, expected) in [("_RESULT", 0), ("41", 1)] {
                    let source = format!("# sklint: strict\n{prefix}{import}\n__all__ = (\"invoke\",)\n_RESULT = 37\ndef invoke(callback) -> int:\n    callback()\n    return int({value})\n");
                    let report = analyze(input(&source));
                    assert!(
                        !report
                            .diagnostics
                            .iter()
                            .any(|d| matches!(d.code.as_str(), "SK902" | "SK903")),
                        "{source}: {:?}",
                        report.diagnostics
                    );
                    let numeric: Vec<_> = report
                        .diagnostics
                        .iter()
                        .filter(|d| d.code == "SK901")
                        .collect();
                    assert_eq!(numeric.len(), expected, "{source}");
                    if expected != 0 {
                        assert_eq!(numeric[0].line, 7);
                        assert_eq!(numeric[0].column, 16);
                    }
                }
            }
        }
    }

    #[test]
    fn triple_nested_pep701_keeps_file_level_ast_rules_active() {
        let report = analyze(input(
            r#"# sklint: strict
from dataclasses import dataclass

@dataclass
class Data:
    """Data."""
    x: int

def render(value: int) -> str:
    if value == 999:
        value += 1
    return f"{str(f"middle {f"inner {value}"}")}"
"#,
        ));
        assert!(!report.diagnostics.iter().any(|diag| diag.code == "SK902"));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SK901"));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SK619"));
    }

    #[test]
    fn pydoclint_diagnostics_preserve_upstream_emission_order() {
        let report = analyze(input(
            r#"# sklint: strict
def f(a, b: int):
    """Summary.

    Args:
        a (str): A.
        c (int): C.
    """
    pass
"#,
        ));
        let codes = report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code.starts_with("SKD"))
            .map(|diagnostic| diagnostic.code.as_str())
            .collect::<Vec<_>>();
        let pos_107 = codes
            .iter()
            .position(|code| *code == "SKD107")
            .expect("SKD107");
        let pos_103 = codes
            .iter()
            .position(|code| *code == "SKD103")
            .expect("SKD103");
        assert!(pos_107 < pos_103, "upstream emits DOC107 before DOC103");
    }

    #[test]
    fn finds_trailing_whitespace() {
        let report = analyze(input("x = 1  \n"));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SK001"));
    }

    #[test]
    fn trailing_whitespace_is_information_level() {
        let report = analyze(input("x = 1  \n"));
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|diag| diag.code == "SK001")
            .expect("SK001 exists");
        assert_eq!(diagnostic.level, "information");
    }

    #[test]
    fn noqa_suppresses_and_is_not_unused() {
        let report = analyze(input("x = 1  # noqa: SK001  \n"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK001"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK900"));
    }

    #[test]
    fn foreign_t201_noqa_does_not_suppress_sk201() {
        let report = analyze(input("print('debug')  # noqa: T201\n"));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SK201"));
    }

    #[test]
    fn sk201_noqa_still_suppresses_print_rule() {
        let report = analyze(input("print('debug')  # noqa: SK201\n"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK201"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK900"));
    }

    #[test]
    fn sk516_and_sk900_share_suppression_usage() {
        let root = std::env::temp_dir().join(format!("sklint-module-rules-{}", std::process::id()));
        fs::create_dir_all(root.join("serial")).unwrap();
        fs::write(root.join("pyproject.toml"), "").unwrap();
        let source = "VALUE = 1  # noqa: SK516, SK001, F401".to_owned();

        for extension in ["py", "pyi"] {
            let path = root.join(format!("serial/serial_socket.{extension}"));
            let report = analyze(AnalysisInput {
                path: path.clone(),
                source: source.clone(),
                vscode_config: VscodeConfig::default(),
            });
            assert!(report.diagnostics.iter().all(|d| d.code != "SK516"));
            let unused: Vec<_> = report
                .diagnostics
                .iter()
                .filter(|d| d.code == "SK900")
                .collect();
            assert_eq!(unused.len(), 1);
            assert!(unused[0].message.contains("`SK001`"));
            let formatted =
                crate::formatter::format_source(path, source.clone(), VscodeConfig::default());
            assert_eq!(formatted.source, "VALUE = 1  # noqa: SK516, F401");

            let renamed = root.join(format!("serial/socket.{extension}"));
            let formatted =
                crate::formatter::format_source(renamed, formatted.source, VscodeConfig::default());
            assert_eq!(formatted.source, "VALUE = 1  # noqa: F401");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sk900_does_not_claim_a_suppression_is_unused_when_syntax_cannot_be_analyzed() {
        let report = analyze(input("def broken(  # noqa: SK515\n"));
        assert!(report.diagnostics.iter().all(|d| d.code != "SK900"));
    }

    #[test]
    fn sk900_reports_only_redundant_selector_and_offers_safe_fix() {
        let report = analyze(input("x=1  # noqa: E501, SK4, SK401\n"));
        let unused = report
            .diagnostics
            .iter()
            .filter(|diag| diag.code == "SK900")
            .collect::<Vec<_>>();
        assert_eq!(unused.len(), 1);
        assert!(unused[0].message.contains("SK4"));
        let fix = unused[0].fix.as_ref().expect("safe selective fix");
        assert!(fix.safe);
        assert_eq!(fix.replacement, "x=1  # noqa: E501, SK401");
    }

    #[test]
    fn sk900_safe_fix_never_tokenizes_noqa_reason_as_selectors() {
        let cases = [
            ("x = 1  # noqa: SK001 -- protocol reason\n", "x = 1"),
            (
                "x = 1  # noqa: SK001, BLE001, S110 -- intentional boundary\n",
                "x = 1  # noqa: BLE001, S110 -- intentional boundary",
            ),
            (
                "x = 1  # noqa: BLE001, SK001, S110 -- intentional boundary\n",
                "x = 1  # noqa: BLE001, S110 -- intentional boundary",
            ),
            (
                "x = 1  # noqa: BLE001, S110, SK001 -- intentional boundary\n",
                "x = 1  # noqa: BLE001, S110 -- intentional boundary",
            ),
        ];

        for (source, expected) in cases {
            let report = analyze(input(source));
            let unused = report
                .diagnostics
                .iter()
                .find(|diag| diag.code == "SK900")
                .expect("SK900");
            let fix = unused.fix.as_ref().expect("safe fix");
            assert!(fix.safe);
            assert_eq!(fix.replacement, expected);

            let second = analyze(input(&format!("{}\n", fix.replacement)));
            assert!(
                second.diagnostics.iter().all(|diag| diag.code != "SK900"),
                "second pass must not leave malformed SKLint suppressions: {}",
                fix.replacement
            );
        }
    }

    #[test]
    fn sk901_multiline_statement_scope_suppresses_nested_diagnostics_from_first_line() {
        let report = analyze(input(
            "# sklint: strict\nfirst = Vector3(  # noqa: SK901 -- intentional vector\n    11,\n    12,\n    13,\n)\nsecond = runtime_call(99)\n",
        ));
        let sk901 = report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "SK901")
            .collect::<Vec<_>>();
        assert_eq!(sk901.len(), 1);
        assert_eq!(sk901[0].line, 7, "sibling statement must remain active");
        assert!(report
            .diagnostics
            .iter()
            .all(|diagnostic| { diagnostic.code != "SK900" || diagnostic.line != 2 }));
    }

    #[test]
    fn sk901_multiline_statement_scope_accepts_closing_line_and_nested_runtime_call() {
        let report = analyze(input(
            "# sklint: strict\nexpected = build_expected(\n    Vector3(11, 12, 13),\n    runtime_call(timeout = 99),\n)  # noqa: SK901 -- intentional complete fixture\n",
        ));
        assert!(report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "SK901"));
        assert!(report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "SK900"));
    }

    #[test]
    fn sk901_statement_scope_covers_multiline_literal_container_fixture() {
        let report = analyze(input(
            "# sklint: strict\nfixture = consume(  # noqa: SK901 -- intentional structured fixture\n    [left * 123],\n    {\"x\": right * 456},\n    (top * 789,),\n)\n",
        ));
        assert!(report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "SK901"));
        assert!(report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "SK900"));
    }

    #[test]
    fn sk901_statement_scope_keeps_middle_line_noqa_line_local() {
        let report = analyze(input(
            "# sklint: strict\nvalue = Vector3(\n    11,  # noqa: SK901 -- only this component\n    12,\n)\n",
        ));
        let sk901 = report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "SK901")
            .collect::<Vec<_>>();
        assert_eq!(sk901.len(), 1);
        assert_eq!(sk901[0].line, 4);
        assert!(report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "SK900"));
    }

    #[test]
    fn sk901_statement_scope_reports_unused_and_never_becomes_function_scope() {
        let unused = analyze(input(
            "# sklint: strict\nvalue = Vector3(  # noqa: SK901 -- no magic values here\n    0,\n    1,\n)\n",
        ));
        assert!(unused
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "SK900" && diagnostic.line == 2));

        let compound = analyze(input(
            "# sklint: strict\ndef check():  # noqa: SK901 -- must stay line-local\n    return runtime_call(99)\n",
        ));
        assert!(compound
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "SK901" && diagnostic.line == 3));
        assert!(compound
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "SK900" && diagnostic.line == 2));
    }

    #[test]
    fn used_catch_all_suppression_is_not_reported_unused() {
        let report = analyze(input("x=1  # sklint: ignore\n"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK401"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK900"));
    }

    #[test]
    fn unused_noqa_is_reported() {
        let report = analyze(input("x = 1  # noqa: SK001\n"));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SK900"));
    }

    #[test]
    fn docstring_suppression_uses_closing_line() {
        let report = analyze(input(
            "def f():\n    \"\"\"Function loads value.\"\"\"  # noqa: SK604, SK612, SK603, SK613\n    ...\n",
        ));
        assert!(report
            .diagnostics
            .iter()
            .all(|diag| !diag.code.starts_with("SK6")));
    }

    #[test]
    fn doc_prefix_noqa_on_docstring_closing_line_suppresses_skd203() {
        let report = analyze(input(
            r#"# sklint: strict
def f() -> int:
    """Summary.

    Returns:
        str: Value.
    """  # noqa: DOC2
    return 1
"#,
        ));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SKD203"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK900"));
    }

    #[test]
    fn explanatory_prefix_noqa_on_docstring_closing_line_matches_upstream() {
        let report = analyze(input(
            r#"# sklint: strict
def funcDocstringComment(arg1: int, arg2: int) -> None:
    """Demonstrate docstring comment suppression.

    Args:
        arg1 (int): Documented argument.

    """  # explanation noqa: doc101, doc103, F401 trailing words
    pass
"#,
        ));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SKD101"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SKD103"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK900"));
    }

    #[test]
    fn bare_noqa_on_docstring_closing_line_does_not_suppress_skd203() {
        let report = analyze(input(
            r#"# sklint: strict
def f() -> int:
    """Summary.

    Returns:
        str: Value.
    """  # noqa
    return 1
"#,
        ));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SKD203"));
    }

    #[test]
    fn sk001_allows_intentional_docstring_markdown_break() {
        let report = analyze(input(
            r#"def f():
    """
    Описание

    Returns:
        tuple[int, int]: первое значение
            Второе значение
    """
    pass
"#,
        ));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK001"));
    }

    #[test]
    fn sk001_reports_two_spaces_before_lowercase_continuation() {
        let source = r#"def f():
    """
    Описание

    Returns:
        tuple[int, int]: первое значение{two_spaces}
            второе значение
    """
    pass
"#
        .replace("{two_spaces}", "  ");
        let report = analyze(input(&source));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SK001"));
    }

    #[test]
    fn noqa_after_existing_comment_suppresses_diagnostic() {
        let report = analyze(input("x=1  # pyright: ignore[reportAny]  # noqa: SK401\n"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK401"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK900"));
    }

    #[test]
    fn sklint_ignore_after_existing_comment_suppresses_diagnostic() {
        let report = analyze(input(
            "x=1  # pyright: ignore[reportAny]  # sklint: ignore SK401\n",
        ));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK401"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK900"));
    }

    #[test]
    fn noqa_text_inside_docstring_does_not_suppress_docstring_diagnostic() {
        let report = analyze(input(
            r#"def f():
    """
    описание.  # noqa: SK617
    """

    pass
"#,
        ));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SK617"));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK900"));
    }

    #[test]
    fn configured_assertion_helpers_are_loaded_from_project_pyproject() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("sklint-assertion-helper-config-{unique}"));
        fs::create_dir_all(&root).expect("create temp project");
        fs::write(
            root.join("pyproject.toml"),
            "[tool.sklint]\nselect = [\"SK901\"]\nassertion_helpers = [\"verify\", \"verify_*\"]\n",
        )
        .expect("write pyproject");
        let path = root.join("example.py");
        let source = "result = 1\nverify_equal(result, 123)\nverify(result == 456)\nordinary(result, 789)\nverify_equal(result, runtime_call(timeout = 123))\n";
        fs::write(&path, source).expect("write source");

        let report = analyze(AnalysisInput {
            path,
            source: source.to_string(),
            vscode_config: VscodeConfig::default(),
        });
        let sk901 = report
            .diagnostics
            .iter()
            .filter(|diag| diag.code == "SK901")
            .collect::<Vec<_>>();
        assert_eq!(sk901.len(), 2);
        assert_eq!(sk901[0].line, 4);
        assert_eq!(sk901[1].line, 5);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn strict_rule_can_be_enabled_from_inline_config() {
        let report = analyze(input("# sklint: strict\n# TODO: fix me\n"));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SK101"));
    }

    #[test]
    fn strict_mode_reports_top_level_global_suppressions() {
        let report = analyze(input(
            "# sklint: strict\n# pylint: disable=missing-module-docstring\n# ruff: noqa: F401\n# pyright: reportPrivateUsage=false\n# type: ignore\n# mypy: ignore-errors\n# sklint: ignore=SK804\nvalue = 1\n",
        ));
        let count = report
            .diagnostics
            .iter()
            .filter(|diag| diag.code == "SK805")
            .count();
        assert_eq!(count, 6);
    }

    #[test]
    fn strict_mode_reports_global_suppression_after_module_docstring() {
        let report = analyze(input(
            "# sklint: strict\n\"\"\"Описание модуля.\"\"\"\n# flake8: noqa\nfrom x import y\n",
        ));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SK805"));
    }

    #[test]
    fn non_strict_mode_does_not_report_global_suppressions() {
        let report = analyze(input(
            "# pylint: disable=missing-module-docstring\nvalue = 1\n",
        ));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK805"));
    }

    #[test]
    fn strict_mode_does_not_report_local_line_suppressions() {
        let report = analyze(input(
            "# sklint: strict\nvalue=1  # noqa: E225\n# локальный комментарий\n# pyright: strict\n",
        ));
        assert!(report.diagnostics.iter().all(|diag| diag.code != "SK805"));
    }

    #[test]
    fn strict_mode_global_sklint_noqa_cannot_hide_sk805() {
        let report = analyze(input("# sklint: strict\n# sklint: noqa\nvalue = 1\n"));
        assert!(report.diagnostics.iter().any(|diag| diag.code == "SK805"));
    }
    #[test]
    fn sk805_safe_fix_removes_only_forbidden_segment() {
        let report = analyze(input(
            "# sklint: strict\n# ordinary context  # ruff: noqa: F401\nvalue = 1\n",
        ));
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|diag| diag.code == "SK805")
            .expect("SK805");
        let fix = diagnostic.fix.as_ref().expect("safe fix");
        assert!(fix.safe);
        assert_eq!(fix.replacement, "# ordinary context");
    }

    #[test]
    fn sk805_safe_fix_preserves_comment_after_suppression() {
        let report = analyze(input(
            "# sklint: strict\n# ruff: noqa: F401  # ordinary context\nvalue = 1\n",
        ));
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|diag| diag.code == "SK805")
            .expect("SK805");
        assert_eq!(
            diagnostic.fix.as_ref().expect("safe fix").replacement,
            "# ordinary context"
        );
    }
}
