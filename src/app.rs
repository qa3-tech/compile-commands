//! The edge for `generate` and `watch`: reads files, the environment and
//! directories, writes output and prints. Everything it decides comes from the
//! pure modules. `builder` holds the edge for `build`.

use crate::builder;
use crate::cli::{self, Command, Options, WatchOptions};
use crate::config::{self, ConfigParse, SourceGroup};
use crate::discovery;
use crate::entries::{self, GroupFiles};
use crate::plan::{self, Environment, Language, Plan, Planned, Request};
use crate::targets;
use crate::watch::{self, Message, Tick};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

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

/// Entry point for `main`.
#[must_use]
pub fn run(arguments: &[String]) -> ExitCode {
    match cli::parse(arguments) {
        Command::Help => {
            println!("{}", cli::HELP);
            ExitCode::SUCCESS
        }
        Command::Version => {
            println!("c2 {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Command::Invalid(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
        Command::Generate(options) => run_generate(&options),
        Command::Watch(watch_options) => run_watch(&watch_options),
        Command::Build(build_options) => builder::run_build(&build_options),
    }
}

#[must_use]
pub fn read_environment() -> Environment {
    let variable =
        |name: &str| std::env::var_os(name).map(|value| value.to_string_lossy().into_owned());
    Environment {
        cc: variable("CC"),
        cxx: variable("CXX"),
        cflags: variable("CFLAGS"),
        cxxflags: variable("CXXFLAGS"),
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
    let found = discover(
        &plan.groups,
        plan.language,
        &plan.exclude_patterns,
        directory,
    )?;
    let built = entries::build(&plan, &directory.to_string_lossy(), &found.groups);
    if built.entries.is_empty() {
        return Err("no source files found in the selected source groups".to_string());
    }
    let duplicate_warnings = built.duplicates.iter().map(|duplicate| {
        format!(
            "'{}' is in groups '{}' and '{}'; using '{}'",
            duplicate.file, duplicate.kept_group, duplicate.skipped_group, duplicate.kept_group
        )
    });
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

/// Finds each group's source files, sorted. A missing source directory is a
/// warning; an unreadable or oversized one is an error.
///
/// # Errors
/// A message when a directory cannot be read, is nested too deep, or holds
/// more than the file limit.
pub fn discover(
    groups: &[SourceGroup],
    language: Language,
    exclude_patterns: &[String],
    directory: &Path,
) -> Result<Discovery, String> {
    let extensions = discovery::source_extensions(language);
    let is_source = |path: &Path| discovery::has_extension(path, extensions);
    let mut found_groups = Vec::new();
    let mut warnings = Vec::new();
    let mut total_files = 0;

    for group in groups {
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
            for found in walk(&root, &is_source, exclude_patterns)? {
                files.push(
                    Path::new(source_dir)
                        .join(found)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        files.sort();
        files.dedup();
        total_files += files.len();
        if total_files > MAX_FILES {
            return Err(format!(
                "more than {MAX_FILES} source files; narrow source_dirs or exclude_patterns"
            ));
        }
        found_groups.push(GroupFiles {
            group_name: group.name.clone(),
            files,
        });
    }
    Ok(Discovery {
        groups: found_groups,
        warnings,
    })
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
            let file_type = item
                .file_type()
                .map_err(|error| format!("cannot inspect '{}': {error}", relative.display()))?;
            if file_type.is_dir() {
                pending.push(PendingDirectory {
                    path: relative,
                    depth: current.depth + 1,
                });
            } else if (file_type.is_file() || (file_type.is_symlink() && item.path().is_file()))
                && accept(&relative)
            {
                found.push(relative);
                if found.len() > MAX_FILES {
                    return Err(format!(
                        "more than {MAX_FILES} files below '{}'",
                        root.display()
                    ));
                }
            }
        }
    }
    Ok(found)
}

/// The working directory, or a printed error.
pub(crate) fn current_directory() -> Option<PathBuf> {
    match std::env::current_dir() {
        Ok(directory) => Some(directory),
        Err(error) => {
            eprintln!("error: cannot read the current directory: {error}");
            None
        }
    }
}

fn run_generate(options: &Options) -> ExitCode {
    let Some(directory) = current_directory() else {
        return ExitCode::FAILURE;
    };
    let rendered = match render_project(options, &read_environment(), &directory) {
        Ok(rendered) => rendered,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };
    for warning in &rendered.warnings {
        eprintln!("warning: {warning}");
    }
    if options.verbose {
        print_details(&rendered);
    }
    match write_if_changed(&directory.join(&options.output_path), &rendered.text) {
        Ok(true) => println!(
            "Generated {} with {} entries",
            options.output_path, rendered.entry_count
        ),
        Ok(false) => println!(
            "{} is up to date ({} entries)",
            options.output_path, rendered.entry_count
        ),
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// The only intentional endless loop: render, step, perform the write, sleep.
fn run_watch(watch_options: &WatchOptions) -> ExitCode {
    let options = &watch_options.options;
    let Some(directory) = current_directory() else {
        return ExitCode::FAILURE;
    };
    let environment = read_environment();
    let output_path = directory.join(&options.output_path);
    println!(
        "Watching {} and its source groups every {} s. Ctrl+C to stop.",
        options.config_path, watch_options.interval_seconds
    );

    let mut state = watch::initial_state();
    loop {
        let rendered = render_project(options, &environment, &directory);
        let tick = match &rendered {
            Ok(result) => Tick::Rendered {
                text: result.text.clone(),
                entry_count: result.entry_count,
                warnings: result.warnings.clone(),
            },
            Err(message) => Tick::Failed(message.clone()),
        };
        let output = watch::step(&state, tick, &options.output_path);
        state = output.next;
        print_messages(&output.messages);
        if let Some(text) = output.write {
            if options.verbose
                && let Ok(result) = &rendered
            {
                print_details(result);
            }
            if let Err(message) = write_if_changed(&output_path, &text) {
                eprintln!("error: {message}");
                state.written_text = None; /* try again next tick */
            }
        }
        std::thread::sleep(Duration::from_secs(watch_options.interval_seconds));
    }
}

fn print_messages(messages: &[Message]) {
    for message in messages {
        match message {
            Message::Info(text) => println!("{text}"),
            Message::Warning(text) => eprintln!("warning: {text}"),
            Message::Error(text) => eprintln!("error: {text}"),
        }
    }
}

fn print_details(rendered: &Rendered) {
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
