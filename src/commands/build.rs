//! `c2 build`: checks modification times, runs the compiler, the linker and
//! the archiver, and copies files. The steps and the staleness rules come
//! from `core::build_plan`.

use crate::cli::BuildOptions;
use crate::core::build_plan::{
    self, CompileStep, CopyStep, Freshness, LinkStep, command_text, is_stale,
};
use crate::core::depfile;
use crate::core::targets::TargetKind;
use crate::project;
use std::fs;
use std::path::Path;
use std::process::{Command as Process, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

const NOTHING_TO_BUILD: &str = "nothing to build: add targets to project.yaml, or pass --mode with a mode that lists source_groups";

struct Outcome {
    success: bool,
    output: String,
}

struct Counts {
    compiled: usize,
    linked: usize,
    copied: usize,
}

/// What a `files` entry points at.
enum Source {
    Directory,
    File,
    Missing,
}

/// The stale compiles one worker thread runs, and what they share.
struct Share<'a> {
    stale: &'a [&'a CompileStep],
    first: usize,
    stride: usize,
    failed: &'a AtomicBool,
    directory: &'a Path,
    verbose: bool,
}

#[must_use = "the exit code tells the shell whether c2 succeeded"]
pub fn run(build_options: &BuildOptions) -> ExitCode {
    let Some(directory) = project::current_directory() else {
        return ExitCode::FAILURE;
    };
    match build(build_options, &directory) {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Builds in `directory` and returns the summary line.
///
/// # Errors
/// A message when the config or plan is invalid, a source directory cannot be
/// read, a target has no sources, or a compile, link or copy fails.
pub fn build(build_options: &BuildOptions, directory: &Path) -> Result<String, String> {
    let options = &build_options.options;
    let plan = project::load_plan(options, &project::read_environment(), directory)?;
    if plan.targets.is_empty() {
        return Err(NOTHING_TO_BUILD.to_string());
    }
    let found = project::discover(&plan.build_groups, &plan, directory)?;
    let steps = build_plan::build_plan(&plan, &found.groups);
    let warnings = found
        .warnings
        .into_iter()
        .chain(steps.duplicates.iter().map(project::duplicate_warning));
    for warning in warnings {
        eprintln!("warning: {warning}");
    }
    if !steps.empty_targets.is_empty() {
        return Err(format!(
            "no source files for target(s): {}",
            steps.empty_targets.join(", ")
        ));
    }
    let jobs = build_options.jobs.unwrap_or_else(cpu_count);
    let counts = Counts {
        compiled: compile_stale(&steps.compiles, jobs, directory, options.verbose)?,
        linked: link_stale(&steps.links, directory, options.verbose)?,
        copied: copy_files(&steps.copies, directory, options.verbose)?,
    };
    Ok(summary(&plan.output_dir, &counts))
}

fn summary(output_dir: &str, counts: &Counts) -> String {
    match counts {
        Counts {
            compiled: 0,
            linked: 0,
            copied: 0,
        } => format!("Up to date: {output_dir}"),
        Counts {
            compiled,
            linked,
            copied,
        } => {
            format!("Built in {output_dir}: {compiled} compiled, {linked} linked, {copied} copied")
        }
    }
}

fn cpu_count() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

fn command_changed(command_file: &Path, arguments: &[String]) -> bool {
    fs::read_to_string(command_file).ok().as_deref() != Some(command_text(arguments).as_str())
}

/// The source, plus every dependency the last compile recorded when the
/// user's flags make the compiler write a dependency file (`-MMD`).
fn compile_freshness(step: &CompileStep, directory: &Path) -> Freshness {
    let recorded = match fs::read_to_string(directory.join(&step.depfile)) {
        Ok(text) => depfile::parse(&text),
        Err(_) => Vec::new(), /* no dependency file: the flags lack -MMD */
    };
    let inputs = std::iter::once(&step.source)
        .chain(&recorded)
        .map(|input| modified(&directory.join(input)))
        .collect();
    Freshness {
        output: modified(&directory.join(&step.object)),
        inputs,
        command_changed: command_changed(&directory.join(&step.command_file), &step.arguments),
    }
}

fn link_freshness(step: &LinkStep, directory: &Path) -> Freshness {
    Freshness {
        output: modified(&directory.join(&step.output)),
        inputs: step
            .inputs
            .iter()
            .map(|input| modified(&directory.join(input)))
            .collect(),
        command_changed: command_changed(&directory.join(&step.command_file), &step.arguments),
    }
}

fn run_command(arguments: &[String], directory: &Path) -> Outcome {
    let Some(program) = arguments.first() else {
        return Outcome {
            success: false,
            output: "empty command\n".to_string(),
        };
    };
    match Process::new(program)
        .args(&arguments[1..])
        .current_dir(directory)
        .output()
    {
        Ok(output) => Outcome {
            success: output.status.success(),
            output: String::from_utf8_lossy(&output.stdout).into_owned()
                + &String::from_utf8_lossy(&output.stderr),
        },
        Err(error) => Outcome {
            success: false,
            output: format!("cannot run '{program}': {error}\n"),
        },
    }
}

fn create_parent(path: &Path) -> Result<(), String> {
    match path.parent() {
        Some(parent) => fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create '{}': {error}", parent.display())),
        None => Ok(()),
    }
}

fn record_command(
    command_file: &str,
    arguments: &[String],
    directory: &Path,
) -> Result<(), String> {
    fs::write(directory.join(command_file), command_text(arguments))
        .map_err(|error| format!("cannot write '{command_file}': {error}"))
}

/// Compiles stale objects on up to `jobs` threads. Each thread takes every
/// `jobs`-th step, so threads share only the failure flag. Output of each
/// compile prints as one block. Stops starting compiles after a failure.
fn compile_stale(
    compiles: &[CompileStep],
    jobs: usize,
    directory: &Path,
    verbose: bool,
) -> Result<usize, String> {
    let stale: Vec<&CompileStep> = compiles
        .iter()
        .filter(|step| is_stale(&compile_freshness(step, directory)))
        .collect();
    if stale.is_empty() {
        return Ok(0);
    }
    for step in &stale {
        create_parent(&directory.join(&step.object))?;
    }
    let workers = jobs.clamp(1, stale.len());
    let failed = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for first in 0..workers {
            let share = Share {
                stale: &stale,
                first,
                stride: workers,
                failed: &failed,
                directory,
                verbose,
            };
            scope.spawn(move || compile_share(&share));
        }
    });
    if failed.load(Ordering::Relaxed) {
        return Err("compilation failed".to_string());
    }
    Ok(stale.len())
}

