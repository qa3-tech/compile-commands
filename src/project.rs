//! Effects every subcommand shares: reading the config and the environment,
//! finding source files, rendering and writing the compilation database.

use crate::cli::Options;
use crate::core::config::{self, ConfigParse, SourceGroup};
use crate::core::discovery;
use crate::core::entries::{self, GroupFiles};
use crate::core::plan::{self, Environment, Plan, Planned, Request};
use crate::core::targets;
use std::fs;
use std::path::{Path, PathBuf};

/// Deepest directory level walked below a source directory.
const MAX_DEPTH: usize = 64;
/// Most files accepted from one walk or one project.
const MAX_FILES: usize = 100_000;

/// A rendered compilation database and what produced it.
pub struct Rendered {
    pub text: String,
    pub entry_count: usize,
    pub warnings: Vec<String>,
    pub plan: Plan,
    pub groups: Vec<GroupFiles>,
}

pub struct Discovery {
    pub groups: Vec<GroupFiles>,
    pub warnings: Vec<String>,
}

struct PendingDirectory {
    path: PathBuf,
    depth: usize,
}

enum EntryKind {
    Directory,
    File,
    Other,
}

#[must_use]
pub fn read_environment() -> Environment {
    let variable =
        |name: &str| std::env::var_os(name).map(|value| value.to_string_lossy().into_owned());
    Environment {
        cc: variable("CC"),
        cflags: variable("CFLAGS"),
        cppflags: variable("CPPFLAGS"),
        ldflags: variable("LDFLAGS"),
        ar: variable("AR"),
    }
}

#[must_use]
pub fn request(options: &Options) -> Request {
    Request {
        mode: options.mode.clone(),
        target_names: options.target_names.clone(),
        platform: targets::platform_from_os(std::env::consts::OS),
    }
}

/// The working directory, or a printed error.
#[must_use]
pub fn current_directory() -> Option<PathBuf> {
    match std::env::current_dir() {
        Ok(directory) => Some(directory),
        Err(error) => {
            eprintln!("error: cannot read the current directory: {error}");
            None
        }
    }
}

/// Reads and parses the config, then plans.
///
/// # Errors
/// A message when the config cannot be read, is invalid, or plans invalid.
pub fn load_plan(
    options: &Options,
    environment: &Environment,
    directory: &Path,
) -> Result<Plan, String> {
    let config_text = fs::read_to_string(directory.join(&options.config_path))
        .map_err(|error| format!("cannot read '{}': {error}", options.config_path))?;
    let config = match config::parse(&config_text) {
        ConfigParse::Parsed(config) => config,
        ConfigParse::Invalid(message) => {
            return Err(format!("invalid '{}': {message}", options.config_path));
        }
    };
    match plan::plan(&config, environment, &request(options)) {
        Planned::Ready(plan) => Ok(*plan),
        Planned::Invalid(message) => Err(message),
    }
}

/// Reads the config, plans, finds sources and renders the JSON, without writing.
///
/// # Errors
/// A message when the config cannot be read or is invalid, a source directory
/// cannot be read or is too large, or no source file is found.
pub fn render_project(
    options: &Options,
    environment: &Environment,
    directory: &Path,
) -> Result<Rendered, String> {
    let plan = load_plan(options, environment, directory)?;
    let found = discover(&plan.groups, &plan, directory)?;
    let built = entries::build(&plan, &directory.to_string_lossy(), &found.groups);
    if built.entries.is_empty() {
        return Err("no source files found in the selected source groups".to_string());
    }
    let duplicate_warnings = built.duplicates.iter().map(duplicate_warning);
    Ok(Rendered {
        text: entries::render(&built.entries),
        entry_count: built.entries.len(),
        warnings: found
            .warnings
            .into_iter()
            .chain(duplicate_warnings)
            .collect(),
        plan,
        groups: found.groups,
    })
}

#[must_use]
pub fn duplicate_warning(duplicate: &entries::Duplicate) -> String {
    format!(
        "'{}' is in groups '{}' and '{}'; using '{}'",
        duplicate.file, duplicate.kept_group, duplicate.skipped_group, duplicate.kept_group
    )
}

/// Writes text unless the file already holds it, through a temporary file and
/// a rename so a reader never sees a half-written file. Returns whether it wrote.
///
/// # Errors
/// A message when the file cannot be written or renamed.
pub fn write_if_changed(path: &Path, text: &str) -> Result<bool, String> {
    if fs::read_to_string(path).is_ok_and(|existing| existing == text) {
        return Ok(false);
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".c2-tmp");
    let temporary = PathBuf::from(temporary);
    fs::write(&temporary, text)
        .map_err(|error| format!("cannot write '{}': {error}", temporary.display()))?;
    fs::rename(&temporary, path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("cannot replace '{}': {error}", path.display())
    })?;
    Ok(true)
}

