use regex::Regex;
use sklint_core::config::{load_pyproject_for_file, parse_inline_config};
use sklint_core::diagnostic::Span;
use sklint_core::module_refactor::{append_to_init, module_references, ModuleReference};
use sklint_core::{Diagnostic, EffectiveConfig, VscodeConfig};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const CODE: &str = "SK516";

#[derive(Debug)]
struct Repetition {
    path: PathBuf,
    target: Option<PathBuf>,
    root: PathBuf,
    directory: bool,
    into_init: bool,
}

impl Repetition {
    fn diagnostic(&self) -> Diagnostic {
        let path = display(&self.path);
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

fn display(path: &Path) -> String {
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

fn repetition(path: &Path, root: &Path, directory: bool) -> Option<Repetition> {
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

fn project_root(input: &Path, directory: bool, cwd: &Path) -> Option<PathBuf> {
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

fn excluded(path: &Path, exclude: Option<&Regex>) -> bool {
    exclude.is_some_and(|rule| rule.is_match(&display(path).replace('\\', "/")))
}

fn problem_paths(
    inputs: &[PathBuf],
    config: &VscodeConfig,
    exclude: Option<&Regex>,
) -> Result<Vec<Repetition>, String> {
    let cwd = env::current_dir().map_err(|error| error.to_string())?;
    let mut found = BTreeMap::new();
    let mut roots = BTreeMap::new();
    for input in inputs {
        if input == Path::new("-") {
            continue;
        }
        let input = std::path::absolute(input).map_err(|error| error.to_string())?;
        let directory = input.is_dir();
        let Some(root) = project_root(&input, directory, &cwd) else {
            continue;
        };
        let mut paths = BTreeMap::new();
        if directory {
            paths.insert(input.clone(), true);
        }
        for file in crate::files_for_path(&input)? {
            if excluded(&file, exclude) {
                continue;
            }
            if directory {
                for ancestor in file
                    .ancestors()
                    .skip(1)
                    .take_while(|path| path.starts_with(&input))
                {
                    paths.insert(ancestor.to_path_buf(), true);
                }
            }
            paths.insert(file, false);
        }
        for (path, directory) in paths {
            let start = if directory {
                path.as_path()
            } else {
                path.parent().unwrap_or(&root)
            };
            let path_root = roots
                .entry((root.clone(), start.to_path_buf()))
                .or_insert_with(|| {
                    project_root(&path, directory, &root).unwrap_or_else(|| root.clone())
                });
            if path == *path_root || excluded(&path, exclude) {
                continue;
            }
            let Some(candidate) = repetition(&path, path_root, directory) else {
                continue;
            };
            let project = load_pyproject_for_file(&path);
            if !project.errors.is_empty() {
                return Err(format!("{}: {}", display(&path), project.errors.join("; ")));
            }
            let inline = if directory {
                Default::default()
            } else {
                parse_inline_config(&fs::read_to_string(&path).unwrap_or_default())
            };
            if EffectiveConfig::resolve(config, &project, &inline).is_enabled(CODE) {
                found.insert(path, candidate);
            }
        }
    }
    Ok(found.into_values().collect())
}

pub(super) fn check(
    inputs: &[PathBuf],
    config: &VscodeConfig,
    exclude: &Regex,
) -> Result<Vec<Diagnostic>, String> {
    Ok(problem_paths(inputs, config, Some(exclude))?
        .iter()
        .map(Repetition::diagnostic)
        .collect())
}

fn module_path(root: &Path, path: &Path, directory: bool) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let relative = if directory {
        relative.to_path_buf()
    } else {
        relative.with_extension("")
    };
    let mut components: Vec<_> = relative
        .iter()
        .map(|name| name.to_str())
        .collect::<Option<_>>()?;
    if components.first() == Some(&"src") {
        components.remove(0);
    }
    if components.last() == Some(&"__init__") {
        components.pop();
    }
    Some(components.join("."))
}

fn project_references(root: &Path) -> Result<BTreeSet<ModuleReference>, String> {
    let mut references = BTreeSet::new();
    for file in crate::files_for_path(root)? {
        let Some(module) = module_path(root, &file, false) else {
            continue;
        };
        let package = if file.file_stem().and_then(|stem| stem.to_str()) == Some("__init__") {
            module.as_str()
        } else {
            module.rsplit_once('.').map_or("", |(package, _)| package)
        };
        let package: Vec<_> = package.split('.').filter(|part| !part.is_empty()).collect();
        let source =
            fs::read_to_string(&file).map_err(|error| format!("{}: {error}", display(&file)))?;
        references.extend(
            module_references(&display(&file), &source, &package)
                .map_err(|error| format!("{}: {error}", display(&file)))?,
        );
    }
    Ok(references)
}

struct Merge {
    original: String,
    appended: String,
    incoming: String,
}

struct Edit {
    issue: Repetition,
    target: PathBuf,
    merge: Option<Merge>,
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn entry_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn require_regular(path: &Path, directory: bool) -> Result<(), String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", display(path)))?;
    if (directory && metadata.is_dir()) || (!directory && metadata.is_file()) {
        Ok(())
    } else {
        Err(format!(
            "{} is not a regular {}",
            display(path),
            if directory { "directory" } else { "file" }
        ))
    }
}

fn plan(issues: Vec<Repetition>) -> Result<Vec<Edit>, String> {
    let mut targets = BTreeSet::new();
    let mut references = BTreeMap::new();
    let mut destinations = BTreeMap::new();
    let mut edits = Vec::new();
    for issue in issues {
        let target = issue
            .target
            .clone()
            .ok_or_else(|| format!("{CODE} {} needs a new directory name", display(&issue.path)))?;
        let failure = |reason: &str| format!("{CODE} {}: {reason}", display(&issue.path));
        // A shared destination must never depend on the order of the renames,
        // including on case-insensitive filesystems.
        if !targets.insert(target.to_string_lossy().to_lowercase()) {
            return Err(failure(&format!(
                "multiple paths target {}",
                display(&target)
            )));
        }
        require_regular(&issue.root, true)?;
        require_regular(&issue.path, issue.directory)?;
        let mut entry = issue.path.parent();
        while let Some(parent) = entry.filter(|path| *path != issue.root) {
            require_regular(parent, true)?;
            entry = parent.parent();
        }

        let old = module_path(&issue.root, &issue.path, issue.directory)
            .filter(|module| !module.is_empty())
            .ok_or_else(|| failure("cannot determine the Python module name"))?;
        let refs = match references.entry(issue.root.clone()) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(project_references(&issue.root)?)
            }
        };
        let within_old = |name: &str| {
            name == old
                || name
                    .strip_prefix(&old)
                    .is_some_and(|rest| rest.starts_with('.'))
        };
        if let Some(reference) = refs.iter().find(|reference| {
            within_old(&reference.name)
                && !(issue.directory
                    && reference.relative_anchor.as_deref().is_some_and(within_old))
        }) {
            return Err(failure(&format!(
                "project source still references {}",
                reference.name
            )));
        }

        if !issue.into_init {
            let module_path = if issue.directory {
                target.clone()
            } else {
                target.with_extension("")
            };
            let key = module_path.to_string_lossy().to_lowercase();
            if destinations
                .insert(key, issue.directory)
                .is_some_and(|directory| directory != issue.directory)
            {
                return Err(failure(
                    "a module and a directory would acquire the same import name",
                ));
            }
            let competing = if issue.directory {
                vec![with_suffix(&target, ".py"), with_suffix(&target, ".pyi")]
            } else {
                vec![target.with_extension("")]
            };
            for path in competing {
                if entry_exists(&path).map_err(|error| failure(&error.to_string()))? {
                    return Err(failure(&format!(
                        "destination module conflicts with {}",
                        display(&path)
                    )));
                }
            }
        }

        let merge = if entry_exists(&target).map_err(|error| failure(&error.to_string()))? {
            if !issue.into_init {
                return Err(failure(&format!(
                    "destination {} already exists",
                    display(&target)
                )));
            }
            require_regular(&target, false)?;
            let original =
                fs::read_to_string(&target).map_err(|error| failure(&error.to_string()))?;
            let incoming =
                fs::read_to_string(&issue.path).map_err(|error| failure(&error.to_string()))?;
            let appended = append_to_init(&display(&target), &original, &incoming)
                .map_err(|error| failure(&error))?;
            Some(Merge {
                original,
                appended,
                incoming,
            })
        } else {
            None
        };
        edits.push(Edit {
            issue,
            target,
            merge,
        });
    }
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.issue.path.components().count()));
    Ok(edits)
}

