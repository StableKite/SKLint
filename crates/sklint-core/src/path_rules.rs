use crate::diagnostic::{Diagnostic, Span};
use std::collections::BTreeSet;
use std::env;
use std::path::{Path, PathBuf};

pub const CODE: &str = "SK516";

#[derive(Debug)]
pub struct Repetition {
    pub path: PathBuf,
    pub target: Option<PathBuf>,
    pub root: PathBuf,
    pub directory: bool,
    pub into_init: bool,
}

impl Repetition {
    pub fn diagnostic(&self, path: String) -> Diagnostic {
        let message = self.target.as_ref().map_or_else(
            || "Directory name consists entirely of words from its ancestors".to_owned(),
            |target| {
                format!(
                    "Path name repeats words from its ancestors; use {}",
                    display(target)
                )
            },
        );
        Diagnostic::new(CODE, message, path, Span::new(1, 1, 1, 1), "warning")
    }
}

pub fn display(path: &Path) -> String {
    env::current_dir()
        .ok()
        .and_then(|cwd| path.strip_prefix(cwd).ok().map(Path::to_path_buf))
        .unwrap_or_else(|| path.to_path_buf())
        .display()
        .to_string()
}

fn words(name: &str) -> impl Iterator<Item = &str> {
    name.split(['_', '-']).filter(|word| !word.is_empty())
}

pub fn repetition(path: &Path, root: &Path, directory: bool) -> Option<Repetition> {
    let name = if directory {
        path.file_name()?
    } else {
        path.file_stem()?
    }
    .to_str()?;
    if name.starts_with("__") && name.ends_with("__") {
        return None;
    }
    let mut ancestors = BTreeSet::new();
    for piece in path.parent()?.strip_prefix(root).ok()?.components() {
        ancestors.extend(words(piece.as_os_str().to_str()?).map(str::to_lowercase));
    }
    let all: Vec<_> = words(name).collect();
    let remaining: Vec<_> = all
        .iter()
        .copied()
        .filter(|word| !ancestors.contains(&word.to_lowercase()))
        .collect();
    if remaining.len() == all.len() {
        return None;
    }
    let into_init = remaining.is_empty() && !directory;
    let target = if into_init {
        Some(
            path.with_file_name("__init__")
                .with_extension(path.extension()?),
        )
    } else if remaining.is_empty() {
        None
    } else {
        let separator = if name.trim_start_matches('_').contains('_') {
            "_"
        } else {
            "-"
        };
        let leading = &name[..name.len() - name.trim_start_matches('_').len()];
        let file_name = format!("{leading}{}", remaining.join(separator));
        Some(path.with_file_name(if directory {
            file_name
        } else {
            format!("{file_name}.{}", path.extension()?.to_str()?)
        }))
    };
    Some(Repetition {
        path: path.to_path_buf(),
        target,
        root: root.to_path_buf(),
        directory,
        into_init,
    })
}

pub fn project_root(input: &Path, directory: bool, cwd: &Path) -> Option<PathBuf> {
    let start = if directory { input } else { input.parent()? };
    start
        .ancestors()
        .find(|path| path.join("pyproject.toml").is_file() || path.join(".git").exists())
        .or_else(|| {
            if start.starts_with(cwd) {
                Some(cwd)
            } else {
                start.parent()
            }
        })
        .map(Path::to_path_buf)
}

pub(crate) fn check_module(path: &Path) -> Option<Diagnostic> {
    if !matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("py" | "pyi")
    ) {
        return None;
    }
    let absolute = std::path::absolute(path).ok()?;
    let root = project_root(&absolute, false, &env::current_dir().ok()?)?;
    repetition(&absolute, &root, false).map(|issue| issue.diagnostic(path.display().to_string()))
}