fn compile_share(share: &Share) {
    let total = share.stale.len();
    for index in (share.first..total).step_by(share.stride) {
        if share.failed.load(Ordering::Relaxed) {
            return;
        }
        let step = share.stale[index];
        println!("[{}/{total}] Compiling {}", index + 1, step.source);
        if share.verbose {
            println!("  {}", step.arguments.join(" "));
        }
        if let Err(message) = compile_one(step, share.directory) {
            eprint!("{message}");
            share.failed.store(true, Ordering::Relaxed);
            return;
        }
    }
}

/// Runs one compile and records its command. Prints compiler output as one
/// block; returns the error text when the compile or the record fails.
fn compile_one(step: &CompileStep, directory: &Path) -> Result<(), String> {
    let outcome = run_command(&step.arguments, directory);
    if !outcome.success {
        return Err(outcome.output);
    }
    eprint!("{}", outcome.output);
    record_command(&step.command_file, &step.arguments, directory)
        .map_err(|message| format!("error: {message}\n"))
}

/// Links or archives stale targets in order, so libraries are current before
/// the targets that link them are checked.
fn link_stale(links: &[LinkStep], directory: &Path, verbose: bool) -> Result<usize, String> {
    let mut linked = 0;
    for step in links
        .iter()
        .filter(|step| is_stale(&link_freshness(step, directory)))
    {
        link_one(step, directory, verbose)?;
        linked += 1;
    }
    Ok(linked)
}

fn link_one(step: &LinkStep, directory: &Path, verbose: bool) -> Result<(), String> {
    let output = directory.join(&step.output);
    create_parent(&output)?;
    let action = match step.kind {
        TargetKind::Static => {
            /* ar adds and replaces members but never removes them */
            let _ = fs::remove_file(&output);
            "Archiving"
        }
        TargetKind::Executable | TargetKind::Dynamic => "Linking",
    };
    println!("{action} {} ({})", step.target, step.output);
    if verbose {
        println!("  {}", step.arguments.join(" "));
    }
    let outcome = run_command(&step.arguments, directory);
    eprint!("{}", outcome.output);
    if !outcome.success {
        return Err(format!(
            "{} failed for target '{}'",
            action.to_lowercase(),
            step.target
        ));
    }
    record_command(&step.command_file, &step.arguments, directory)
}

fn source_kind(path: &Path) -> Source {
    if path.is_dir() {
        Source::Directory
    } else if path.is_file() {
        Source::File
    } else {
        Source::Missing
    }
}

/// Copies files and folders into the output folder. A file is copied when the
/// destination is missing, older, or a different size.
fn copy_files(copies: &[CopyStep], directory: &Path, verbose: bool) -> Result<usize, String> {
    let mut copy_count = 0;
    for step in copies {
        let from = directory.join(&step.from);
        let to = directory.join(&step.to);
        copy_count += match source_kind(&from) {
            Source::Directory => copy_directory(&from, &to, verbose)?,
            Source::File => usize::from(copy_if_newer(&from, &to, verbose)?),
            Source::Missing => {
                return Err(format!(
                    "target '{}': files entry '{}' does not exist",
                    step.target, step.from
                ));
            }
        };
    }
    Ok(copy_count)
}

fn copy_directory(from: &Path, to: &Path, verbose: bool) -> Result<usize, String> {
    let mut copy_count = 0;
    for relative in project::walk(from, &|_| true, &[])? {
        let copied = copy_if_newer(&from.join(&relative), &to.join(&relative), verbose)?;
        copy_count += usize::from(copied);
    }
    Ok(copy_count)
}

/// Current when the destination has the same size and is not older.
fn is_current(source: &fs::Metadata, destination: &Path) -> bool {
    let Ok(existing) = fs::metadata(destination) else {
        return false;
    };
    let not_older = existing.modified().is_ok_and(|destination_time| {
        source
            .modified()
            .is_ok_and(|source_time| destination_time >= source_time)
    });
    existing.len() == source.len() && not_older
}

fn copy_if_newer(source: &Path, destination: &Path, verbose: bool) -> Result<bool, String> {
    let source_metadata = fs::metadata(source)
        .map_err(|error| format!("cannot read '{}': {error}", source.display()))?;
    if is_current(&source_metadata, destination) {
        return Ok(false);
    }
    create_parent(destination)?;
    fs::copy(source, destination).map_err(|error| {
        format!(
            "cannot copy '{}' to '{}': {error}",
            source.display(),
            destination.display()
        )
    })?;
    if verbose {
        println!("Copied {} to {}", source.display(), destination.display());
    }
    Ok(true)
}