/// Finds each group's source files, sorted, using the plan's extensions and
/// exclude patterns. A missing source directory is a warning; an unreadable
/// or oversized one is an error.
///
/// # Errors
/// A message when a directory cannot be read, is nested too deep, or holds
/// more than the file limit.
pub fn discover(
    groups: &[SourceGroup],
    plan: &Plan,
    directory: &Path,
) -> Result<Discovery, String> {
    let mut found = Discovery {
        groups: Vec::new(),
        warnings: Vec::new(),
    };
    let mut total_files = 0;
    for group in groups {
        let files = group_files(group, plan, directory, &mut found.warnings)?;
        total_files += files.len();
        if total_files > MAX_FILES {
            return Err(format!(
                "more than {MAX_FILES} source files; narrow source_dirs or exclude_patterns"
            ));
        }
        found.groups.push(GroupFiles {
            group_name: group.name.clone(),
            files,
        });
    }
    Ok(found)
}

fn group_files(
    group: &SourceGroup,
    plan: &Plan,
    directory: &Path,
    warnings: &mut Vec<String>,
) -> Result<Vec<String>, String> {
    let is_source = |path: &Path| discovery::has_extension(path, &plan.extensions);
    let mut files = Vec::new();
    for source_dir in &group.source_dirs {
        let root = directory.join(source_dir);
        if !root.is_dir() {
            warnings.push(format!(
                "source directory '{source_dir}' of group '{}' does not exist",
                group.name
            ));
            continue;
        }
        let found = walk(&root, &is_source, &plan.exclude_patterns)?;
        files.extend(found.into_iter().map(|relative| {
            Path::new(source_dir)
                .join(relative)
                .to_string_lossy()
                .into_owned()
        }));
    }
    files.sort();
    files.dedup();
    Ok(files)
}

/// Lists files below root that `accept` keeps, as paths relative to root.
/// Walks with a stack rather than recursion, and does not follow directory
/// symlinks, so a link cycle cannot loop.
///
/// # Errors
/// A message when a directory cannot be read, is nested deeper than the
/// limit, or holds more files than the limit.
pub fn walk(
    root: &Path,
    accept: &dyn Fn(&Path) -> bool,
    exclude_patterns: &[String],
) -> Result<Vec<PathBuf>, String> {
    let mut pending = vec![PendingDirectory {
        path: PathBuf::new(),
        depth: 0,
    }];
    let mut found = Vec::new();

    while let Some(current) = pending.pop() {
        let current_directory = root.join(&current.path);
        if current.depth > MAX_DEPTH {
            return Err(format!(
                "'{}' is nested deeper than {MAX_DEPTH} levels",
                current_directory.display()
            ));
        }
        let listing = fs::read_dir(&current_directory)
            .map_err(|error| format!("cannot read '{}': {error}", current_directory.display()))?;
        for item in listing {
            let item = item.map_err(|error| {
                format!("cannot read '{}': {error}", current_directory.display())
            })?;
            let relative = current.path.join(item.file_name());
            if discovery::is_excluded(&relative, exclude_patterns) {
                continue;
            }
            match entry_kind(&item)? {
                EntryKind::Directory => pending.push(PendingDirectory {
                    path: relative,
                    depth: current.depth + 1,
                }),
                EntryKind::File if accept(&relative) => found.push(relative),
                EntryKind::File | EntryKind::Other => {}
            }
            if found.len() > MAX_FILES {
                return Err(format!(
                    "more than {MAX_FILES} files below '{}'",
                    root.display()
                ));
            }
        }
    }
    Ok(found)
}

/// A real directory, a file or a link to a file, or anything else. Links to
/// directories count as other, so the walk never follows them.
fn entry_kind(item: &fs::DirEntry) -> Result<EntryKind, String> {
    let file_type = item
        .file_type()
        .map_err(|error| format!("cannot inspect '{}': {error}", item.path().display()))?;
    let kind = if file_type.is_dir() {
        EntryKind::Directory
    } else if file_type.is_file() || (file_type.is_symlink() && item.path().is_file()) {
        EntryKind::File
    } else {
        EntryKind::Other
    };
    Ok(kind)
}

/// Prints the compiler, flags and each group's files.
pub fn print_details(rendered: &Rendered) {
    println!("Compiler: {}", rendered.plan.compiler);
    println!("Flags: {}", rendered.plan.flags.join(" "));
    for group in &rendered.groups {
        println!(
            "Group '{}': {} file(s)",
            group.group_name,
            group.files.len()
        );
        for file in &group.files {
            println!("  {file}");
        }
    }
}
