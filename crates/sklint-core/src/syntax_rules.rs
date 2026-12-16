use crate::config::{name_matches_pattern, EffectiveConfig};
use crate::diagnostic::{Diagnostic, Fix, Span};
use crate::identifier::{is_identifier_continue, is_identifier_start};
use crate::python_ast::{expression_text, PythonAst};
use rustpython_ast::Visitor;
use rustpython_parser::ast::{self, Expr, Stmt};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

#[derive(Debug, Clone)]
struct LineInfo {
    no: usize,
    text: String,
    code: String,
    indent: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DefKind {
    Class,
    Function,
}

#[derive(Debug, Clone)]
struct DefInfo {
    kind: DefKind,
    name: String,
    start: usize,
    end: usize,
    indent: usize,
    parent: Option<usize>,
}

pub fn run_syntax_rules(path: &Path, source: &str, config: &EffectiveConfig) -> Vec<Diagnostic> {
    let display_path = path.display().to_string();
    let lines = line_infos(source);
    let defs = parse_defs(&lines);
    let mut diagnostics = Vec::new();

    if config.is_enabled("SK201") {
        run_print_statement(&display_path, &lines, &mut diagnostics);
    }
    if config.is_enabled("SK401") {
        run_assignment_spacing(&display_path, &lines, &mut diagnostics);
    }
    if config.is_enabled("SK403") {
        run_multiline_bracket_layout(&display_path, &lines, &mut diagnostics);
    }
    if config.is_enabled("SK404") {
        run_trailing_comma(&display_path, &lines, &mut diagnostics);
    }
    if config.is_enabled("SK502") {
        run_from_import_only(&display_path, source, &lines, &mut diagnostics);
    }
    if config.is_enabled("SK503") {
        run_os_name(&display_path, &lines, &mut diagnostics);
    }
    if config.is_enabled("SK504") {
        run_sys_platform_import(&display_path, source, &lines, &mut diagnostics);
    }
    if config.is_enabled("SK505") {
        run_definition_order(&display_path, &lines, &defs, &mut diagnostics);
    }
    if config.is_enabled("SK509") {
        run_special_method_order(&display_path, &defs, &mut diagnostics);
    }
    if config.is_enabled("SK506") {
        run_try_blocks(&display_path, &lines, &defs, config, &mut diagnostics);
    }
    if config.is_enabled("SK510") {
        run_contextlib_suppress(&display_path, &lines, &mut diagnostics);
    }
    if config.is_enabled("SK507") {
        run_raise_hot_path(&display_path, &lines, &defs, &mut diagnostics);
    }
    if config.is_enabled("SK508") {
        run_future_annotations_import(&display_path, source, &lines, &mut diagnostics);
    }
    let evaluation_ast = (config.is_enabled("SK801") || config.is_enabled("SK802"))
        .then(|| PythonAst::parse(source, &display_path).ok())
        .flatten();
    if config.is_enabled("SK801") {
        if let Some(ast) = &evaluation_ast {
            run_inline_temp_variable(&display_path, &lines, &defs, ast, &mut diagnostics);
        }
    }
    if config.is_enabled("SK802") {
        if let Some(ast) = &evaluation_ast {
            run_return_ternary(&display_path, source, &lines, ast, &mut diagnostics);
        }
    }
    if config.is_enabled("SK803") {
        run_loop_comprehension(&display_path, &lines, &mut diagnostics);
    }
    if config.is_enabled("SK804") {
        run_all_tuple(&display_path, source, &lines, &defs, &mut diagnostics);
    }

    diagnostics
}

fn line_infos(source: &str) -> Vec<LineInfo> {
    let raw_lines: Vec<&str> = source.split('\n').collect();
    let code_lines = mask_non_code(source);
    let mut lines: Vec<LineInfo> = raw_lines
        .into_iter()
        .enumerate()
        .map(|(idx, raw)| {
            let text = raw.strip_suffix('\r').unwrap_or(raw).to_string();
            let code = code_lines
                .get(idx)
                .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
                .unwrap_or_default();
            let indent = indent_width(&text);
            LineInfo {
                no: idx + 1,
                text,
                code,
                indent,
            }
        })
        .collect();
    if source.ends_with('\n') {
        lines.pop();
    }
    lines
}

fn mask_non_code(source: &str) -> Vec<String> {
    let mut out = String::with_capacity(source.len());
    let bytes = source.as_bytes();
    let mut idx = 0usize;
    let mut quote: Option<u8> = None;
    let mut triple_quote: Option<u8> = None;
    let mut escape = false;

    while idx < bytes.len() {
        let ch = bytes[idx];

        if let Some(q) = triple_quote {
            if ch == b'\n' {
                out.push('\n');
                idx += 1;
                continue;
            }
            if idx + 2 < bytes.len()
                && bytes[idx] == q
                && bytes[idx + 1] == q
                && bytes[idx + 2] == q
            {
                out.push_str("   ");
                idx += 3;
                triple_quote = None;
                continue;
            }
            out.push(' ');
            idx += 1;
            continue;
        }

        if let Some(q) = quote {
            if ch == b'\n' {
                out.push('\n');
                if escape {
                    escape = false;
                } else {
                    quote = None;
                }
                idx += 1;
                continue;
            }
            if escape {
                escape = false;
            } else if ch == b'\\' {
                escape = true;
            } else if ch == q {
                quote = None;
            }
            out.push(' ');
            idx += 1;
            continue;
        }

        match ch {
            b'#' => {
                while idx < bytes.len() && bytes[idx] != b'\n' {
                    out.push(' ');
                    idx += 1;
                }
            }
            b'\'' | b'"' => {
                if idx + 2 < bytes.len() && bytes[idx + 1] == ch && bytes[idx + 2] == ch {
                    out.push_str("   ");
                    idx += 3;
                    triple_quote = Some(ch);
                } else {
                    out.push('_');
                    idx += 1;
                    quote = Some(ch);
                    escape = false;
                }
            }
            _ if ch.is_ascii() => {
                out.push(ch as char);
                idx += 1;
            }
            _ => {
                let unicode = source[idx..]
                    .chars()
                    .next()
                    .expect("idx always points to a UTF-8 character boundary");
                out.push(unicode);
                idx += unicode.len_utf8();
            }
        }
    }

    out.split('\n').map(ToString::to_string).collect()
}

fn strip_comment_and_strings(line: &str) -> String {
    mask_non_code(line).into_iter().next().unwrap_or_default()
}

fn parse_defs(lines: &[LineInfo]) -> Vec<DefInfo> {
    let mut defs = Vec::new();
    for line in lines {
        let trimmed = line.code.trim_start();
        let kind_name = if trimmed.starts_with("class ") {
            parse_name_after_keyword(trimmed, "class ").map(|name| (DefKind::Class, name))
        } else if trimmed.starts_with("def ") {
            parse_name_after_keyword(trimmed, "def ").map(|name| (DefKind::Function, name))
        } else if trimmed.starts_with("async def ") {
            parse_name_after_keyword(trimmed, "async def ").map(|name| (DefKind::Function, name))
        } else {
            None
        };
        let Some((kind, name)) = kind_name else {
            continue;
        };
        let end = block_end(lines, line.no, line.indent);
        defs.push(DefInfo {
            kind,
            name,
            start: line.no,
            end,
            indent: line.indent,
            parent: None,
        });
    }
    for idx in 0..defs.len() {
        let start = defs[idx].start;
        let indent = defs[idx].indent;
        defs[idx].parent = (0..defs.len())
            .filter(|candidate| *candidate != idx)
            .filter(|candidate| defs[*candidate].start < start && start <= defs[*candidate].end)
            .filter(|candidate| defs[*candidate].indent < indent)
            .max_by_key(|candidate| defs[*candidate].indent);
    }
    defs
}

fn parse_name_after_keyword(trimmed: &str, keyword: &str) -> Option<String> {
    let rest = trimmed.strip_prefix(keyword)?.trim_start();
    let name: String = rest
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
        .collect();
    (!name.is_empty()).then_some(name)
}

fn block_end(lines: &[LineInfo], start: usize, indent: usize) -> usize {
    let header_end = header_end_line(lines, start);
    let mut end = lines.len();
    for line_no in header_end + 1..=lines.len() {
        let line = &lines[line_no - 1];
        if line.text.trim().is_empty() {
            continue;
        }
        if line.indent <= indent {
            end = line_no - 1;
            break;
        }
    }
    end
}

fn header_end_line(lines: &[LineInfo], start: usize) -> usize {
    let mut depth = 0usize;
    for line_no in start..=lines.len() {
        let code = &lines[line_no - 1].code;
        for ch in code.chars() {
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        if depth == 0 && code.trim_end().ends_with(':') {
            return line_no;
        }
    }
    start
}

fn indent_width(line: &str) -> usize {
    line.chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .map(|ch| if ch == '\t' { 4 } else { 1 })
        .sum()
}

fn run_print_statement(display_path: &str, lines: &[LineInfo], diagnostics: &mut Vec<Diagnostic>) {
    for line in lines {
        if !line.code.contains("print") || is_inside_main_block(line, lines) {
            continue;
        }
        let mut start = 0usize;
        while let Some(pos) = line.code[start..].find("print") {
            let byte = start + pos;
            let before = char_before(&line.code, byte);
            let after = line.code[byte + "print".len()..].trim_start();
            if before.is_none_or(|ch| !is_identifier_continue(ch) && ch != '.')
                && after.starts_with('(')
            {
                let col = byte_to_column(&line.text, byte);
                diagnostics.push(Diagnostic::new(
                    "SK201",
                    "print calls are forbidden outside if __name__ == \"__main__\" blocks",
                    display_path,
                    Span::new(line.no, col, line.no, col + "print".len()),
                    "warning",
                ));
            }
            start = byte + "print".len();
        }
    }
}

fn is_inside_main_block(line: &LineInfo, lines: &[LineInfo]) -> bool {
    lines
        .iter()
        .take(line.no.saturating_sub(1))
        .rev()
        .filter(|candidate| !candidate.code.trim().is_empty())
        .filter(|candidate| candidate.indent < line.indent)
        .any(|candidate| {
            is_main_guard(candidate.text.trim_start())
                && lines[candidate.no..line.no.saturating_sub(1)]
                    .iter()
                    .filter(|inner| !inner.code.trim().is_empty())
                    .all(|inner| inner.indent > candidate.indent)
        })
}

fn is_main_guard(trimmed: &str) -> bool {
    let compact: String = trimmed.chars().filter(|ch| !ch.is_whitespace()).collect();
    compact.starts_with("if__name__==\"__main__\":")
        || compact.starts_with("if__name__=='__main__':")
}

fn run_assignment_spacing(
    display_path: &str,
    lines: &[LineInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    for line in lines {
        for (byte_idx, ch) in line.code.char_indices() {
            if ch != '='
                || line.text.as_bytes().get(byte_idx) != Some(&b'=')
                || is_assignment_exception(&line.code, byte_idx)
            {
                continue;
            }
            let before = char_before(&line.code, byte_idx);
            let after = line.code[byte_idx + 1..].chars().next();
            if after.is_none_or(|item| item.is_whitespace())
                && after_code_is_empty(&line.code, byte_idx + 1)
            {
                continue;
            }
            if before.is_some_and(|item| item.is_whitespace())
                && after.is_some_and(|item| item.is_whitespace())
            {
                continue;
            }
            let col = byte_to_column(&line.text, byte_idx);
            let new_line = normalize_operator_on_line(&line.text, byte_idx, 1, "=");
            diagnostics.push(
                Diagnostic::new(
                    "SK401",
                    "Assignment operators must have spaces on both sides",
                    display_path,
                    Span::new(line.no, col, line.no, col + 1),
                    "warning",
                )
                .with_fix(Fix {
                    safe: true,
                    message: "Normalize spaces around =".to_string(),
                    replacement: new_line,
                    start_line: line.no,
                    start_column: 1,
                    end_line: line.no,
                    end_column: line.text.chars().count() + 1,
                }),
            );
        }
    }
}

fn is_assignment_exception(code: &str, idx: usize) -> bool {
    let before = char_before(code, idx);
    let after = code[idx + 1..].chars().next();
    matches!(
        before,
        Some('!' | '=' | '<' | '>' | ':' | '+' | '-' | '*' | '/' | '%' | '@' | '&' | '|' | '^')
    ) || matches!(after, Some('='))
}

fn after_code_is_empty(code: &str, idx: usize) -> bool {
    code[idx..].trim().is_empty()
}

fn normalize_operator_on_line(line: &str, op_idx: usize, op_len: usize, op: &str) -> String {
    let mut start = op_idx;
    while start > 0 {
        let prev_start = previous_char_start(line, start).unwrap_or(start);
        let prev = line[prev_start..start].chars().next().unwrap_or(' ');
        if prev.is_whitespace() {
            start = prev_start;
        } else {
            break;
        }
    }
    let mut end = op_idx + op_len;
    while end < line.len() {
        let next = line[end..].chars().next().unwrap_or(' ');
        if next.is_whitespace() {
            end += next.len_utf8();
        } else {
            break;
        }
    }
    let mut out = String::new();
    out.push_str(&line[..start]);
    out.push(' ');
    out.push_str(op);
    out.push(' ');
    out.push_str(&line[end..]);
    out
}

fn previous_char_start(text: &str, idx: usize) -> Option<usize> {
    text[..idx].char_indices().last().map(|(pos, _)| pos)
}

fn char_before(text: &str, idx: usize) -> Option<char> {
    previous_char_start(text, idx).and_then(|pos| text[pos..idx].chars().next())
}

fn run_multiline_bracket_layout(
    display_path: &str,
    lines: &[LineInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut stack: Vec<(char, usize, usize)> = Vec::new();
    for line in lines {
        let trimmed = line.code.trim();
        if let Some((_, open_line, _)) = stack.last().copied() {
            if line.no > open_line && !trimmed.is_empty() && !is_pure_closer(trimmed) {
                if let Some((item_start, item_end)) =
                    first_extra_item_after_top_level_comma(&line.code)
                {
                    let col_start = byte_to_column(&line.text, item_start);
                    let col_end = byte_to_column(&line.text, item_end);
                    let mut diagnostic = Diagnostic::new(
                        "SK403",
                        "Multiline bracket items must be placed one per line",
                        display_path,
                        Span::new(line.no, col_start, line.no, col_end),
                        "warning",
                    );
                    if let Some(replacement) = split_comma_items_preserving_indent(&line.text) {
                        diagnostic = diagnostic.with_fix(Fix {
                            safe: false,
                            message: "Split multiline bracket items (manual review required)"
                                .to_string(),
                            replacement,
                            start_line: line.no,
                            start_column: 1,
                            end_line: line.no,
                            end_column: line.text.chars().count() + 1,
                        });
                    }
                    diagnostics.push(diagnostic);
                }
            }
        }
        update_bracket_stack(&mut stack, &line.code, line.no, line.indent);
    }
}

fn is_pure_closer(trimmed: &str) -> bool {
    matches!(trimmed, ")" | "]" | "}" | ")," | "]," | "},")
}

fn first_extra_item_after_top_level_comma(code: &str) -> Option<(usize, usize)> {
    if is_comprehension_clause_line(code) || contains_comprehension_clause(code) {
        return None;
    }
    let mut depth = 0usize;
    for (idx, ch) in code.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let mut start = idx + ch.len_utf8();
                while start < code.len() {
                    let next = code[start..].chars().next()?;
                    if next.is_whitespace() {
                        start += next.len_utf8();
                    } else {
                        break;
                    }
                }
                if start >= code.len() {
                    return None;
                }
                let first = code[start..].chars().next()?;
                if matches!(first, ')' | ']' | '}') {
                    return None;
                }
                let mut end = start;
                let mut inner_depth = 0usize;
                while end < code.len() {
                    let next = code[end..].chars().next()?;
                    match next {
                        '(' | '[' | '{' => inner_depth += 1,
                        ')' | ']' | '}' if inner_depth > 0 => inner_depth -= 1,
                        ',' if inner_depth == 0 => break,
                        _ => {}
                    }
                    end += next.len_utf8();
                }
                while end > start {
                    let prev_start = previous_char_start(code, end).unwrap_or(start);
                    let prev = code[prev_start..end].chars().next().unwrap_or(' ');
                    if prev.is_whitespace() {
                        end = prev_start;
                    } else {
                        break;
                    }
                }
                return Some((start, end.max(start + first.len_utf8())));
            }
            _ => {}
        }
    }
    None
}

fn is_comprehension_clause_line(code: &str) -> bool {
    let trimmed = code.trim_start();
    trimmed.starts_with("for ") || trimmed.starts_with("async for ") || trimmed.starts_with("if ")
}

fn contains_comprehension_clause(code: &str) -> bool {
    code.contains(" for ") || code.contains(" async for ")
}

fn split_comma_items_preserving_indent(line: &str) -> Option<String> {
    let indent: String = line.chars().take_while(|ch| ch.is_whitespace()).collect();
    let trimmed = line.trim();
    let mut items = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escape = false;

    for (idx, ch) in trimmed.char_indices() {
        if let Some(q) = quote {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let item = trimmed[start..idx].trim();
                if item.is_empty() {
                    return None;
                }
                items.push(item.to_string());
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    let tail = trimmed[start..].trim();
    if !tail.is_empty() {
        items.push(tail.to_string());
    }
    if items.len() < 2 || depth != 0 || quote.is_some() {
        return None;
    }
    Some(
        items
            .into_iter()
            .map(|item| format!("{indent}{item},"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn update_bracket_stack(
    stack: &mut Vec<(char, usize, usize)>,
    code: &str,
    line_no: usize,
    indent: usize,
) {
    for ch in code.chars() {
        match ch {
            '(' | '[' | '{' => stack.push((ch, line_no, indent)),
            ')' | ']' | '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
}

fn run_trailing_comma(display_path: &str, lines: &[LineInfo], diagnostics: &mut Vec<Diagnostic>) {
    let comma_sources: Vec<String> = lines.iter().map(|line| line.code.clone()).collect();
    let mut frames = Vec::new();

    for (line_idx, line) in lines.iter().enumerate() {
        for (byte, ch) in comma_sources[line_idx].char_indices() {
            match ch {
                '(' | '[' | '{' => frames.push(BracketFrame {
                    opener: ch,
                    line_idx,
                    byte_idx: byte,
                }),
                ')' | ']' | '}' => {
                    frames.pop();
                }
                ',' if trailing_comma_needs_fix(&comma_sources, line_idx, byte, frames.last()) => {
                    let col = byte_to_column(&line.text, byte);
                    diagnostics.push(
                        Diagnostic::new(
                            "SK404",
                            "Trailing commas are not allowed",
                            display_path,
                            Span::new(line.no, col, line.no, col + 1),
                            "warning",
                        )
                        .with_fix(Fix {
                            safe: true,
                            message: "Remove trailing comma".to_string(),
                            replacement: String::new(),
                            start_line: line.no,
                            start_column: col,
                            end_line: line.no,
                            end_column: col + 1,
                        }),
                    );
                }
                _ => {}
            }
        }
    }
}

fn trailing_comma_needs_fix(
    lines: &[String],
    line_idx: usize,
    byte: usize,
    frame: Option<&BracketFrame>,
) -> bool {
    matches!(
        next_significant_char_after_texts(lines, line_idx, byte + 1),
        Some(')' | ']' | '}')
    ) && !frame.is_some_and(|frame| {
        is_import_opener(&lines[frame.line_idx], frame.byte_idx)
            || is_single_item_tuple_trailing_comma(lines, line_idx, byte, frame)
    })
}

fn next_significant_char_after_texts(
    lines: &[String],
    line_idx: usize,
    byte_after: usize,
) -> Option<char> {
    for (idx, line) in lines.iter().enumerate().skip(line_idx) {
        let start = if idx == line_idx { byte_after } else { 0 };
        for ch in line.get(start..)?.chars() {
            if !ch.is_whitespace() {
                return Some(ch);
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy)]
struct BracketFrame {
    opener: char,
    line_idx: usize,
    byte_idx: usize,
}

fn is_import_opener(code: &str, open_byte: usize) -> bool {
    let prefix = code[..open_byte].trim_start();
    prefix.starts_with("from ") && prefix.contains(" import")
}

fn is_single_item_tuple_trailing_comma(
    lines: &[String],
    comma_line_idx: usize,
    comma_byte: usize,
    frame: &BracketFrame,
) -> bool {
    if frame.opener != '(' {
        return false;
    }
    if looks_like_call_or_definition_opener(&lines[frame.line_idx], frame.byte_idx) {
        return false;
    }
    let Some(close) = matching_close_after(lines, comma_line_idx, comma_byte + 1, frame.opener)
    else {
        return false;
    };
    count_top_level_commas_between(lines, frame.line_idx, frame.byte_idx + 1, close.0, close.1) == 1
        && has_non_whitespace_between(
            lines,
            frame.line_idx,
            frame.byte_idx + 1,
            comma_line_idx,
            comma_byte,
        )
}

fn matching_close_after(
    lines: &[String],
    line_idx: usize,
    byte_after: usize,
    opener: char,
) -> Option<(usize, usize)> {
    let closer = matching_closer(opener)?;
    let mut depth = 0usize;
    for (idx, line) in lines.iter().enumerate().skip(line_idx) {
        let start = if idx == line_idx { byte_after } else { 0 };
        for (rel, ch) in line.get(start..)?.char_indices() {
            let byte = start + rel;
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' if ch == closer && depth == 0 => return Some((idx, byte)),
                ')' | ']' | '}' if depth > 0 => depth -= 1,
                _ => {}
            }
        }
    }
    None
}

fn matching_closer(opener: char) -> Option<char> {
    match opener {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

fn count_top_level_commas_between(
    lines: &[String],
    start_line_idx: usize,
    start_byte: usize,
    end_line_idx: usize,
    end_byte: usize,
) -> usize {
    let mut depth = 0usize;
    let mut count = 0usize;
    for (idx, line) in lines
        .iter()
        .enumerate()
        .take(end_line_idx + 1)
        .skip(start_line_idx)
    {
        let start = if idx == start_line_idx { start_byte } else { 0 };
        let end = if idx == end_line_idx {
            end_byte.min(line.len())
        } else {
            line.len()
        };
        for ch in line[start..end].chars() {
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' if depth > 0 => depth -= 1,
                ',' if depth == 0 => count += 1,
                _ => {}
            }
        }
    }
    count
}

fn has_non_whitespace_between(
    lines: &[String],
    start_line_idx: usize,
    start_byte: usize,
    end_line_idx: usize,
    end_byte: usize,
) -> bool {
    for (idx, line) in lines
        .iter()
        .enumerate()
        .take(end_line_idx + 1)
        .skip(start_line_idx)
    {
        let start = if idx == start_line_idx { start_byte } else { 0 };
        let end = if idx == end_line_idx {
            end_byte.min(line.len())
        } else {
            line.len()
        };
        if line[start..end].chars().any(|ch| !ch.is_whitespace()) {
            return true;
        }
    }
    false
}

fn looks_like_call_or_definition_opener(line: &str, open_byte: usize) -> bool {
    let prefix = &line[..open_byte];
    let trimmed = prefix.trim_end();
    if trimmed.ends_with("def") || trimmed.ends_with("class") {
        return true;
    }
    let Some(previous) = prefix.chars().next_back() else {
        return false;
    };
    if previous.is_whitespace() {
        return false;
    }
    previous.is_ascii_alphanumeric() || previous == '_' || previous == ']' || previous == ')'
}

fn run_from_import_only(
    display_path: &str,
    source: &str,
    lines: &[LineInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut ast_reexport = None;
    for line in lines {
        let trimmed = line.code.trim_start();
        if !trimmed.starts_with("import ") {
            continue;
        }
        let modules: Vec<&str> = trimmed["import ".len()..]
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        if modules.len() != 1 || modules[0].contains(" as ") || modules[0].contains('.') {
            diagnostics.push(Diagnostic::new(
                "SK502",
                "Imports must use from-import form",
                display_path,
                Span::new(line.no, 1, line.no, line.text.chars().count() + 1),
                "warning",
            ));
            continue;
        }
        let module = modules[0];
        if module == "sys" && sys_import_is_runtime_guard_allowed(source) {
            continue;
        }
        if module == "ast"
            && line.indent == 0
            && *ast_reexport
                .get_or_insert_with(|| crate::ast_reexport::reexport_line(source, display_path))
                == Some(line.no)
        {
            continue;
        }
        diagnostics.push(Diagnostic::new(
            "SK502",
            "Imports must use from-import form",
            display_path,
            Span::new(line.no, 1, line.no, line.text.chars().count() + 1),
            "warning",
        ));
    }
}

fn sys_import_is_runtime_guard_allowed(source: &str) -> bool {
    source.lines().any(|line| {
        let code = strip_comment_and_strings(line);
        code.contains("sys.platform") || code.contains("sys.version_info")
    })
}

fn run_os_name(display_path: &str, lines: &[LineInfo], diagnostics: &mut Vec<Diagnostic>) {
    for line in lines {
        let mut start = 0usize;
        while let Some(pos) = line.code[start..].find("os.name") {
            let byte = start + pos;
            let col = byte_to_column(&line.text, byte);
            diagnostics.push(Diagnostic::new(
                "SK503",
                "Use sys.platform instead of os.name for platform checks",
                display_path,
                Span::new(line.no, col, line.no, col + "os.name".len()),
                "warning",
            ));
            start = byte + "os.name".len();
        }
    }
}

fn run_sys_platform_import(
    display_path: &str,
    source: &str,
    lines: &[LineInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let has_direct = lines.iter().any(|line| {
        line.code.trim() == "from sys import platform"
            || line.code.trim().starts_with("from sys import platform,")
    });
    if !has_direct {
        return;
    }
    for line in lines {
        let trimmed = line.code.trim_start();
        if trimmed.starts_with("if platform") || trimmed.starts_with("elif platform") {
            let col = line
                .text
                .find("platform")
                .map(|idx| byte_to_column(&line.text, idx))
                .unwrap_or(1);
            let diagnostic = Diagnostic::new(
                "SK504",
                "Use import sys and sys.platform so type checkers can narrow platform branches",
                display_path,
                Span::new(line.no, col, line.no, col + "platform".len()),
                "warning",
            );
            if let Some(replacement) = rewrite_platform_import(source) {
                diagnostics.push(diagnostic.with_fix(Fix {
                    safe: true,
                    message: "Rewrite platform import to sys.platform".to_string(),
                    replacement,
                    start_line: 1,
                    start_column: 1,
                    end_line: source_line_count(source),
                    end_column: last_line_column(source),
                }));
            } else {
                diagnostics.push(diagnostic);
            }
        }
    }
}

fn rewrite_platform_import(source: &str) -> Option<String> {
    let lines = line_infos(source);
    let mut import_count = 0usize;

    for line in &lines {
        let trimmed = line.code.trim();
        if trimmed == "from sys import platform" {
            import_count += 1;
            continue;
        }

        let uses = count_unqualified_word_uses(&line.code, "platform");
        if uses == 0 {
            continue;
        }

        let code = line.code.trim_start();
        let supported_guard = code.starts_with("if platform") || code.starts_with("elif platform");
        if !supported_guard || uses != 1 {
            return None;
        }
    }

    if import_count != 1 {
        return None;
    }

    let mut rewritten = lines
        .iter()
        .map(|line| {
            if line.code.trim() == "from sys import platform" {
                let indent = &line.text[..line.text.len() - line.text.trim_start().len()];
                format!("{indent}import sys")
            } else if line.code.trim_start().starts_with("if platform")
                || line.code.trim_start().starts_with("elif platform")
            {
                replace_unqualified_word_once(&line.text, "platform", "sys.platform")
            } else {
                line.text.clone()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if source.ends_with('\n') && !rewritten.ends_with('\n') {
        rewritten.push('\n');
    }
    Some(rewritten)
}

fn count_unqualified_word_uses(text: &str, word: &str) -> usize {
    let mut count = 0usize;
    let mut idx = 0usize;
    while let Some(pos) = text[idx..].find(word) {
        let start = idx + pos;
        let end = start + word.len();
        let before = char_before(text, start);
        let after = text[end..].chars().next();
        if before.is_none_or(|ch| !is_identifier_continue(ch) && ch != '.')
            && after.is_none_or(|ch| !is_identifier_continue(ch))
        {
            count += 1;
        }
        idx = end;
    }
    count
}

fn replace_unqualified_word_once(text: &str, word: &str, replacement: &str) -> String {
    let mut idx = 0usize;
    while let Some(pos) = text[idx..].find(word) {
        let start = idx + pos;
        let end = start + word.len();
        let before = char_before(text, start);
        let after = text[end..].chars().next();
        if before.is_none_or(|ch| !is_identifier_continue(ch) && ch != '.')
            && after.is_none_or(|ch| !is_identifier_continue(ch))
        {
            let mut out = String::with_capacity(text.len() + replacement.len() - word.len());
            out.push_str(&text[..start]);
            out.push_str(replacement);
            out.push_str(&text[end..]);
            return out;
        }
        idx = end;
    }
    text.to_string()
}

fn run_definition_order(
    display_path: &str,
    lines: &[LineInfo],
    defs: &[DefInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    run_top_level_definition_order(display_path, lines, defs, diagnostics);
    run_method_definition_order(display_path, lines, defs, diagnostics);
}

fn run_top_level_definition_order(
    display_path: &str,
    lines: &[LineInfo],
    defs: &[DefInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut top: Vec<&DefInfo> = defs.iter().filter(|def| def.indent == 0).collect();
    top.sort_by_key(|def| def.start);
    let mut first_bindings = BTreeSet::new();
    // A definition binds its name even when it is followed by an overload.
    top.retain(|def| !def.name.starts_with('_') && first_bindings.insert(def.name.as_str()));
    let starts = top
        .iter()
        .map(|def| (def.name.as_str(), def.start))
        .collect();
    let references = first_eager_references(lines, defs, &starts);
    for def in top {
        let Some(line) = references.get(def.name.as_str()) else {
            continue;
        };
        diagnostics.push(Diagnostic::new(
            "SK505",
            "Definitions must appear before their first eager use",
            display_path,
            Span::new(line.no, 1, line.no, line.text.chars().count().max(1)),
            "warning",
        ));
    }
}

fn first_eager_references<'a>(
    lines: &'a [LineInfo],
    defs: &[DefInfo],
    starts: &HashMap<&str, usize>,
) -> HashMap<&'a str, &'a LineInfo> {
    let mut references = HashMap::new();
    let before_last_definition = starts
        .values()
        .copied()
        .max()
        .unwrap_or(0)
        .saturating_sub(1);
    for line in lines.iter().take(before_last_definition) {
        for name in line.code.split(|ch| !is_identifier_continue(ch)) {
            if starts.get(name).is_some_and(|start| line.no < *start)
                && !references.contains_key(name)
                && contains_top_level_definition_reference(&line.code, name)
                && !line_is_in_deferred_function_body(line.no, lines, defs)
            {
                references.insert(name, line);
            }
        }
    }
    references
}

fn line_is_in_deferred_function_body(line_no: usize, lines: &[LineInfo], defs: &[DefInfo]) -> bool {
    defs.iter()
        .filter(|def| def.kind == DefKind::Function)
        .filter(|def| def.start < line_no && line_no <= def.end)
        .any(|def| line_no > header_end_line(lines, def.start))
}

fn contains_top_level_definition_reference(code: &str, name: &str) -> bool {
    let trimmed = code.trim_start();
    let bare_name_is_eager = trimmed.starts_with('@') || trimmed.starts_with("class ");
    code.match_indices(name).any(|(idx, _)| {
        let before = code[..idx].chars().next_back();
        let after = code[idx + name.len()..].chars().next();
        let identifier_boundary = before.is_none_or(|ch| !is_identifier_continue(ch) && ch != '.')
            && after.is_none_or(|ch| !is_identifier_continue(ch));
        if !identifier_boundary || reference_is_in_lambda_body(code, idx) {
            return false;
        }
        bare_name_is_eager || matches!(after, Some('(' | '.'))
    })
}

fn reference_is_in_lambda_body(code: &str, reference_byte: usize) -> bool {
    let prefix = &code[..reference_byte];
    let Some(lambda_byte) = prefix.rfind("lambda") else {
        return false;
    };
    let before = prefix[..lambda_byte].chars().next_back();
    let after = prefix[lambda_byte + "lambda".len()..].chars().next();
    if before.is_some_and(is_identifier_continue) || after.is_some_and(is_identifier_continue) {
        return false;
    }
    prefix[lambda_byte + "lambda".len()..].contains(':')
}

fn run_method_definition_order(
    display_path: &str,
    lines: &[LineInfo],
    defs: &[DefInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut methods_by_class: HashMap<usize, Vec<&DefInfo>> = HashMap::new();
    for def in defs.iter().filter(|def| def.kind == DefKind::Function) {
        if let Some(parent) = def.parent {
            if defs[parent].kind == DefKind::Class {
                methods_by_class.entry(parent).or_default().push(def);
            }
        }
    }
    for methods in methods_by_class.values() {
        let mut positions = HashMap::new();
        for method in methods {
            positions.insert(method.name.as_str(), method.start);
        }
        for method in methods {
            if method.name == "__init__" || method.name == "__post_init__" {
                continue;
            }
            for line in &lines[method.start - 1..method.end.min(lines.len())] {
                for (name, start) in &positions {
                    if *start <= method.start || *name == method.name {
                        continue;
                    }
                    if line.code.contains(&format!("self.{name}(")) {
                        diagnostics.push(Diagnostic::new(
                            "SK505",
                            "Methods must be defined before they are used in the class",
                            display_path,
                            Span::new(line.no, 1, line.no, line.text.chars().count().max(1)),
                            "warning",
                        ));
                        break;
                    }
                }
            }
        }
    }
}

fn run_special_method_order(
    display_path: &str,
    defs: &[DefInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut methods_by_class: HashMap<usize, Vec<&DefInfo>> = HashMap::new();
    for def in defs.iter().filter(|def| def.kind == DefKind::Function) {
        if let Some(parent) = def.parent {
            if defs[parent].kind == DefKind::Class {
                methods_by_class.entry(parent).or_default().push(def);
            }
        }
    }

    for methods in methods_by_class.values_mut() {
        methods.sort_by_key(|method| method.start);
        let mut max_seen_phase = 0usize;
        for method in methods.iter() {
            let phase = special_method_phase(&method.name);
            if phase < max_seen_phase {
                diagnostics.push(Diagnostic::new(
                    "SK509",
                    "__new__, __init__ and __post_init__ must appear before regular methods and in this order",
                    display_path,
                    Span::new(method.start, 1, method.start, 1 + method.name.len()),
                    "warning",
                ));
            }
            max_seen_phase = max_seen_phase.max(phase);
        }
    }
}

fn special_method_phase(name: &str) -> usize {
    match name {
        "__new__" => 0,
        "__init__" => 1,
        "__post_init__" => 2,
        _ => 3,
    }
}

fn run_try_blocks(
    display_path: &str,
    lines: &[LineInfo],
    defs: &[DefInfo],
    config: &EffectiveConfig,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let exception_boundaries =
        exception_boundary_def_indices(lines, defs, &config.exception_boundary_functions);
    for line in lines {
        let trimmed = line.code.trim_start();
        let starts_except_clause = trimmed.strip_prefix("except").is_some_and(|rest| {
            rest.chars()
                .next()
                .is_none_or(|ch| !is_identifier_continue(ch))
        });
        if trimmed.starts_with("try:") || starts_except_clause || trimmed.starts_with("finally:") {
            let current_def = defs
                .iter()
                .enumerate()
                .filter(|(_, def)| {
                    def.kind == DefKind::Function && def.start < line.no && line.no <= def.end
                })
                .max_by_key(|(_, def)| def.indent)
                .map(|(index, _)| index);
            if current_def.is_some_and(|index| exception_boundaries.contains(&index)) {
                continue;
            }
            diagnostics.push(Diagnostic::new(
                "SK506",
                "try, except and finally blocks are forbidden in hot runtime code",
                display_path,
                Span::new(
                    line.no,
                    line.indent + 1,
                    line.no,
                    line.text.chars().count().max(1),
                ),
                "warning",
            ));
        }
    }
}

fn exception_boundary_def_indices(
    lines: &[LineInfo],
    defs: &[DefInfo],
    configured_patterns: &[String],
) -> BTreeSet<usize> {
    const BUILTIN_BOUNDARIES: &[&str] = &[
        "close",
        "shutdown",
        "cleanup",
        "teardown",
        "rollback",
        "release",
        "__exit__",
        "__aexit__",
    ];

    let mut allowed = defs
        .iter()
        .enumerate()
        .filter(|(_, def)| def.kind == DefKind::Function)
        .filter(|(_, def)| {
            BUILTIN_BOUNDARIES.contains(&def.name.as_str())
                || configured_patterns
                    .iter()
                    .any(|pattern| name_matches_pattern(&def.name, pattern))
        })
        .map(|(index, _)| index)
        .collect::<BTreeSet<_>>();

    // Propagate boundary semantics through private helpers, but only when all
    // observed callers are themselves recognized boundaries. This preserves
    // SK506 if a helper is shared with an ordinary runtime/hot path.
    loop {
        let mut newly_allowed = Vec::new();
        for (index, def) in defs.iter().enumerate() {
            if def.kind != DefKind::Function
                || allowed.contains(&index)
                || !def.name.starts_with('_')
            {
                continue;
            }
            let users = private_helper_users(index, lines, defs);
            if !users.is_empty() && users.iter().all(|user| allowed.contains(user)) {
                newly_allowed.push(index);
            }
        }
        if newly_allowed.is_empty() {
            break;
        }
        allowed.extend(newly_allowed);
    }

    allowed
}

fn private_helper_users(def_index: usize, lines: &[LineInfo], defs: &[DefInfo]) -> BTreeSet<usize> {
    let def = &defs[def_index];
    let mut users = BTreeSet::new();

    let parent_class = def
        .parent
        .filter(|parent| defs[*parent].kind == DefKind::Class);
    if let Some(class_index) = parent_class {
        let needle = format!("self.{}(", def.name);
        for (index, user) in defs.iter().enumerate().filter(|(_, user)| {
            user.kind == DefKind::Function
                && user.parent == Some(class_index)
                && user.start != def.start
        }) {
            if lines[user.start - 1..user.end.min(lines.len())]
                .iter()
                .any(|line| line.code.contains(&needle))
            {
                users.insert(index);
            }
        }
        return users;
    }

    if def.parent.is_none() {
        for (index, user) in defs.iter().enumerate().filter(|(_, user)| {
            user.kind == DefKind::Function && user.parent.is_none() && user.start != def.start
        }) {
            if lines[user.start - 1..user.end.min(lines.len())]
                .iter()
                .any(|line| find_bare_call(&line.code, &def.name).is_some())
            {
                users.insert(index);
            }
        }
    }

    users
}

fn run_contextlib_suppress(
    display_path: &str,
    lines: &[LineInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let (function_aliases, module_aliases) = contextlib_suppress_aliases(lines);
    if function_aliases.is_empty() && module_aliases.is_empty() {
        return;
    }

    for line in lines {
        let trimmed = line.code.trim_start();
        if trimmed.starts_with("from contextlib import ")
            || trimmed.starts_with("import contextlib")
        {
            continue;
        }

        for alias in &function_aliases {
            if let Some(byte) = find_bare_call(&line.code, alias) {
                push_contextlib_suppress_diagnostic(
                    display_path,
                    line,
                    byte,
                    alias.len(),
                    diagnostics,
                );
                break;
            }
        }

        for module_alias in &module_aliases {
            let qualified = format!("{module_alias}.suppress");
            if let Some(byte) = find_qualified_call(&line.code, &qualified) {
                push_contextlib_suppress_diagnostic(
                    display_path,
                    line,
                    byte,
                    qualified.len(),
                    diagnostics,
                );
                break;
            }
        }
    }
}

fn contextlib_suppress_aliases(lines: &[LineInfo]) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut function_aliases = BTreeSet::new();
    let mut module_aliases = BTreeSet::new();
    let mut idx = 0usize;

    while idx < lines.len() {
        if lines[idx].code.trim().is_empty() {
            idx += 1;
            continue;
        }
        let end = logical_statement_end(lines, idx);
        let statement = lines[idx..=end]
            .iter()
            .map(|line| line.code.trim())
            .collect::<Vec<_>>()
            .join(" ");
        let normalized = statement.replace(['(', ')'], " ");
        let trimmed = normalized.trim();

        if let Some(rest) = trimmed.strip_prefix("from contextlib import ") {
            for imported in rest
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
            {
                let mut parts = imported.split_whitespace();
                let name = parts.next().unwrap_or("");
                if name != "suppress" && name != "*" {
                    continue;
                }
                let alias = match (parts.next(), parts.next()) {
                    (Some("as"), Some(alias)) if name == "suppress" => alias,
                    _ => "suppress",
                };
                function_aliases.insert(alias.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("import ") {
            for imported in rest
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
            {
                let mut parts = imported.split_whitespace();
                let name = parts.next().unwrap_or("");
                if name != "contextlib" {
                    continue;
                }
                let alias = match (parts.next(), parts.next()) {
                    (Some("as"), Some(alias)) => alias,
                    _ => "contextlib",
                };
                module_aliases.insert(alias.to_string());
            }
        }

        idx = end + 1;
    }

    (function_aliases, module_aliases)
}

fn find_bare_call(code: &str, name: &str) -> Option<usize> {
    let mut start = 0usize;
    while let Some(pos) = code[start..].find(name) {
        let byte = start + pos;
        let before = char_before(code, byte);
        let after_name = byte + name.len();
        let after = code[after_name..].trim_start();
        if before.is_none_or(|ch| !is_identifier_continue(ch) && ch != '.')
            && after.starts_with('(')
            && !code[..byte].trim_end().ends_with("def")
        {
            return Some(byte);
        }
        start = after_name;
    }
    None
}

fn find_qualified_call(code: &str, name: &str) -> Option<usize> {
    let mut start = 0usize;
    while let Some(pos) = code[start..].find(name) {
        let byte = start + pos;
        let before = char_before(code, byte);
        let after_name = byte + name.len();
        if before.is_none_or(|ch| !is_identifier_continue(ch) && ch != '.')
            && code[after_name..].trim_start().starts_with('(')
        {
            return Some(byte);
        }
        start = after_name;
    }
    None
}

fn push_contextlib_suppress_diagnostic(
    display_path: &str,
    line: &LineInfo,
    byte: usize,
    len: usize,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let col = byte_to_column(&line.text, byte);
    diagnostics.push(Diagnostic::new(
        "SK510",
        "contextlib.suppress is forbidden in strict mode because it hides exceptional control flow like try/except",
        display_path,
        Span::new(line.no, col, line.no, col + len),
        "warning",
    ));
}

fn run_raise_hot_path(
    display_path: &str,
    lines: &[LineInfo],
    defs: &[DefInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let allowed = ["__init__", "__post_init__", "run", "close"];
    for line in lines {
        let trimmed = line.code.trim_start();
        let Some(after_raise) = trimmed.strip_prefix("raise") else {
            continue;
        };
        if after_raise
            .chars()
            .next()
            .is_some_and(is_identifier_continue)
        {
            continue;
        }
        let current_def = defs
            .iter()
            .enumerate()
            .filter(|(_, def)| {
                def.start < line.no && line.no <= def.end && def.kind == DefKind::Function
            })
            .max_by_key(|(_, def)| def.indent);
        let allowed_here = current_def.is_some_and(|(_, def)| {
            allowed.contains(&def.name.as_str())
                || def.name.starts_with('_')
                    && private_method_only_used_by_allowed(def, lines, defs, &allowed)
                || is_module_getattr_attribute_error_raise(def, lines, after_raise)
        });
        if allowed_here {
            continue;
        }
        diagnostics.push(Diagnostic::new(
            "SK507",
            "raise is allowed only in lifecycle methods/private helpers or as AttributeError in module __getattr__",
            display_path,
            Span::new(line.no, line.indent + 1, line.no, line.indent + 6),
            "warning",
        ));
    }
}

fn is_module_getattr_attribute_error_raise(
    def: &DefInfo,
    lines: &[LineInfo],
    after_raise: &str,
) -> bool {
    if def.name != "__getattr__" || def.indent != 0 || def.parent.is_some() {
        return false;
    }
    let Some(header) = lines.get(def.start.saturating_sub(1)) else {
        return false;
    };
    if !header.code.trim_start().starts_with("def __getattr__") {
        return false;
    }
    let expression = after_raise.trim_start();
    let Some(rest) = expression.strip_prefix("AttributeError") else {
        return false;
    };
    rest.is_empty()
        || rest
            .chars()
            .next()
            .is_some_and(|ch| ch.is_whitespace() || ch == '(')
}

fn private_method_only_used_by_allowed(
    def: &DefInfo,
    lines: &[LineInfo],
    defs: &[DefInfo],
    allowed: &[&str],
) -> bool {
    if !def.name.starts_with('_') {
        return false;
    }
    let mut users = BTreeSet::new();
    let needle = format!("self.{}(", def.name);
    for user in defs
        .iter()
        .filter(|item| item.kind == DefKind::Function && item.start != def.start)
    {
        if lines[user.start - 1..user.end.min(lines.len())]
            .iter()
            .any(|line| line.code.contains(&needle))
        {
            users.insert(user.name.as_str());
        }
    }
    !users.is_empty() && users.iter().all(|name| allowed.contains(name))
}

fn run_future_annotations_import(
    display_path: &str,
    source: &str,
    lines: &[LineInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    for line in lines {
        let trimmed = line.code.trim_start();
        let Some(rest) = trimmed.strip_prefix("from __future__ import ") else {
            continue;
        };
        let names = rest
            .trim()
            .trim_matches(['(', ')'])
            .split(',')
            .map(str::trim);
        if !names.clone().any(|name| name == "annotations") {
            continue;
        }

        let column = line
            .text
            .find("annotations")
            .map(|idx| byte_to_column(&line.text, idx))
            .unwrap_or(line.indent + 1);
        let mut diagnostic = Diagnostic::new(
            "SK508",
            "from __future__ import annotations is forbidden",
            display_path,
            Span::new(line.no, column, line.no, column + "annotations".len()),
            "warning",
        );

        if trimmed == "from __future__ import annotations" {
            let (end_line, end_column) = if line.no < source_line_count(source) {
                (line.no + 1, 1)
            } else {
                (line.no, line.text.chars().count() + 1)
            };
            diagnostic = diagnostic.with_fix(Fix {
                safe: true,
                message: "Remove future annotations import".to_string(),
                replacement: String::new(),
                start_line: line.no,
                start_column: 1,
                end_line,
                end_column,
            });
        }

        diagnostics.push(diagnostic);
    }
}

fn run_inline_temp_variable(
    display_path: &str,
    lines: &[LineInfo],
    defs: &[DefInfo],
    ast: &PythonAst,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let regions = InlineEvaluationRegions::collect(ast);
    for idx in 0..lines.len().saturating_sub(1) {
        let line = &lines[idx];
        let next_idx = idx + 1;
        let next = &lines[next_idx];
        if next.indent != line.indent
            || line.code.trim_start().starts_with("for ")
            || line.code.trim_start().starts_with("while ")
        {
            continue;
        }
        let Some((name, _)) = simple_assignment(&line.code) else {
            continue;
        };
        let Some((raw_name, raw_expr)) = simple_assignment(&line.text) else {
            continue;
        };
        if raw_name != name {
            continue;
        }
        let expr = strip_inline_comment_raw(raw_expr).trim();
        if !is_safe_inline_expr(expr) {
            continue;
        }

        let statement_end_idx = logical_statement_end(lines, next_idx);
        let statement_text = lines[next_idx..=statement_end_idx]
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let statement_code = lines[next_idx..=statement_end_idx]
            .iter()
            .map(|item| item.code.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let next_code = next.code.trim_start();
        if !(next_code.starts_with("return ")
            || next_code.starts_with("yield ")
            || next_code.contains('='))
        {
            continue;
        }

        // SK801 is about a value that is used exactly once during its lexical
        // lifetime, not merely once in the immediately following statement.
        // The old next-statement-only check produced destructive false
        // positives such as:
        //
        //     attitude = ...
        //     v2 = v1.rotate(attitude)
        //     v3 = v2.rotate(attitude)
        //     npv3 = np_rotate(npv2, attitude)
        //
        // Keep the existing replacement-target checks, then conservatively
        // count every later occurrence until the end of the containing
        // function (or module when at top level). Raw text intentionally makes
        // this conservative around f-strings/strings/comments: an uncertain
        // extra occurrence suppresses SK801 rather than risking a bad inline.
        if count_word_uses(&statement_text, name) != 1
            || count_word_uses(&statement_code, name) != 1
        {
            continue;
        }
        if !regions.same_execution(line.no, next.no, statement_end_idx + 1, name) {
            continue;
        }
        let scope_end_idx = lexical_scope_end_idx(lines, defs, line.no);
        if statement_end_idx < scope_end_idx
            && lines[statement_end_idx + 1..=scope_end_idx]
                .iter()
                .any(|item| count_word_uses(&item.text, name) > 0)
        {
            continue;
        }

        let mut diagnostic = Diagnostic::new(
            "SK801",
            "Single-use intermediate variables should be inlined in strict mode",
            display_path,
            Span::new(
                line.no,
                line.indent + 1,
                line.no,
                line.text.chars().count() + 1,
            ),
            "warning",
        );
        if next_code.starts_with("return ") || next_code.starts_with("yield ") {
            let inline_expr = inline_replacement(&statement_code, name, expr);
            let replacement = replace_word_once(&statement_text, name, &inline_expr);
            let statement_end = &lines[statement_end_idx];
            diagnostic = diagnostic.with_fix(Fix {
                safe: true,
                message: "Inline the single-use variable".to_string(),
                replacement,
                start_line: line.no,
                start_column: 1,
                end_line: statement_end.no,
                end_column: statement_end.text.chars().count() + 1,
            });
        }
        diagnostics.push(diagnostic);
    }
}

/// A lexical occurrence need not execute once. Keep the assignment and its
/// load in the same invocation/iteration, including eager comprehension
/// iterables and function defaults, rather than excluding entire constructs.
struct InlineEvaluationRegions<'a> {
    ast: &'a PythonAst,
    current: usize,
    next: usize,
    class_body: bool,
    function_body: bool,
    stores: HashMap<(usize, String), usize>,
    loads: HashMap<(usize, String), Vec<usize>>,
    immutable_values: BTreeSet<(usize, String)>,
}

impl<'a> InlineEvaluationRegions<'a> {
    fn collect(ast: &'a PythonAst) -> Self {
        let mut result = Self {
            ast,
            current: 0,
            next: 0,
            class_body: false,
            function_body: false,
            stores: HashMap::new(),
            loads: HashMap::new(),
            immutable_values: BTreeSet::new(),
        };
        for stmt in &ast.suite {
            result.visit_stmt(stmt.clone());
        }
        result
    }

    fn separate(&mut self, visit: impl FnOnce(&mut Self)) {
        let previous = self.current;
        self.next += 1;
        self.current = self.next;
        visit(self);
        self.current = previous;
    }

    fn invocation(&mut self, visit: impl FnOnce(&mut Self)) {
        let class = self.class_body;
        let function = self.function_body;
        self.class_body = false;
        self.function_body = true;
        self.separate(visit);
        self.class_body = class;
        self.function_body = function;
    }

    fn same_execution(&self, assignment: usize, start: usize, end: usize, name: &str) -> bool {
        let Some(region) = self.stores.get(&(assignment, name.to_string())) else {
            return false;
        };
        let uses: Vec<_> = (start..=end)
            .filter_map(|line| self.loads.get(&(line, name.to_string())))
            .flatten()
            .collect();
        uses.len() == 1
            && (uses[0] == region
                || self
                    .immutable_values
                    .contains(&(assignment, name.to_string())))
    }

    fn defaults(&mut self, args: ast::Arguments) {
        for arg in args
            .posonlyargs
            .into_iter()
            .chain(args.args)
            .chain(args.kwonlyargs)
        {
            if let Some(value) = arg.default {
                self.visit_expr(*value);
            }
            if let Some(annotation) = arg.def.annotation {
                self.separate(|visitor| visitor.visit_expr(*annotation));
            }
        }
    }

    fn comprehension(&mut self, generators: Vec<ast::Comprehension>, values: Vec<Expr>) {
        let mut generators = generators.into_iter();
        let Some(first) = generators.next() else {
            return;
        };
        // Python evaluates the outer iterable in the enclosing execution,
        // including when constructing a generator expression.
        self.visit_expr(first.iter);
        self.separate(|visitor| {
            visitor.visit_expr(first.target);
            for condition in first.ifs {
                visitor.visit_expr(condition);
            }
            for generator in generators {
                visitor.visit_expr(generator.iter);
                visitor.visit_expr(generator.target);
                for condition in generator.ifs {
                    visitor.visit_expr(condition);
                }
            }
            for value in values {
                visitor.visit_expr(value);
            }
        });
    }
}

impl Visitor for InlineEvaluationRegions<'_> {
    fn visit_stmt_assign(&mut self, node: ast::StmtAssign) {
        if let [Expr::Name(name)] = node.targets.as_slice() {
            if self.function_body && !self.class_body && immutable_inline_value(&node.value) {
                self.immutable_values
                    .insert((self.ast.location_of(name).line, name.id.to_string()));
            }
        }
        self.generic_visit_stmt_assign(node);
    }
    fn visit_expr_name(&mut self, node: ast::ExprName) {
        let key = (self.ast.location_of(&node).line, node.id.to_string());
        match node.ctx {
            ast::ExprContext::Store => {
                self.stores.insert(key, self.current);
            }
            ast::ExprContext::Load => {
                self.loads.entry(key).or_default().push(self.current);
            }
            ast::ExprContext::Del => {}
        }
    }

    fn visit_stmt_while(&mut self, node: ast::StmtWhile) {
        self.separate(|visitor| {
            visitor.visit_expr(*node.test);
            for stmt in node.body {
                visitor.visit_stmt(stmt);
            }
        });
        for stmt in node.orelse {
            self.visit_stmt(stmt);
        }
    }

    fn visit_stmt_for(&mut self, node: ast::StmtFor) {
        self.visit_expr(*node.iter);
        self.separate(|visitor| {
            visitor.visit_expr(*node.target);
            for stmt in node.body {
                visitor.visit_stmt(stmt);
            }
        });
        for stmt in node.orelse {
            self.visit_stmt(stmt);
        }
    }

    fn visit_stmt_async_for(&mut self, node: ast::StmtAsyncFor) {
        self.visit_expr(*node.iter);
        self.separate(|visitor| {
            visitor.visit_expr(*node.target);
            for stmt in node.body {
                visitor.visit_stmt(stmt);
            }
        });
        for stmt in node.orelse {
            self.visit_stmt(stmt);
        }
    }

    fn visit_stmt_function_def(&mut self, node: ast::StmtFunctionDef) {
        self.defaults(*node.args);
        for decorator in node.decorator_list {
            self.visit_expr(decorator);
        }
        if let Some(annotation) = node.returns {
            self.separate(|visitor| visitor.visit_expr(*annotation));
        }
        self.invocation(|visitor| {
            for stmt in node.body {
                visitor.visit_stmt(stmt);
            }
        });
    }

    fn visit_stmt_async_function_def(&mut self, node: ast::StmtAsyncFunctionDef) {
        self.defaults(*node.args);
        for decorator in node.decorator_list {
            self.visit_expr(decorator);
        }
        if let Some(annotation) = node.returns {
            self.separate(|visitor| visitor.visit_expr(*annotation));
        }
        self.invocation(|visitor| {
            for stmt in node.body {
                visitor.visit_stmt(stmt);
            }
        });
    }

    fn visit_expr_lambda(&mut self, node: ast::ExprLambda) {
        self.defaults(*node.args);
        self.invocation(|visitor| visitor.visit_expr(*node.body));
    }

    fn visit_stmt_class_def(&mut self, node: ast::StmtClassDef) {
        for base in node.bases {
            self.visit_expr(base);
        }
        for keyword in node.keywords {
            self.visit_expr(keyword.value);
        }
        for decorator in node.decorator_list {
            self.visit_expr(decorator);
        }
        let previous_class = self.class_body;
        let previous_function = self.function_body;
        self.class_body = true;
        self.function_body = false;
        self.separate(|visitor| {
            for stmt in node.body {
                visitor.visit_stmt(stmt);
            }
        });
        self.class_body = previous_class;
        self.function_body = previous_function;
    }

    fn visit_expr_call(&mut self, node: ast::ExprCall) {
        if let Expr::Lambda(lambda) = node.func.as_ref() {
            let mut suspension = LambdaSuspension(false);
            suspension.visit_expr(*lambda.body.clone());
            if self.function_body && !self.class_body && !suspension.0 {
                self.defaults(*lambda.args.clone());
                for arg in node.args {
                    self.visit_expr(arg);
                }
                for keyword in node.keywords {
                    self.visit_expr(keyword.value);
                }
                self.visit_expr(*lambda.body.clone());
                return;
            }
        }
        self.generic_visit_expr_call(node);
    }

    fn visit_expr_list_comp(&mut self, node: ast::ExprListComp) {
        self.comprehension(node.generators, vec![*node.elt]);
    }
    fn visit_expr_set_comp(&mut self, node: ast::ExprSetComp) {
        self.comprehension(node.generators, vec![*node.elt]);
    }
    fn visit_expr_dict_comp(&mut self, node: ast::ExprDictComp) {
        self.comprehension(node.generators, vec![*node.key, *node.value]);
    }
    fn visit_expr_generator_exp(&mut self, node: ast::ExprGeneratorExp) {
        self.comprehension(node.generators, vec![*node.elt]);
    }
}

fn immutable_inline_value(value: &Expr) -> bool {
    match value {
        Expr::Constant(_) => true,
        Expr::Tuple(tuple) => tuple.elts.iter().all(immutable_inline_value),
        Expr::UnaryOp(unary) => match (&unary.op, unary.operand.as_ref()) {
            (ast::UnaryOp::Not, operand) => immutable_inline_value(operand),
            (ast::UnaryOp::UAdd | ast::UnaryOp::USub, Expr::Constant(value)) => matches!(
                value.value,
                ast::Constant::Int(_)
                    | ast::Constant::Float(_)
                    | ast::Constant::Complex { .. }
                    | ast::Constant::Bool(_)
            ),
            (ast::UnaryOp::Invert, Expr::Constant(value)) => {
                matches!(value.value, ast::Constant::Int(_) | ast::Constant::Bool(_))
            }
            _ => false,
        },
        _ => false,
    }
}

struct LambdaSuspension(bool);

impl Visitor for LambdaSuspension {
    fn visit_expr_yield(&mut self, _node: ast::ExprYield) {
        self.0 = true;
    }
    fn visit_expr_yield_from(&mut self, _node: ast::ExprYieldFrom) {
        self.0 = true;
    }
    fn visit_expr_lambda(&mut self, _node: ast::ExprLambda) {}
}

fn lexical_scope_end_idx(lines: &[LineInfo], defs: &[DefInfo], line_no: usize) -> usize {
    defs.iter()
        .filter(|def| def.kind == DefKind::Function && def.start < line_no && line_no <= def.end)
        .max_by_key(|def| def.indent)
        .map(|def| def.end.saturating_sub(1).min(lines.len().saturating_sub(1)))
        .unwrap_or_else(|| lines.len().saturating_sub(1))
}

fn logical_statement_end(lines: &[LineInfo], start_idx: usize) -> usize {
    let mut depth = 0usize;
    let mut end_idx = start_idx;

    for (idx, line) in lines.iter().enumerate().skip(start_idx) {
        for ch in line.code.chars() {
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        end_idx = idx;
        if depth == 0 && !line.code.trim_end().ends_with('\\') {
            break;
        }
    }

    end_idx
}

fn simple_assignment(code: &str) -> Option<(&str, &str)> {
    let trimmed = code.trim_start();
    if trimmed.starts_with("return ")
        || trimmed.starts_with("if ")
        || trimmed.starts_with("for ")
        || trimmed.starts_with("while ")
    {
        return None;
    }
    let (pos, value_start) = if let Some(pos) = trimmed.find(" = ") {
        (pos, pos + 3)
    } else {
        let pos = trimmed.find('=')?;
        (pos, pos + 1)
    };
    if trimmed[..pos].contains(['.', '[', ']', '(', ')', ',']) {
        return None;
    }
    let name = trimmed[..pos].trim();
    let mut name_chars = name.chars();
    let first = name_chars.next()?;
    if !is_identifier_start(first) || !name_chars.all(is_identifier_continue) {
        return None;
    }
    Some((name, trimmed[value_start..].trim()))
}

fn is_safe_inline_expr(expr: &str) -> bool {
    !(expr.contains("await ")
        || expr.contains("yield")
        || expr.contains(" = ")
        || expr.trim().is_empty())
}

fn inline_replacement(statement_code: &str, name: &str, expr: &str) -> String {
    let expr = expr.trim();
    if is_direct_return_or_yield(statement_code, name) || is_primary_inline_expr(expr) {
        expr.to_string()
    } else {
        format!("({expr})")
    }
}

fn is_direct_return_or_yield(statement_code: &str, name: &str) -> bool {
    let statement = statement_code.trim();
    ["return ", "yield "].iter().any(|prefix| {
        statement
            .strip_prefix(prefix)
            .is_some_and(|value| value.trim() == name)
    })
}

/// Return true only when `expr` is confidently a Python primary expression.
///
/// SK801 performs a textual substitution, so expressions with lower precedence
/// must be grouped whenever the temporary is used as part of a larger
/// expression. This deliberately conservative recognizer accepts identifiers,
/// literals, bracketed displays and their attribute/call/subscript chains. Any
/// expression that is not clearly primary is parenthesized before insertion.
fn is_primary_inline_expr(expr: &str) -> bool {
    let expr = expr.trim();
    let Some(mut cursor) = consume_primary_atom(expr, 0) else {
        return false;
    };

    loop {
        cursor = skip_ascii_whitespace(expr, cursor);
        if cursor == expr.len() {
            return true;
        }

        let Some(ch) = expr[cursor..].chars().next() else {
            return false;
        };
        match ch {
            '.' => {
                cursor += ch.len_utf8();
                cursor = skip_ascii_whitespace(expr, cursor);
                let Some(next) = consume_identifier(expr, cursor) else {
                    return false;
                };
                cursor = next;
            }
            '(' | '[' => {
                let Some(next) = consume_balanced_group(expr, cursor) else {
                    return false;
                };
                cursor = next;
            }
            _ => return false,
        }
    }
}

fn consume_primary_atom(text: &str, start: usize) -> Option<usize> {
    let start = skip_ascii_whitespace(text, start);
    let ch = text[start..].chars().next()?;

    if matches!(ch, '(' | '[' | '{') {
        return consume_balanced_group(text, start);
    }
    if ch == '\'' || ch == '"' {
        return consume_string_literal(text, start);
    }
    if let Some(quote_start) = string_prefix_quote_start(text, start) {
        return consume_string_literal(text, quote_start);
    }
    if text[start..].starts_with("...") {
        return Some(start + 3);
    }
    if ch.is_ascii_digit()
        || (ch == '.'
            && text[start + ch.len_utf8()..]
                .chars()
                .next()
                .is_some_and(|next| next.is_ascii_digit()))
    {
        return consume_number_literal(text, start);
    }
    if is_identifier_start(ch) {
        return consume_identifier(text, start);
    }
    None
}

fn consume_identifier(text: &str, start: usize) -> Option<usize> {
    let mut chars = text[start..].char_indices();
    let (_, first) = chars.next()?;
    if !is_identifier_start(first) {
        return None;
    }
    let mut end = start + first.len_utf8();
    for (offset, ch) in chars {
        if !is_identifier_continue(ch) {
            break;
        }
        end = start + offset + ch.len_utf8();
    }
    Some(end)
}

fn string_prefix_quote_start(text: &str, start: usize) -> Option<usize> {
    let mut cursor = start;
    let mut count = 0usize;
    while count < 3 {
        let ch = text[cursor..].chars().next()?;
        if !matches!(ch, 'r' | 'R' | 'b' | 'B' | 'u' | 'U' | 'f' | 'F') {
            break;
        }
        cursor += ch.len_utf8();
        count += 1;
    }
    if count == 0 {
        return None;
    }
    text[cursor..]
        .chars()
        .next()
        .filter(|ch| *ch == '\'' || *ch == '"')
        .map(|_| cursor)
}

fn consume_string_literal(text: &str, quote_start: usize) -> Option<usize> {
    let quote = text[quote_start..].chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let quote_len = quote.len_utf8();
    let triple = text[quote_start..].starts_with(&quote.to_string().repeat(3));
    let delimiter_len = if triple { quote_len * 3 } else { quote_len };
    let mut cursor = quote_start + delimiter_len;
    let mut escaped = false;

    while cursor < text.len() {
        if triple && text[cursor..].starts_with(&quote.to_string().repeat(3)) {
            return Some(cursor + delimiter_len);
        }
        let ch = text[cursor..].chars().next()?;
        cursor += ch.len_utf8();
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if !triple && ch == quote {
            return Some(cursor);
        }
    }
    None
}

fn consume_number_literal(text: &str, start: usize) -> Option<usize> {
    let mut cursor = start;
    let mut previous = None;
    let mut saw_digit = false;
    while cursor < text.len() {
        let ch = text[cursor..].chars().next()?;
        let allowed = ch.is_ascii_alphanumeric()
            || ch == '_'
            || ch == '.'
            || ((ch == '+' || ch == '-') && matches!(previous, Some('e' | 'E')));
        if !allowed {
            break;
        }
        saw_digit |= ch.is_ascii_digit();
        previous = Some(ch);
        cursor += ch.len_utf8();
    }
    saw_digit.then_some(cursor)
}

fn consume_balanced_group(text: &str, start: usize) -> Option<usize> {
    let opening = text[start..].chars().next()?;
    if !matches!(opening, '(' | '[' | '{') {
        return None;
    }

    let mut stack = vec![opening];
    let mut cursor = start + opening.len_utf8();
    while cursor < text.len() {
        let ch = text[cursor..].chars().next()?;
        if ch == '\'' || ch == '"' {
            cursor = consume_string_literal(text, cursor)?;
            continue;
        }
        match ch {
            '(' | '[' | '{' => stack.push(ch),
            ')' | ']' | '}' => {
                let expected = match stack.pop()? {
                    '(' => ')',
                    '[' => ']',
                    '{' => '}',
                    _ => return None,
                };
                if ch != expected {
                    return None;
                }
                if stack.is_empty() {
                    return Some(cursor + ch.len_utf8());
                }
            }
            _ => {}
        }
        cursor += ch.len_utf8();
    }
    None
}

fn skip_ascii_whitespace(text: &str, mut cursor: usize) -> usize {
    while cursor < text.len() {
        let Some(ch) = text[cursor..].chars().next() else {
            break;
        };
        if !ch.is_ascii_whitespace() {
            break;
        }
        cursor += ch.len_utf8();
    }
    cursor
}

fn count_word_uses(text: &str, word: &str) -> usize {
    let mut count = 0usize;
    let mut idx = 0usize;
    while let Some(pos) = text[idx..].find(word) {
        let start = idx + pos;
        let end = start + word.len();
        let before = char_before(text, start);
        let after = text[end..].chars().next();
        if before.is_none_or(|ch| !is_identifier_continue(ch))
            && after.is_none_or(|ch| !is_identifier_continue(ch))
        {
            count += 1;
        }
        idx = end;
    }
    count
}

fn replace_word_once(text: &str, word: &str, replacement: &str) -> String {
    let mut idx = 0usize;
    while let Some(pos) = text[idx..].find(word) {
        let start = idx + pos;
        let end = start + word.len();
        let before = char_before(text, start);
        let after = text[end..].chars().next();
        if before.is_none_or(|ch| !is_identifier_continue(ch))
            && after.is_none_or(|ch| !is_identifier_continue(ch))
        {
            let mut out = String::new();
            out.push_str(&text[..start]);
            out.push_str(replacement);
            out.push_str(&text[end..]);
            return out;
        }
        idx = end;
    }
    text.to_string()
}

fn strip_inline_comment_raw(text: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escape = false;
    for (idx, ch) in text.char_indices() {
        if let Some(active) = quote {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch == '#' {
            return text[..idx].trim_end();
        }
    }
    text.trim_end()
}

fn run_return_ternary(
    display_path: &str,
    source: &str,
    lines: &[LineInfo],
    ast: &PythonAst,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut visitor = ReturnTernaries {
        display_path,
        source,
        lines,
        ast,
        diagnostics,
    };
    visitor.suite(&ast.suite);
    for stmt in &ast.suite {
        visitor.visit_stmt(stmt.clone());
    }
}

struct ReturnTernaries<'a> {
    display_path: &'a str,
    source: &'a str,
    lines: &'a [LineInfo],
    ast: &'a PythonAst,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl ReturnTernaries<'_> {
    fn suite(&mut self, suite: &[Stmt]) {
        let mut covered = 0;
        for index in 0..suite.len() {
            if index < covered {
                continue;
            }
            let mut branches = Vec::new();
            let mut tail = index;
            while let Some(Stmt::If(branch)) = suite.get(tail) {
                if !branch.orelse.is_empty() || branch.body.len() != 1 {
                    break;
                }
                let Stmt::Return(first) = &branch.body[0] else {
                    break;
                };
                let Some(value) = &first.value else {
                    break;
                };
                branches.push((branch, value));
                tail += 1;
            }
            let Some((branch, _)) = branches.first() else {
                continue;
            };
            let Some(Stmt::Return(fallback)) = suite.get(tail) else {
                continue;
            };
            let Some(b) = &fallback.value else {
                continue;
            };
            // Preserve the rule's original eligibility. AST supplies complete
            // operands and a complete terminal chain, but does not turn blank
            // lines, multiline guards or multiline first returns into new
            // diagnostics. A multiline fallback was already eligible and must
            // be included in full by the fix.
            let (last_branch, _) = branches.last().expect("at least one branch");
            let anchor = self.ast.location_of(*last_branch);
            let fallback_start = self.ast.location_of(fallback);
            if fallback_start.line != anchor.line + 2 {
                continue;
            }
            let if_line = &self.lines[anchor.line - 1];
            let return_line = &self.lines[anchor.line];
            let fallback_line = &self.lines[anchor.line + 1];
            let trimmed_if = if_line.code.trim_start();
            if !trimmed_if.starts_with("if ")
                || !trimmed_if.ends_with(':')
                || return_line.indent <= if_line.indent
                || fallback_line.indent != if_line.indent
                || !return_line.code.trim_start().starts_with("return ")
                || !fallback_line.code.trim_start().starts_with("return ")
            {
                continue;
            }
            covered = tail + 1;
            let start = self.ast.location_of(*branch);
            let end = self.ast.end_location_of(fallback);
            let last = &self.lines[end.line - 1];
            let mut diagnostic = Diagnostic::new(
                "SK802",
                "Return branches should be collapsed into a ternary expression in strict mode",
                self.display_path,
                Span::new(
                    if_line.no,
                    if_line.indent + 1,
                    fallback_line.no,
                    fallback_line.text.chars().count() + 1,
                ),
                "warning",
            );
            // Retain the diagnostic but do not discard or relocate comments
            // (including line-specific type/lint directives) in an auto-fix.
            let comments = self.lines[start.line - 1..end.line].iter().any(|line| {
                strip_inline_comment_raw(&line.text).len() < line.text.trim_end().len()
            });
            if !comments {
                // Fold a complete terminal chain in one fix, keeping the
                // original guard order and short-circuit branch evaluation.
                let mut expression = ternary_operand(self.source, b);
                let mut expected = *b.clone();
                for (branch, a) in branches.iter().rev() {
                    expression = format!(
                        "{} if {} else {expression}",
                        ternary_operand(self.source, a),
                        ternary_operand(self.source, &branch.test)
                    );
                    expected = Expr::IfExp(ast::ExprIfExp {
                        range: branch.range,
                        test: branch.test.clone(),
                        body: (*a).clone(),
                        orelse: Box::new(expected),
                    });
                }
                // A fix is safe only when it parses as the entire intended
                // conditional expression, never a tuple containing one.
                let parsed = PythonAst::parse(&format!("return {expression}"), self.display_path);
                let correct = parsed.is_ok_and(|parsed| {
                    matches!(parsed.suite.as_slice(), [Stmt::Return(ret)]
                        if ret.value.as_ref().is_some_and(|value| value.to_string() == expected.to_string()))
                });
                if correct {
                    diagnostic = diagnostic.with_fix(Fix {
                        safe: true,
                        message: "Collapse returns into a ternary".to_string(),
                        replacement: format!("{}return {expression}", " ".repeat(if_line.indent)),
                        start_line: start.line,
                        start_column: 1,
                        end_line: end.line,
                        end_column: byte_to_column(&last.text, end.column - 1),
                    });
                }
            }
            self.diagnostics.push(diagnostic);
        }
    }
}

fn ternary_operand(source: &str, expression: &Expr) -> String {
    let text = expression_text(source, expression);
    if text.contains('\n')
        || matches!(
            expression,
            Expr::Tuple(_)
                | Expr::Lambda(_)
                | Expr::IfExp(_)
                | Expr::NamedExpr(_)
                | Expr::Yield(_)
                | Expr::YieldFrom(_)
        )
    {
        format!("({text})")
    } else {
        text
    }
}

impl Visitor for ReturnTernaries<'_> {
    fn visit_stmt(&mut self, node: Stmt) {
        match &node {
            Stmt::FunctionDef(n) => self.suite(&n.body),
            Stmt::AsyncFunctionDef(n) => self.suite(&n.body),
            Stmt::ClassDef(n) => self.suite(&n.body),
            Stmt::If(n) => {
                self.suite(&n.body);
                self.suite(&n.orelse);
            }
            Stmt::While(n) => {
                self.suite(&n.body);
                self.suite(&n.orelse);
            }
            Stmt::For(n) => {
                self.suite(&n.body);
                self.suite(&n.orelse);
            }
            Stmt::AsyncFor(n) => {
                self.suite(&n.body);
                self.suite(&n.orelse);
            }
            Stmt::With(n) => self.suite(&n.body),
            Stmt::AsyncWith(n) => self.suite(&n.body),
            Stmt::Try(n) => {
                self.suite(&n.body);
                self.suite(&n.orelse);
                self.suite(&n.finalbody);
                for ast::ExceptHandler::ExceptHandler(h) in &n.handlers {
                    self.suite(&h.body);
                }
            }
            Stmt::TryStar(n) => {
                self.suite(&n.body);
                self.suite(&n.orelse);
                self.suite(&n.finalbody);
                for ast::ExceptHandler::ExceptHandler(h) in &n.handlers {
                    self.suite(&h.body);
                }
            }
            Stmt::Match(n) => {
                for case in &n.cases {
                    self.suite(&case.body);
                }
            }
            _ => {}
        }
        self.generic_visit_stmt(node);
    }
}

fn run_loop_comprehension(
    display_path: &str,
    lines: &[LineInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    for idx in 0..lines.len().saturating_sub(2) {
        let init = &lines[idx];
        let for_line = &lines[idx + 1];
        let append = &lines[idx + 2];
        let Some((target, literal)) = simple_assignment(&init.code) else {
            continue;
        };
        if literal.trim() != "[]" {
            continue;
        }
        let for_trim = for_line.code.trim_start();
        if !for_trim.starts_with("for ")
            || !for_trim.ends_with(':')
            || for_line.indent != init.indent
        {
            continue;
        }
        let append_trim = append.code.trim_start();
        let needle = format!("{target}.append(");
        if !append_trim.starts_with(&needle) || append.indent <= for_line.indent {
            continue;
        }
        let Some(expr) = append_trim
            .strip_prefix(&needle)
            .and_then(|rest| rest.strip_suffix(')'))
        else {
            continue;
        };
        let for_part = for_trim.trim_end_matches(':');
        let replacement = format!(
            "{}{} = [{expr} {for_part}]",
            " ".repeat(init.indent),
            target
        );
        diagnostics.push(
            Diagnostic::new(
                "SK803",
                "Append-only loops should be list comprehensions in strict mode",
                display_path,
                Span::new(
                    init.no,
                    init.indent + 1,
                    append.no,
                    append.text.chars().count() + 1,
                ),
                "warning",
            )
            .with_fix(Fix {
                safe: true,
                message: "Collapse append loop into a list comprehension".to_string(),
                replacement,
                start_line: init.no,
                start_column: 1,
                end_line: append.no,
                end_column: append.text.chars().count() + 1,
            }),
        );
    }
}

fn run_all_tuple(
    display_path: &str,
    source: &str,
    lines: &[LineInfo],
    defs: &[DefInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let (public, complete) = public_module_symbols(lines, defs);
    if public.is_empty() {
        return;
    }
    let all_line = lines
        .iter()
        .find(|line| line.code.trim_start().starts_with("__all__"));
    if let Some(line) = all_line {
        if !is_all_tuple_assignment(&line.code) {
            diagnostics.push(Diagnostic::new(
                "SK804",
                "__all__ must be declared as a tuple",
                display_path,
                Span::new(line.no, 1, line.no, line.text.chars().count() + 1),
                "warning",
            ));
        }
        return;
    }
    let mut diagnostic = Diagnostic::new(
        "SK804",
        "Modules with public symbols must define __all__ as a tuple in strict mode",
        display_path,
        Span::new(1, 1, 1, 1),
        "warning",
    );
    if complete {
        let insert_after = insert_after_imports(lines);
        let insert = if insert_after == 0 {
            format!("{}\n\n", tuple_all_line(&public))
        } else {
            format!("\n{}\n", tuple_all_line(&public))
        };
        let replacement = insert_text_after_line(source, insert_after, &insert);
        diagnostic = diagnostic.with_fix(Fix {
            safe: true,
            message: "Create complete __all__ tuple".to_string(),
            replacement,
            start_line: 1,
            start_column: 1,
            end_line: source_line_count(source),
            end_column: last_line_column(source),
        });
    }
    diagnostics.push(diagnostic);
}

fn is_all_tuple_assignment(code: &str) -> bool {
    let trimmed = code.trim_start();
    if !trimmed.starts_with("__all__") {
        return false;
    }
    let Some((_, rhs)) = trimmed.split_once('=') else {
        return false;
    };
    rhs.trim_start().starts_with('(')
}

fn public_module_symbols(lines: &[LineInfo], defs: &[DefInfo]) -> (Vec<String>, bool) {
    let mut symbols = BTreeSet::new();
    let mut complete = true;
    for def in defs
        .iter()
        .filter(|def| def.indent == 0 && !def.name.starts_with('_'))
    {
        symbols.insert(def.name.clone());
    }
    for line in lines {
        if line.indent != 0 {
            continue;
        }
        let trimmed = line.code.trim_start();
        if trimmed.starts_with("from __future__ import ") {
            continue;
        } else if trimmed.starts_with("from ") && trimmed.contains(" import ") {
            // Imports from typing modules are implementation-only type helpers
            // and must not become public exports or prevent a complete __all__
            // fix. Other public imports may be deliberate re-exports, which
            // cannot be decided safely without a Python resolver.
            if import_source_module(trimmed).is_some_and(is_type_support_module) {
                continue;
            }
            if trimmed.contains("import *") || unmatched_open_brackets(trimmed) > 0 {
                complete = false;
                continue;
            }
            if imported_names(trimmed).iter().any(|imported| {
                let alias_or_name = imported.split(" as ").last().unwrap_or(imported).trim();
                alias_or_name == "*"
                    || (!alias_or_name.starts_with('_') && !alias_or_name.is_empty())
            }) {
                complete = false;
            }
        } else if let Some(name) = public_assignment_name(trimmed) {
            symbols.insert(name.to_string());
        }
    }
    (symbols.into_iter().collect(), complete)
}

fn import_source_module(trimmed: &str) -> Option<&str> {
    let rest = trimmed.strip_prefix("from ")?;
    let (module, _) = rest.split_once(" import ")?;
    Some(module.trim())
}

fn is_type_support_module(module: &str) -> bool {
    matches!(module, "typing" | "typing_extensions")
}

fn public_assignment_name(trimmed: &str) -> Option<&str> {
    let (left, _) = trimmed.split_once('=')?;
    let name = left.split(':').next()?.trim();
    if name == "__all__"
        || name.starts_with('_')
        || !name
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_uppercase())
        || !name
            .chars()
            .all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(name)
}

fn unmatched_open_brackets(text: &str) -> usize {
    let mut depth = 0usize;
    for ch in text.chars() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth
}

fn imported_names(trimmed: &str) -> Vec<&str> {
    trimmed
        .split(" import ")
        .nth(1)
        .unwrap_or("")
        .trim()
        .trim_matches(['(', ')'])
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

fn tuple_all_line(public: &[String]) -> String {
    let mut items = public
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ");
    if public.len() == 1 {
        items.push(',');
    }
    format!("__all__ = ({items})")
}

fn insert_after_imports(lines: &[LineInfo]) -> usize {
    let mut idx = 0usize;
    let mut last = 0usize;
    while idx < lines.len() {
        let trimmed_text = lines[idx].text.trim_start();
        if trimmed_text.trim().is_empty() || trimmed_text.starts_with('#') {
            last = lines[idx].no;
            idx += 1;
        } else {
            break;
        }
    }
    if idx < lines.len() && lines[idx].text.trim_start().starts_with("\"\"\"") {
        last = lines[idx].no;
        let single_line_docstring = lines[idx]
            .text
            .trim_start()
            .trim_start_matches("\"\"\"")
            .contains("\"\"\"");
        idx += 1;
        if !single_line_docstring {
            while idx < lines.len() {
                last = lines[idx].no;
                if lines[idx].text.contains("\"\"\"") {
                    idx += 1;
                    break;
                }
                idx += 1;
            }
        }
    }
    while idx < lines.len() {
        let trimmed = lines[idx].code.trim_start();
        if trimmed.trim().is_empty() {
            last = lines[idx].no;
            idx += 1;
            continue;
        }
        if trimmed.starts_with("import ") || trimmed.starts_with("from ") {
            let mut depth = update_import_depth(0, &lines[idx].code);
            last = lines[idx].no;
            idx += 1;
            while depth > 0 && idx < lines.len() {
                depth = update_import_depth(depth, &lines[idx].code);
                last = lines[idx].no;
                idx += 1;
            }
            continue;
        }
        break;
    }
    last
}

fn update_import_depth(mut depth: usize, code: &str) -> usize {
    for ch in code.chars() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth
}

fn insert_text_after_line(source: &str, line_no: usize, text: &str) -> String {
    if line_no == 0 {
        let mut out = String::with_capacity(source.len() + text.len());
        out.push_str(text);
        out.push_str(source);
        return out;
    }
    let lines: Vec<&str> = source.split('\n').collect();
    let mut out = String::with_capacity(source.len() + text.len());
    for (idx, line) in lines.iter().enumerate() {
        out.push_str(line);
        if idx + 1 == line_no {
            out.push_str(text);
        }
        if idx + 1 < lines.len() {
            out.push('\n');
        }
    }
    out
}

fn source_line_count(source: &str) -> usize {
    source.split('\n').count()
}

fn last_line_column(source: &str) -> usize {
    source
        .split('\n')
        .next_back()
        .map(|line| line.chars().count() + 1)
        .unwrap_or(1)
}

fn byte_to_column(text: &str, byte_idx: usize) -> usize {
    text[..byte_idx.min(text.len())].chars().count() + 1
}

#[cfg(test)]
mod tests {
    use super::{rewrite_platform_import, run_syntax_rules};
    use crate::config::{EffectiveConfig, FileInlineConfig, PyProjectConfig, VscodeConfig};
    use crate::{analyze, AnalysisInput};
    use std::path::Path;
    use std::path::PathBuf;

    fn codes(source: &str, strict: bool) -> Vec<String> {
        let vscode_config = VscodeConfig {
            strict: Some(strict),
            ..VscodeConfig::default()
        };
        analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: source.to_string(),
            vscode_config,
        })
        .diagnostics
        .into_iter()
        .map(|diag| diag.code)
        .collect()
    }

    fn syntax_codes_with_boundaries(source: &str, boundaries: &[&str]) -> Vec<String> {
        let config = EffectiveConfig::resolve(
            &VscodeConfig::default(),
            &PyProjectConfig {
                has_sklint_section: true,
                strict: Some(true),
                exception_boundary_functions: boundaries
                    .iter()
                    .map(|value| (*value).to_string())
                    .collect(),
                ..PyProjectConfig::default()
            },
            &FileInlineConfig::default(),
        );
        run_syntax_rules(Path::new("example.py"), source, &config)
            .into_iter()
            .map(|diag| diag.code)
            .collect()
    }

    #[test]
    fn catches_print_outside_main() {
        let found = codes("def f():\n    print('debug')\n", false);
        assert!(found.contains(&"SK201".to_string()));
    }

    #[test]
    fn allows_print_inside_main_guard() {
        let found = codes("if __name__ == \"__main__\":\n    print('ok')\n", false);
        assert!(!found.contains(&"SK201".to_string()));
    }

    #[test]
    fn sk201_does_not_report_print_attributes() {
        let found = codes("logger.print('debug')\n", false);
        assert!(!found.contains(&"SK201".to_string()));
    }

    #[test]
    fn sk201_reports_print_with_space_before_parenthesis() {
        let found = codes("print ('debug')\n", false);
        assert!(found.contains(&"SK201".to_string()));
    }

    #[test]
    fn sk510_catches_contextlib_suppress_only_in_strict_mode() {
        let source = "from contextlib import suppress\nwith suppress(ValueError):\n    pass\n";
        assert!(!codes(source, false).contains(&"SK510".to_string()));
        assert!(codes(source, true).contains(&"SK510".to_string()));
    }

    #[test]
    fn sk510_catches_contextlib_module_and_import_aliases() {
        let module_alias = "import contextlib as ctx\nwith ctx.suppress(OSError):\n    pass\n";
        let function_alias =
            "from contextlib import suppress as ignore_error\nwith ignore_error(OSError):\n    pass\n";
        assert!(codes(module_alias, true).contains(&"SK510".to_string()));
        assert!(codes(function_alias, true).contains(&"SK510".to_string()));
    }

    #[test]
    fn sk510_does_not_report_unrelated_local_suppress_function() {
        let source =
            "def suppress(error):\n    return error\n\n\ndef f():\n    suppress(ValueError)\n";
        assert!(!codes(source, true).contains(&"SK510".to_string()));
    }

    #[test]
    fn sk506_keeps_generic_runtime_try_except_forbidden() {
        let source = r#"def transform(data):
    try:
        return parse(data)
    except ValueError:
        return None
"#;
        assert!(codes(source, true).contains(&"SK506".to_string()));
    }

    #[test]
    fn sk506_ignores_identifiers_that_start_with_except() {
        let source = concat!(
            "def render():\n",
            "    exception_spec: str = ''\n",
            "    exceptional_case = False\n",
            "    except_ = exception_spec\n",
            "    exceptЖ = except_\n",
            "    except\u{301} = exceptЖ\n",
            "    try:\n",
            "        parse()\n",
            "    except(ValueError):\n",
            "        parse_fallback()\n",
            "\n",
            "def render_group():\n",
            "    try:\n",
            "        parse()\n",
            "    except* ValueError:\n",
            "        parse_fallback()\n",
            "\n",
            "def render_bare():\n",
            "    try:\n",
            "        parse()\n",
            "    except:\n",
            "        parse_fallback()\n",
        );
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: source.to_string(),
            vscode_config: VscodeConfig {
                strict: Some(true),
                ..VscodeConfig::default()
            },
        });
        let actual: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "SK506")
            .map(|diagnostic| diagnostic.line)
            .collect();
        assert_eq!(actual, [7, 9, 13, 15, 19, 21]);
    }

    #[test]
    fn sk506_allows_explicit_try_except_in_builtin_lifecycle_boundaries() {
        let source = r#"class Resource:
    def close(self) -> None:
        try:
            self._handle.close()
        except OSError:
            pass
"#;
        assert!(!codes(source, true).contains(&"SK506".to_string()));
    }

    #[test]
    fn sk506_propagates_boundary_context_through_private_helpers_only() {
        let source = r#"class Resource:
    def close(self) -> None:
        self._rollback_native_state()

    def _rollback_native_state(self) -> None:
        try:
            native_rollback()
        except OSError:
            pass
"#;
        assert!(!codes(source, true).contains(&"SK506".to_string()));

        let shared = r#"class Resource:
    def close(self) -> None:
        self._translate()

    def process(self) -> None:
        self._translate()

    def _translate(self) -> None:
        try:
            native_call()
        except OSError:
            pass
"#;
        assert!(codes(shared, true).contains(&"SK506".to_string()));
    }

    #[test]
    fn sk506_accepts_project_configured_exception_boundary_patterns() {
        let source = r#"def _rollback_native_state() -> None:
    try:
        native_rollback()
    except OSError:
        pass
"#;
        assert!(syntax_codes_with_boundaries(source, &[]).contains(&"SK506".to_string()));
        assert!(
            !syntax_codes_with_boundaries(source, &["_rollback_*"]).contains(&"SK506".to_string())
        );
    }

    #[test]
    fn sk510_remains_forbidden_inside_lifecycle_boundaries() {
        let source = r#"from contextlib import suppress

class Resource:
    def close(self) -> None:
        with suppress(OSError):
            self._handle.close()
"#;
        assert!(codes(source, true).contains(&"SK510".to_string()));
    }

    #[test]
    fn catches_assignment_spacing() {
        let found = codes("x=1+2\n", false);
        assert!(found.contains(&"SK401".to_string()));
        assert!(!found.contains(&"SK402".to_string()));
    }

    #[test]
    fn sk401_ignores_augmented_assignments() {
        let source =
            "x += 1\ny -= 1\nz /= 2\nw //= 3\na **= 2\nb %= 2\nc @= m\nd &= 1\ne |= 1\nf ^= 1\n";
        assert!(!codes(source, false).contains(&"SK401".to_string()));
    }

    #[test]
    fn sk403_allows_single_line_call_and_split_multiline_signature() {
        let source = "x = IntVector2(RIGHT_EDGE_POSITION_X, 2)\n\ndef f(\n    self,\n    value: int\n):\n    pass";
        assert!(!codes(source, false).contains(&"SK403".to_string()));
    }

    #[test]
    fn sk403_catches_items_kept_on_one_line_inside_multiline_brackets() {
        let source = "x = IntVector2(\n    RIGHT_EDGE_POSITION_X, 2\n)";
        let mut vscode_config = VscodeConfig::default();
        vscode_config.ignore.push("SK309".to_string());
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: source.to_string(),
            vscode_config,
        });
        let diag = report
            .diagnostics
            .into_iter()
            .find(|diag| diag.code == "SK403")
            .expect("SK403 exists");
        assert_eq!((diag.line, diag.column, diag.end_column), (2, 28, 29));
    }

    #[test]
    fn sk403_ignores_generator_unpacking_inside_multiline_call() {
        let source = r#"def f(annotations):
    return tuple(
        (name, annotation)
        for name, annotation in annotations.items()
        if not name.startswith("_")
    )
"#;
        assert!(!codes(source, false).contains(&"SK403".to_string()));
    }

    #[test]
    fn sk404_only_catches_commas_without_following_elements() {
        let ok = "def draw_param(\n    self,\n    param_name: str,\n    val: float\n):\n    pass";
        assert!(!codes(ok, false).contains(&"SK404".to_string()));

        let bad = "x = (a, b, c,)";
        let mut vscode_config = VscodeConfig::default();
        vscode_config.ignore.push("SK309".to_string());
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: bad.to_string(),
            vscode_config,
        });
        let diag = report
            .diagnostics
            .into_iter()
            .find(|diag| diag.code == "SK404")
            .expect("SK404 exists");
        assert_eq!((diag.line, diag.column, diag.end_column), (1, 13, 14));
    }

    #[test]
    fn sk404_ignores_parenthesized_import_blocks() {
        let source = "from module import (\n    one,\n    two,\n)\n";
        assert!(!codes(source, false).contains(&"SK404".to_string()));
    }

    #[test]
    fn sk404_preserves_string_literals_when_finding_next_element() {
        let source = "if hasattr(data, \"_asdict\"):\n    pass\n";
        assert!(!codes(source, false).contains(&"SK404".to_string()));
    }

    #[test]
    fn syntax_rules_ignore_docstrings_and_comments() {
        let source = r#"def f():
    """
    IntVector2(
        RIGHT_EDGE_POSITION_X, 2
    )
    x = (a, b, c,)
    """
    # IntVector2(
    #     RIGHT_EDGE_POSITION_X, 2
    # )
    pass
"#;
        let found = codes(source, false);
        assert!(!found.contains(&"SK403".to_string()));
        assert!(!found.contains(&"SK404".to_string()));
    }

    #[test]
    fn sk507_does_not_treat_raises_call_as_raise_statement() {
        let source = "def test_value():\n    raises(ValueError)\n";
        assert!(!codes(source, true).contains(&"SK507".to_string()));
    }

    #[test]
    fn sk507_still_accepts_raise_without_whitespace_before_expression() {
        let source = "def public():\n    raise(ValueError())\n";
        assert!(codes(source, true).contains(&"SK507".to_string()));
    }

    #[test]
    fn sk507_allows_attribute_error_in_module_getattr_protocol_hook_only() {
        let allowed = "def __getattr__(name: str) -> object:\n    if name == \"dynamic\":\n        return 1\n    raise AttributeError(name)\n";
        assert!(!codes(allowed, true).contains(&"SK507".to_string()));

        let wrong_exception =
            "def __getattr__(name: str) -> object:\n    raise RuntimeError(name)\n";
        assert!(codes(wrong_exception, true).contains(&"SK507".to_string()));

        let ordinary = "def ordinary_function() -> None:\n    raise AttributeError(\"x\")\n";
        assert!(codes(ordinary, true).contains(&"SK507".to_string()));

        let method = "class Box:\n    def __getattr__(self, name: str) -> object:\n        raise AttributeError(name)\n";
        assert!(codes(method, true).contains(&"SK507".to_string()));

        let async_module =
            "async def __getattr__(name: str) -> object:\n    raise AttributeError(name)\n";
        assert!(codes(async_module, true).contains(&"SK507".to_string()));
    }

    #[test]
    fn sk801_counts_uses_across_the_remaining_lexical_scope() {
        let source = r#"def rotate(v1, npv2):
    attitude = make_attitude()
    v2 = v1.rotate(attitude)
    v3 = v2.rotate(attitude)
    npv3 = np_rotate(npv2, attitude)
    return v3, npv3
"#;
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: source.to_string(),
            vscode_config: VscodeConfig {
                strict: Some(true),
                ..VscodeConfig::default()
            },
        });
        assert!(!report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "SK801" && diagnostic.line == 2));
    }

    #[test]
    fn sk801_uses_unicode_identifier_boundaries() {
        for source in [
            "# sklint: strict\n# sklint: ignore=SK804\ndef render():\n    x = get_value()\n    return xя\n",
            "# sklint: strict\n# sklint: ignore=SK804\ndef render():\n    x = get_value()\n    return яx\n",
            "# sklint: strict\n# sklint: ignore=SK804\ndef render():\n    x = get_value()\n    return x\u{301}\n",
        ] {
            assert!(
                !codes(source, true).contains(&"SK801".to_string()),
                "SK801 must not treat a substring of a Unicode identifier as a use: {source}"
            );
        }
    }

    #[test]
    fn sk801_conditional_callable_fix_preserves_expression_precedence() {
        let vscode_config = VscodeConfig {
            strict: Some(true),
            ignore: vec!["SK804".to_string(), "SK309".to_string()],
            ..VscodeConfig::default()
        };
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: "def build(condition: bool):\n    socket_cls = A if condition else B\n    return socket_cls(1)".to_string(),
            vscode_config,
        });
        let fix = report
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.code == "SK801")
            .and_then(|diagnostic| diagnostic.fix.as_ref())
            .expect("SK801 safe fix exists");

        assert!(fix.safe);
        assert_eq!(fix.replacement, "    return (A if condition else B)(1)");
    }

    #[test]
    fn strict_catches_return_ternary_and_all() {
        let found = codes(
            "def f(a, b, c):\n    if a > 0:\n        return b\n    return c\n",
            true,
        );
        assert!(found.contains(&"SK802".to_string()));
        assert!(found.contains(&"SK804".to_string()));
    }

    #[test]
    fn strict_catches_append_loop() {
        let found = codes("def f(items):\n    out = []\n    for item in items:\n        out.append(item.value)\n    return out\n", true);
        assert!(found.contains(&"SK803".to_string()));
    }

    #[test]
    fn sk504_safe_fix_rewrites_simple_platform_guards_completely() {
        let vscode_config = VscodeConfig {
            select: vec!["SK504".to_string()],
            ..VscodeConfig::default()
        };
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: "from sys import platform\n\nif platform == \"win32\":\n    pass\n".to_string(),
            vscode_config,
        });
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.code == "SK504")
            .expect("SK504 diagnostic");
        let fix = diagnostic.fix.as_ref().expect("simple guard has safe fix");
        assert!(fix.safe);
        assert!(fix.replacement.contains("import sys"));
        assert!(fix.replacement.contains("if sys.platform == \"win32\":"));
        assert!(!fix.replacement.contains("from sys import platform"));
    }

    #[test]
    fn sk504_fix_is_fail_closed_when_decorator_still_uses_platform_binding() {
        let vscode_config = VscodeConfig {
            select: vec!["SK504".to_string()],
            ..VscodeConfig::default()
        };
        let source = "from sys import platform\n\n@marker(platform == \"win32\")\ndef f() -> bool:\n    if platform == \"win32\":\n        a()\n        b()\n    else:\n        c()\n        d()\n    return True\n";
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: source.to_string(),
            vscode_config,
        });
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.code == "SK504")
            .expect("SK504 diagnostic");
        assert!(diagnostic.fix.is_none());
    }

    #[test]
    fn sk504_fix_is_fail_closed_for_other_binding_locations() {
        for source in [
            "from sys import platform\n\ndef f(value=platform):\n    if platform == \"win32\":\n        return value\n",
            "from sys import platform\n\ndef f(platform):\n    if platform == \"win32\":\n        return True\n",
            "from sys import platform\n\nvalue = [platform for _ in range(1)]\nif platform == \"win32\":\n    pass\n",
        ] {
            assert!(rewrite_platform_import(source).is_none(), "{source}");
        }
    }

    #[test]
    fn sk502_allows_import_sys_for_platform_or_version_info_guards() {
        let platform = "import sys

if sys.platform == \"win32\":
    pass
";
        assert!(!codes(platform, false).contains(&"SK502".to_string()));

        let version = "import sys

if sys.version_info >= (3, 12):
    pass
";
        assert!(!codes(version, false).contains(&"SK502".to_string()));
    }

    #[test]
    fn sk502_reports_import_sys_without_platform_or_version_info() {
        let found = codes(
            "import sys

print(sys.executable)
",
            false,
        );
        assert!(found.contains(&"SK502".to_string()));
    }

    #[test]
    fn sk502_ignores_sys_mentions_in_comments_and_strings() {
        let found = codes(
            "import sys
# sys.platform
text = \"sys.version_info\"
print(sys.executable)
",
            false,
        );
        assert!(found.contains(&"SK502".to_string()));
    }

    #[test]
    fn catches_future_annotations_import() {
        let found = codes("from __future__ import annotations\n", false);
        assert!(found.contains(&"SK508".to_string()));
    }

    #[test]
    fn future_annotations_are_not_public_all_symbols() {
        let vscode_config = VscodeConfig {
            strict: Some(true),
            ..VscodeConfig::default()
        };
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: "from __future__ import annotations\n\nclass Public:\n    pass\n".to_string(),
            vscode_config,
        });
        let all_fix = report
            .diagnostics
            .into_iter()
            .find(|diag| diag.code == "SK804")
            .and_then(|diag| diag.fix)
            .expect("SK804 fix exists");
        let all_line = all_fix
            .replacement
            .lines()
            .find(|line| line.starts_with("__all__"))
            .expect("__all__ line exists");
        assert!(!all_line.contains("annotations"));
    }
    #[test]
    fn sk404_allows_single_item_tuple_but_reports_multi_item_tuple_trailing_comma() {
        for source in [
            "x = (value,)\n",
            "for module in (module,):\n    pass\n",
            "return_value = call((module,))\n",
        ] {
            assert!(
                !codes(source, false).contains(&"SK404".to_string()),
                "source should be accepted: {source}"
            );
        }

        let found = codes("x = (a, b,)\n", false);
        assert!(found.contains(&"SK404".to_string()));
    }

    #[test]
    fn sk404_reports_call_trailing_comma_even_with_single_argument() {
        let found = codes("result = call(value,)\n", false);
        assert!(found.contains(&"SK404".to_string()));
    }

    #[test]
    fn sk404_tracks_nested_frames_across_lines() {
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: "from pathlib import (\n    Path,\n)\nvalue = (\n    ['é',],\n)\nresult = call(\n    value,\n)"
                .to_string(),
            vscode_config: VscodeConfig::default(),
        });
        let lines: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "SK404")
            .map(|diagnostic| diagnostic.line)
            .collect();
        assert_eq!(lines, [5, 8]);
    }

