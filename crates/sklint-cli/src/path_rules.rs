use regex::Regex;
use sklint_core::config::{load_pyproject_for_file, parse_inline_config};
use sklint_core::diagnostic::Span;
use sklint_core::module_refactor::{
    append_to_init, check_merge_source, eager_imports, module_bindings, mutates_member,
    rewrite_imports, InitReexports, ModuleMove,
};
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

fn plan_paths(issues: Vec<Repetition>) -> Result<Vec<Edit>, String> {
    let mut targets = BTreeSet::new();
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

        if entry_exists(&target).map_err(|error| failure(&error.to_string()))? {
            if !issue.into_init {
                return Err(failure(&format!(
                    "destination {} already exists",
                    display(&target)
                )));
            }
            require_regular(&target, false)?;
        }
        edits.push(Edit {
            issue,
            target,
            merge: None,
        });
    }
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.issue.path.components().count()));
    Ok(edits)
}

struct TextChange {
    path: PathBuf,
    before: String,
    after: String,
}

struct Plan {
    paths: Vec<Edit>,
    imports: Vec<TextChange>,
}

fn relocated(path: &Path, edits: &[Edit]) -> PathBuf {
    let mut result = path.to_path_buf();
    for edit in edits {
        if result == edit.issue.path {
            result = edit.target.clone();
        } else if edit.issue.directory {
            if let Ok(suffix) = result.strip_prefix(&edit.issue.path) {
                result = edit.target.join(suffix);
            }
        }
    }
    result
}

fn package_for(root: &Path, path: &Path) -> Result<String, String> {
    let module = module_path(root, path, false)
        .ok_or_else(|| format!("{CODE} {}: cannot resolve the module path", display(path)))?;
    let package = if path.file_stem().and_then(|stem| stem.to_str()) == Some("__init__") {
        module.clone()
    } else {
        module
            .rsplit_once('.')
            .map_or(String::new(), |(package, _)| package.to_owned())
    };
    Ok(package)
}

fn read_source(path: &Path) -> Result<String, String> {
    require_regular(path, false)?;
    fs::read_to_string(path).map_err(|error| format!("{}: {error}", display(path)))
}

fn module_index<'a>(
    root: &Path,
    initializer: &Path,
    originals: &'a BTreeMap<PathBuf, String>,
) -> BTreeMap<String, &'a Path> {
    originals
        .keys()
        .filter(|file| file.extension() == initializer.extension())
        .filter_map(|file| module_path(root, file, false).map(|name| (name, file.as_path())))
        .collect()
}

fn module_prefixes(name: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(name), |name| {
        name.rsplit_once('.').map(|(parent, _)| parent)
    })
}

fn check_package_member(edit: &Edit, originals: &BTreeMap<PathBuf, String>) -> Result<(), String> {
    let Some(parent) = edit.issue.path.parent() else {
        return Ok(());
    };
    let member = if edit.issue.directory {
        Path::file_name
    } else {
        Path::file_stem
    };
    let old_name = member(&edit.issue.path).and_then(|name| name.to_str());
    let new_name = (!edit.issue.into_init)
        .then(|| member(&edit.target).and_then(|name| name.to_str()))
        .flatten();
    let members: Vec<_> = [old_name, new_name].into_iter().flatten().collect();
    for extension in ["py", "pyi"] {
        let init = parent.join(format!("__init__.{extension}"));
        if let Some(source) = originals.get(&init) {
            let names = module_bindings(&display(&init), source)
                .map_err(|error| format!("{}: {error}", display(&init)))?;
            if names.contains("__getattr__") {
                return Err(format!(
                    "{} dynamically supplies package members through __getattr__",
                    display(&init)
                ));
            }
            if let Some(name) = members.iter().find(|name| names.contains(**name)) {
                return Err(format!(
                    "{} already defines package member {name}",
                    display(&init)
                ));
            }
            let root = &edit.issue.root;
            let modules = module_index(root, &init, originals);
            let mut pending = vec![(init.as_path(), false)];
            let mut seen = BTreeSet::new();
            while let Some((file, dispatched)) = pending.pop() {
                if !seen.insert((file, dispatched)) {
                    continue;
                }
                let source = &originals[file];
                let path = display(file);
                if mutates_member(&path, source, &members)? {
                    return Err(format!(
                        "{path} can assign a package member being relocated"
                    ));
                }
                let package = package_for(root, file)?;
                let (dependencies, dispatches) =
                    eager_imports(&path, source, &package, dispatched)?;
                for imported in dependencies {
                    pending.extend(
                        module_prefixes(&imported)
                            .filter_map(|name| modules.get(name))
                            .map(|&path| (path, dispatches)),
                    );
                }
            }
        }
    }
    Ok(())
}