fn lock_project(root: &Path) -> Result<fs::File, String> {
    require_regular(root, true)?;
    let canonical = fs::canonicalize(root).map_err(|error| error.to_string())?;
    let mut hash = DefaultHasher::new();
    canonical.hash(&mut hash);
    let path = env::temp_dir().join(format!("sklint-path-renames-{:016x}.lock", hash.finish()));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|error| format!("{}: {error}", display(root)))?;
    file.try_lock()
        .map_err(|error| format!("could not lock {} for path changes: {error}", display(root)))?;
    Ok(file)
}

pub(super) fn format(
    inputs: &[PathBuf],
    config: &VscodeConfig,
    check: bool,
) -> Result<i32, String> {
    if inputs.iter().any(|path| path == Path::new("-")) {
        return Err("--rename-paths requires filesystem input".into());
    }
    let issues = problem_paths(inputs, config, None)?;
    let roots: BTreeSet<_> = issues.iter().map(|issue| issue.root.clone()).collect();
    let mut locks = Vec::new();
    if !check {
        for root in &roots {
            if issues
                .iter()
                .any(|issue| issue.directory && root.starts_with(&issue.path))
            {
                return Err(format!(
                    "{CODE} a project root would move during path formatting"
                ));
            }
            locks.push(lock_project(root)?);
        }
    }
    let edits = plan(issues)?;
    for edit in &edits {
        let verb = if edit.merge.is_some() {
            "append to"
        } else {
            "rename to"
        };
        if !check {
            edit.apply()
                .map_err(|error| format!("{}: {error}", display(&edit.issue.path)))?;
        }
        println!(
            "{CODE} {} {verb} {}",
            display(&edit.issue.path),
            display(&edit.target)
        );
    }
    Ok(i32::from(check && !edits.is_empty()))
}