    #[test]
    fn sk502_allows_only_the_proven_ast_import_line() {
        for exports in [
            "__all__ = ('ast', 'parse_node')",
            "__all__: tuple[str, ...] = ('ast', 'parse_node')",
            "__all__ = ['ast', 'parse_node']",
        ] {
            let source = format!(
                "import ast  # stdlib module export\nimport os\n\n{exports}\n\n\
                def parse_node(node: ast.AST) -> ast.expr:\n    return ast.parse('42', mode='eval').body\n"
            );
            let actual: Vec<_> = analyze(AnalysisInput {
                path: PathBuf::from("example.py"),
                source,
                vscode_config: VscodeConfig::default(),
            })
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "SK502")
            .map(|diagnostic| diagnostic.line)
            .collect();
            assert_eq!(actual, [2], "{exports}");
        }
    }

    #[test]
    fn sk502_rejects_ast_reexports_with_shadowed_or_nonliteral_bindings() {
        for source in [
            "import ast\n",
            "import ast\n__all__ = ('parse_node',)\n",
            "import ast\n__all__ = make_exports('ast')\n",
            "import ast\n__all__ = ('ast', *extra)\n",
            "import ast\nif enabled:\n    __all__ = ('ast',)\n",
            "import ast\n__all__ = ['ast']\n__all__.clear()\n",
            "import ast\n__all__ = ['ast']\nalias = __all__\nalias.clear()\n",
            "import ast\n__all__ = ('ast',)\n__all__ = other\n",
            "import ast\n__all__ = ('ast',)\nast = other\n",
            "import ast\n__all__ = ('ast',)\n( ast := other )\n",
            "import ast\n__all__ = ('ast',)\ndel ast\n",
            "import ast\n__all__ = ('ast',)\nfrom elsewhere import substitute as ast\n",
            "import ast\n__all__ = ('ast',)\nfrom elsewhere import *\n",
            "import ast\n__all__ = ('ast',)\nif enabled:\n    ast = other\n",
            "import ast\n__all__ = ('ast',)\ndef shadow():\n    global ast\n    ast = other\n",
            "import ast\n__all__ = ('ast',)\nglobals()['ast'] = other\n",
            "import ast\n__all__ = ('ast',)\nａｓｔ = other\n",
            "import ast\nimport ast\n__all__ = ('ast',)\n",
            "import ast as ast\n__all__ = ('ast',)\n",
            "import ast as tree\n__all__ = ('tree',)\n",
            "import ast, os\n__all__ = ('ast',)\n",
            "if enabled:\n    import ast\n__all__ = ('ast',)\n",
        ] {
            assert!(
                codes(source, false).iter().any(|code| code == "SK502"),
                "{source}"
            );
        }
    }

    #[test]
    fn sk505_uses_identifier_boundaries_for_top_level_names() {
        let found = codes(
            "class GnssNavData(GlobalNavData):\n    pass\n\nclass NavData:\n    pass\n",
            false,
        );
        assert!(!found.contains(&"SK505".to_string()));
    }

    #[test]
    fn sk505_allows_deferred_function_method_async_and_lambda_body_lookups() {
        for source in [
            "def make() -> \"B\":\n    return B()\n\nclass B:\n    pass\n",
            "class A:\n    def make(self) -> \"B\":\n        return B()\n\nclass B:\n    pass\n",
            "async def make() -> \"B\":\n    return B()\n\nclass B:\n    pass\n",
            "make = lambda: B()\n\nclass B:\n    pass\n",
        ] {
            assert!(
                !codes(source, false).contains(&"SK505".to_string()),
                "deferred lookup must not be SK505: {source}"
            );
        }
    }

    #[test]
    fn sk505_allows_real_overload_groups_with_and_without_exports() {
        for exports in ["", "__all__ = (\"convert\",)\n"] {
            let source = format!(
                "from typing import Literal, overload\n{exports}\n@overload\ndef convert(value: Literal[0]) -> int:\n    ...\n\n@overload\ndef convert(value: Literal[1]) -> str:\n    ...\n\ndef convert(value: int) -> int | str:\n    return value if value == 0 else str(value)\n\nresult = convert(0)\n"
            );
            assert!(
                !codes(&source, false).contains(&"SK505".to_string()),
                "valid overload declarations are definitions, not eager calls: {source}"
            );
        }
    }

    #[test]
    fn sk505_allows_redefinitions_after_an_existing_binding() {
        for source in [
            "def value():\n    return 1\n\nfirst = value()\n\ndef value():\n    return 2\n\nsecond = value()\n",
            "class Value:\n    pass\n\nfirst = Value()\n\nclass Value:\n    pass\n\nsecond = Value()\n",
        ] {
            assert!(
                !codes(source, false).contains(&"SK505".to_string()),
                "the first real binding makes the intervening call valid: {source}"
            );
        }
    }

    #[test]
    fn sk505_keeps_real_early_use_before_overloads_once() {
        let source = "from typing import overload\nresult = later(0)\n\n@overload\ndef later(value: int) -> int:\n    ...\n\n@overload\ndef later(value: str) -> str:\n    ...\n\ndef later(value: int | str) -> int | str:\n    return value\n";
        assert_eq!(
            codes(source, false)
                .into_iter()
                .filter(|code| code == "SK505")
                .count(),
            1,
            "a real eager call before every binding still needs one diagnostic"
        );
    }

    #[test]
    fn sk505_keeps_eager_definition_phase_references_checked() {
        for source in [
            "INSTANCE = B()\n\nclass B:\n    pass\n",
            "def make(value = B()):\n    return value\n\nclass B:\n    pass\n",
            "@register(B)\ndef make():\n    pass\n\nclass B:\n    pass\n",
            "class A(B):\n    pass\n\nclass B:\n    pass\n",
        ] {
            assert!(
                codes(source, false).contains(&"SK505".to_string()),
                "eager lookup must remain SK505: {source}"
            );
        }
    }

    #[test]
    fn sk509_reports_init_or_post_init_after_regular_method_separately_from_sk505() {
        let found = codes("class Box:\n    def helper(self):\n        pass\n\n    def __init__(self):\n        pass\n\n    def __post_init__(self):\n        pass\n", false);
        assert!(found.contains(&"SK509".to_string()));
        assert!(!found.contains(&"SK505".to_string()));
    }

    #[test]
    fn sk509_allows_new_init_then_post_init_before_regular_methods() {
        let found = codes(
            "class Box:
    def __new__(cls):
        return super().__new__(cls)

    def __init__(self):
        pass

    def __post_init__(self):
        pass

    def helper(self):
        pass
",
            false,
        );
        assert!(!found.contains(&"SK509".to_string()));
    }

    #[test]
    fn sk509_reports_new_after_init_or_regular_method() {
        let after_init = codes(
            "class Box:
    def __init__(self):
        pass

    def __new__(cls):
        return super().__new__(cls)
",
            false,
        );
        assert!(after_init.contains(&"SK509".to_string()));

        let after_regular = codes(
            "class Box:
    def helper(self):
        pass

    def __new__(cls):
        return super().__new__(cls)
",
            false,
        );
        assert!(after_regular.contains(&"SK509".to_string()));
    }

    #[test]
    fn annotated_all_tuple_is_accepted_and_not_autofixed() {
        let vscode_config = VscodeConfig {
            strict: Some(true),
            ..VscodeConfig::default()
        };
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: "from typing import Final\n\n__all__: Final[tuple[str, ...]] = (\n    \"Public\"\n)\n\nclass Public:\n    pass\n".to_string(),
            vscode_config,
        });
        assert!(!report.diagnostics.iter().any(|diag| diag.code == "SK804"));
    }

    #[test]
    fn sk502_and_sk503_do_not_offer_unsafe_fixes() {
        let vscode_config = VscodeConfig {
            strict: Some(false),
            ..VscodeConfig::default()
        };
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: "import os\nimport __main__\n\nif os.name == \"nt\":\n    print(__main__.__file__)\n".to_string(),
            vscode_config,
        });
        for code in ["SK502", "SK503"] {
            let diag = report
                .diagnostics
                .iter()
                .find(|diag| diag.code == code)
                .expect("diagnostic exists");
            assert!(diag.fix.is_none(), "{code} must not have an unsafe fix");
        }
    }

    #[test]
    fn strings_continued_with_backslash_are_masked() {
        let found = codes("value = f\"prefix \\\n    name={name} \\\n\"\n", false);
        assert!(!found.contains(&"SK401".to_string()));
    }
    #[test]
    fn sk403_fix_is_not_bulk_safe() {
        let mut vscode_config = VscodeConfig::default();
        vscode_config.ignore.push("SK309".to_string());
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: "value = func(\n    first, second\n)".to_string(),
            vscode_config,
        });
        let fix = report
            .diagnostics
            .iter()
            .find(|diag| diag.code == "SK403")
            .and_then(|diag| diag.fix.as_ref())
            .expect("SK403 fix exists");
        assert!(!fix.safe);
    }

    #[test]
    fn sk804_includes_public_final_constants_and_single_tuple_comma() {
        let vscode_config = VscodeConfig {
            strict: Some(true),
            ..VscodeConfig::default()
        };
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: "from typing import Final\n\nPUBLIC: Final[int] = 1\n".to_string(),
            vscode_config,
        });
        let fix = report
            .diagnostics
            .iter()
            .find(|diag| diag.code == "SK804")
            .and_then(|diag| diag.fix.as_ref())
            .expect("SK804 fix exists");
        assert!(fix.replacement.contains("__all__ = (\"PUBLIC\",)"));
    }

    #[test]
    fn sk804_does_not_autofix_wildcard_imports() {
        let vscode_config = VscodeConfig {
            strict: Some(true),
            ..VscodeConfig::default()
        };
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: "from package import *\n\nclass Public:\n    pass\n".to_string(),
            vscode_config,
        });
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|diag| diag.code == "SK804")
            .expect("SK804 exists");
        assert!(diagnostic.fix.is_none());
    }

    #[test]
    fn sk804_inserts_before_first_statement_without_imports() {
        let vscode_config = VscodeConfig {
            strict: Some(true),
            ..VscodeConfig::default()
        };
        let report = analyze(AnalysisInput {
            path: PathBuf::from("example.py"),
            source: "class Public:\n    pass\n".to_string(),
            vscode_config,
        });
        let replacement = &report
            .diagnostics
            .iter()
            .find(|diag| diag.code == "SK804")
            .and_then(|diag| diag.fix.as_ref())
            .expect("SK804 fix exists")
            .replacement;
        assert!(replacement.starts_with("__all__ = (\"Public\",)\n\nclass Public:"));
    }
}

#[cfg(test)]
#[path = "syntax_evaluation_tests.rs"]
mod evaluation_tests;