fn check_initializer_order(
    edit: &Edit,
    movement: &ModuleMove,
    originals: &BTreeMap<PathBuf, String>,
) -> Result<(), String> {
    if !originals.contains_key(&edit.target) {
        return Ok(());
    }
    let root = &edit.issue.root;
    let package = package_for(root, &edit.target)?;
    let declarations = module_bindings(&display(&edit.issue.path), &originals[&edit.issue.path])?;
    let added: BTreeSet<_> = declarations
        .into_iter()
        .map(|name| format!("{package}.{name}"))
        .collect();
    let modules = module_index(root, &edit.target, originals);
    let mut pending = vec![(edit.target.as_path(), false)];
    let mut seen = BTreeSet::new();
    while let Some((file, dispatched)) = pending.pop() {
        if !seen.insert((file, dispatched)) {
            continue;
        }
        let source = &originals[file];
        let package = package_for(root, file)?;
        let (dependencies, dispatches) =
            eager_imports(&display(file), source, &package, dispatched)?;
        for imported in dependencies {
            for module in module_prefixes(&imported) {
                if added.contains(module) || module == movement.old {
                    if file != edit.target {
                        return Err(format!(
                            "{} loads {}, which imports {module} before the new definitions are available",
                            display(&edit.target),
                            display(file)
                        ));
                    }
                    // Direct re-exports are checked separately during the import rewrite.
                } else if let Some(&path) = modules.get(module) {
                    // Importing the partly initialized package does not run its body again.
                    if path != edit.target {
                        pending.push((path, dispatches));
                    }
                }
            }
        }
    }
    Ok(())
}

fn plan(issues: Vec<Repetition>) -> Result<Plan, String> {
    let mut paths = plan_paths(issues)?;
    let roots: BTreeSet<_> = paths.iter().map(|edit| edit.issue.root.clone()).collect();
    let mut imports = Vec::new();
    for root in roots {
        let own: Vec<_> = paths
            .iter()
            .filter(|edit| edit.issue.root == root)
            .collect();
        let moves: Vec<_> = own
            .iter()
            .map(|edit| {
                let old = module_path(&root, &edit.issue.path, edit.issue.directory);
                let final_path = relocated(&edit.issue.path, &paths);
                let new = module_path(&root, &final_path, edit.issue.directory);
                match (old, new) {
                    (Some(old), Some(new)) if !old.is_empty() && !new.is_empty() => {
                        Ok(ModuleMove {
                            old,
                            new,
                            into_init: edit.issue.into_init,
                        })
                    }
                    _ => Err(format!(
                        "{CODE} {}: cannot resolve both module names",
                        display(&edit.issue.path)
                    )),
                }
            })
            .collect::<Result<_, String>>()?;
        let originals: BTreeMap<_, _> = crate::files_for_path(&root)?
            .into_iter()
            .filter(|file| project_root(file, false, &root).as_deref() == Some(root.as_path()))
            .map(|file| read_source(&file).map(|source| (file, source)))
            .collect::<Result<_, _>>()?;
        for (edit, movement) in own.iter().zip(&moves) {
            if !edit.issue.directory && !originals.contains_key(&edit.issue.path) {
                return Err(format!(
                    "{CODE} {}: source is outside the project scan",
                    display(&edit.issue.path)
                ));
            }
            let guard = || {
                check_package_member(edit, &originals)?;
                if edit.issue.into_init {
                    let existing = originals.get(&edit.target).map_or("", String::as_str);
                    check_merge_source(
                        &display(&edit.issue.path),
                        existing,
                        &originals[&edit.issue.path],
                    )?;
                    check_initializer_order(edit, movement, &originals)?;
                }
                Ok::<_, String>(())
            };
            guard().map_err(|error| format!("{CODE} {}: {error}", display(&edit.issue.path)))?;
        }
        let mut contents = BTreeMap::new();
        for (file, source) in &originals {
            let old_package = package_for(&root, file)?;
            let target = relocated(file, &paths);
            let new_package = package_for(&root, &target)?;
            let export_source = own
                .iter()
                .zip(&moves)
                .find(|(edit, _)| edit.issue.into_init && edit.target == *file)
                .map(|(edit, movement)| {
                    let source = originals.get(&edit.issue.path).ok_or_else(|| {
                        format!(
                            "{} is outside the project source scan",
                            display(&edit.issue.path)
                        )
                    })?;
                    module_bindings(&display(&edit.issue.path), source)
                        .map(|names| (movement.old.as_str(), names))
                })
                .transpose()?;
            let reexports = export_source.as_ref().map(|(module, names)| InitReexports {
                old_module: module,
                exported: names,
            });
            let rewritten = rewrite_imports(
                &display(file),
                source,
                &old_package,
                &new_package,
                &moves,
                reexports,
            )
            .map_err(|error| format!("{CODE} {}: {error}", display(file)))?;
            if rewritten != *source {
                contents.insert(file.clone(), rewritten);
            }
        }
        for edit in paths
            .iter_mut()
            .filter(|edit| edit.issue.root == root && edit.issue.into_init)
        {
            if let Some(original) = originals.get(&edit.target) {
                let incoming = originals.get(&edit.issue.path).ok_or_else(|| {
                    format!("{} changed after discovery", display(&edit.issue.path))
                })?;
                let added = contents.remove(&edit.issue.path);
                let existing = contents.remove(&edit.target);
                let appended = append_to_init(
                    &display(&edit.target),
                    existing.as_deref().unwrap_or(original),
                    added.as_deref().unwrap_or(incoming),
                )
                .map_err(|error| format!("{CODE} {}: {error}", display(&edit.issue.path)))?;
                edit.merge = Some(Merge {
                    original: original.clone(),
                    appended,
                    incoming: incoming.clone(),
                });
            }
        }
        imports.extend(contents.into_iter().map(|(path, after)| {
            let before = originals[&path].clone();
            TextChange {
                path,
                before,
                after,
            }
        }));
    }
    Ok(Plan { paths, imports })
}