impl Edit {
    fn apply(&self) -> io::Result<()> {
        if let Some(merge) = &self.merge {
            if fs::read(&self.target)? != merge.original.as_bytes()
                || fs::read(&self.issue.path)? != merge.incoming.as_bytes()
            {
                return Err(io::Error::other("a merge input changed during planning"));
            }
            replace_file(&self.target, &merge.appended)?;
            if let Err(error) = fs::remove_file(&self.issue.path) {
                if fs::read(&self.issue.path)
                    .is_ok_and(|source| source == merge.incoming.as_bytes())
                    && fs::read(&self.target)
                        .is_ok_and(|target| target == merge.appended.as_bytes())
                {
                    replace_file(&self.target, &merge.original)?;
                }
                return Err(error);
            }
        } else if self.issue.directory {
            if entry_exists(&self.target)? {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "destination now exists",
                ));
            }
            fs::rename(&self.issue.path, &self.target)?;
        } else {
            // Linking creates the new name atomically, without replacing an
            // existing file even if it appeared after the preflight.
            fs::hard_link(&self.issue.path, &self.target)?;
            if let Err(error) = fs::remove_file(&self.issue.path) {
                fs::remove_file(&self.target)?;
                return Err(error);
            }
        }
        Ok(())
    }
}

fn replace_file(path: &Path, source: &str) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let sibling = path.with_file_name(format!(
        ".sklint-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut temp = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&sibling)?;
    let result = temp
        .write_all(source.as_bytes())
        .and_then(|()| temp.set_permissions(fs::metadata(path)?.permissions()))
        .and_then(|()| temp.sync_all());
    drop(temp);
    let result = result.and_then(|()| fs::rename(&sibling, path));
    if result.is_err() {
        let _ = fs::remove_file(&sibling);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_formatters_cannot_edit_the_same_project_concurrently() {
        let root = env::temp_dir().join(format!("sklint-path-lock-test-{}", std::process::id()));
        fs::create_dir(&root).expect("scratch project");
        let first = lock_project(&root).expect("first lock");
        assert!(lock_project(&root).is_err());
        drop(first);
        let second = lock_project(&root).expect("lock available again");
        drop(second);
        fs::remove_dir(&root).expect("remove empty scratch project");
    }

    #[test]
    fn removes_whole_words_from_all_project_ancestors() {
        let root = Path::new("workspace");
        let target =
            |path, dir| repetition(Path::new(path), root, dir).and_then(|item| item.target);
        assert_eq!(
            target("workspace/serial/usb/serial_usb_socket.py", false),
            Some(PathBuf::from("workspace/serial/usb/socket.py")),
        );
        assert_eq!(
            target("workspace/serial/serial_wire", true),
            Some(PathBuf::from("workspace/serial/wire")),
        );
        assert_eq!(
            target("workspace/serial/serial.py", false),
            Some(PathBuf::from("workspace/serial/__init__.py")),
        );
        assert_eq!(
            target("workspace/serial/serial_wire.legacy.py", false),
            Some(PathBuf::from("workspace/serial/wire.legacy.py"))
        );
        assert_eq!(target("workspace/serial/serialization.py", false), None);
        assert_eq!(target("workspace/serial/__init__.py", false), None);
        assert_eq!(target("workspace/workspace_socket.py", false), None);
    }
}