impl TextChange {
    fn apply(&self) -> io::Result<()> {
        replace_if_unchanged(&self.path, &self.before, &self.after)
    }

    fn undo(&self) -> io::Result<()> {
        replace_if_unchanged(&self.path, &self.after, &self.before)
    }
}

fn replace_if_unchanged(path: &Path, before: &str, after: &str) -> io::Result<()> {
    if fs::read(path)? != before.as_bytes() {
        return Err(io::Error::other(
            "the source changed during path formatting",
        ));
    }
    replace_file(path, after)
}

impl Plan {
    fn apply(&self) -> Result<(), String> {
        let mut changed = 0;
        let mut moved = 0;
        let result: Result<(), String> = (|| {
            for edit in &self.imports {
                edit.apply()
                    .map_err(|error| format!("{}: {error}", display(&edit.path)))?;
                changed += 1;
            }
            for edit in &self.paths {
                edit.apply()
                    .map_err(|error| format!("{}: {error}", display(&edit.issue.path)))?;
                moved += 1;
            }
            Ok(())
        })();
        if let Err(mut failure) = result {
            for edit in self.paths[..moved].iter().rev() {
                if let Err(error) = edit.undo() {
                    failure.push_str(&format!(
                        "\nCould not restore {}: {error}",
                        display(&edit.issue.path)
                    ));
                }
            }
            for edit in self.imports[..changed].iter().rev() {
                if let Err(error) = edit.undo() {
                    failure.push_str(&format!(
                        "\nCould not restore {}: {error}",
                        display(&edit.path)
                    ));
                }
            }
            return Err(failure);
        }
        Ok(())
    }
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
    let plan = plan(issues)?;
    if !check {
        plan.apply()?;
    }
    for edit in &plan.paths {
        let verb = if edit.merge.is_some() {
            "append to"
        } else {
            "rename to"
        };
        println!(
            "{CODE} {} {verb} {}",
            display(&edit.issue.path),
            display(&edit.target)
        );
    }
    for edit in &plan.imports {
        println!("{CODE} update imports in {}", display(&edit.path));
    }
    Ok(i32::from(check && !plan.paths.is_empty()))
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
    fn undo(&self) -> io::Result<()> {
        if entry_exists(&self.issue.path)? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "original path reappeared",
            ));
        }
        if let Some(merge) = &self.merge {
            if fs::read(&self.target)? != merge.appended.as_bytes() {
                return Err(io::Error::other("the combined initializer changed"));
            }
            let mut original = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&self.issue.path)?;
            original.write_all(merge.incoming.as_bytes())?;
            original.sync_all()?;
            replace_file(&self.target, &merge.original)?;
        } else {
            fs::rename(&self.target, &self.issue.path)?;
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
    fn refuses_renames_which_change_package_member_resolution() {
        let root = Path::new("workspace");
        let path = root.join("serial/serial_socket.py");
        let issue = repetition(&path, root, false).unwrap();
        let edit = Edit {
            target: issue.target.clone().unwrap(),
            issue,
            merge: None,
        };
        for binding in ["serial_socket", "socket", "__getattr__"] {
            let originals = BTreeMap::from([(
                root.join("serial/__init__.py"),
                format!("{binding} = sentinel\n"),
            )]);
            assert!(check_package_member(&edit, &originals)
                .unwrap_err()
                .contains(binding));
        }
    }

    #[test]
    fn refuses_merge_when_an_eager_dependency_imports_the_old_module() {
        let root = Path::new("workspace");
        let path = root.join("serial/serial.py");
        let issue = repetition(&path, root, false).unwrap();
        let edit = Edit {
            target: issue.target.clone().unwrap(),
            issue,
            merge: None,
        };
        let movement = ModuleMove {
            old: "serial.serial".into(),
            new: "serial".into(),
            into_init: true,
        };
        let dependency = root.join("serial/consumer.py");
        let mut originals = BTreeMap::from([
            (edit.target.clone(), "from .consumer import result\n".into()),
            (
                dependency.clone(),
                "from .serial import Worker\nresult = Worker\n".into(),
            ),
            (path, "class Worker: pass\n".into()),
        ]);
        assert!(check_initializer_order(&edit, &movement, &originals)
            .unwrap_err()
            .contains("serial.serial before the new definitions are available"));
        originals.insert(
            dependency.clone(),
            "from . import Worker\nresult = Worker\n".into(),
        );
        assert!(check_initializer_order(&edit, &movement, &originals)
            .unwrap_err()
            .contains("serial.Worker before the new definitions are available"));
        originals.insert(
            dependency.clone(),
            "import serial as package\nresult = package.Worker\n".into(),
        );
        assert!(check_initializer_order(&edit, &movement, &originals)
            .unwrap_err()
            .contains("serial.Worker before the new definitions are available"));
        originals.insert(
            dependency,
            "def result():\n    from .serial import Worker\n    return Worker\n".into(),
        );
        assert!(check_initializer_order(&edit, &movement, &originals).is_ok());
        originals
            .get_mut(&root.join("serial/consumer.py"))
            .unwrap()
            .push_str("result()\n");
        assert!(check_initializer_order(&edit, &movement, &originals)
            .unwrap_err()
            .contains("serial.serial before the new definitions are available"));
        originals.insert(
            root.join("serial/consumer.py"),
            "from . import helper\nresult = helper.read()\n".into(),
        );
        originals.insert(
            root.join("serial/helper.py"),
            "def read():\n    from . import Worker\n    return Worker\n".into(),
        );
        assert!(check_initializer_order(&edit, &movement, &originals)
            .unwrap_err()
            .contains("serial.Worker before the new definitions are available"));
    }

    #[test]
    fn restores_imports_and_previous_moves_when_a_destination_appears() {
        let root = env::temp_dir().join(format!("sklint-path-rollback-{}", std::process::id()));
        fs::create_dir(&root).expect("scratch project");
        let caller = root.join("caller.py");
        let before = "import serial.serial_a\n";
        fs::write(&caller, before).unwrap();
        let make_move = |name| {
            let path = root.join(format!("serial_{name}.py"));
            let target = root.join(format!("{name}.py"));
            fs::write(&path, "pass\n").unwrap();
            Edit {
                issue: Repetition {
                    path,
                    root: root.clone(),
                    target: Some(target.clone()),
                    directory: false,
                    into_init: false,
                },
                target,
                merge: None,
            }
        };
        let first = make_move("a");
        let second = make_move("b");
        fs::write(&second.target, "# another writer\n").unwrap();
        let plan = Plan {
            paths: vec![first, second],
            imports: vec![TextChange {
                path: caller.clone(),
                before: before.to_owned(),
                after: "import serial.a\n".to_owned(),
            }],
        };
        assert!(plan.apply().is_err());
        assert_eq!(fs::read_to_string(&caller).unwrap(), before);
        assert!(plan.paths.iter().all(|edit| edit.issue.path.is_file()));
        assert!(!plan.paths[0].target.exists());
        assert_eq!(
            fs::read_to_string(&plan.paths[1].target).unwrap(),
            "# another writer\n"
        );
        for path in [
            caller,
            root.join("serial_a.py"),
            root.join("serial_b.py"),
            root.join("b.py"),
        ] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }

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
