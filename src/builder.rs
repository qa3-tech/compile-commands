//! The edge for `build`: checks modification times, runs the compiler, the
//! linker and the archiver, and copies files. The steps and the staleness
//! rules come from `build_plan`.

use crate::app::{self, discover, load_plan, read_environment, walk};
use crate::build_plan::{self, CompileStep, CopyStep, Freshness, LinkStep, command_text, is_stale};
use crate::cli::BuildOptions;
use crate::depfile;
use crate::targets::TargetKind;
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

#[must_use]
pub fn run_build(build_options: &BuildOptions) -> ExitCode {
    let Some(directory) = app::current_directory() else {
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
    let plan = load_plan(options, &read_environment(), directory)?;
    if plan.targets.is_empty() {
        return Err(NOTHING_TO_BUILD.to_string());
    }
    let found = discover(
        &plan.build_groups,
        plan.language,
        &plan.exclude_patterns,
        directory,
    )?;
    for warning in &found.warnings {
        eprintln!("warning: {warning}");
    }
    let steps = build_plan::build_plan(&plan, &found.groups);
    for duplicate in &steps.duplicates {
        eprintln!(
            "warning: '{}' is in groups '{}' and '{}'; using '{}'",
            duplicate.file, duplicate.kept_group, duplicate.skipped_group, duplicate.kept_group
        );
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
    if counts.compiled == 0 && counts.linked == 0 && counts.copied == 0 {
        return format!("Up to date: {output_dir}");
    }
    format!(
        "Built in {output_dir}: {} compiled, {} linked, {} copied",
        counts.compiled, counts.linked, counts.copied
    )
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
    let recorded: Vec<Option<SystemTime>> = fs::read_to_string(directory.join(&step.depfile))
        .map(|text| depfile::parse(&text))
        .unwrap_or_default()
        .iter()
        .map(|dependency| modified(&directory.join(dependency)))
        .collect();
    Freshness {
        output: modified(&directory.join(&step.object)),
        inputs: std::iter::once(modified(&directory.join(&step.source)))
            .chain(recorded)
            .collect(),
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

fn run(arguments: &[String], directory: &Path) -> Outcome {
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
    let total = stale.len();
    let workers = jobs.clamp(1, total);
    let failed = AtomicBool::new(false);

    std::thread::scope(|scope| {
        for worker in 0..workers {
            let stale = &stale;
            let failed = &failed;
            scope.spawn(move || {
                for index in (worker..total).step_by(workers) {
                    if failed.load(Ordering::Relaxed) {
                        return;
                    }
                    if !compile_one(stale[index], index + 1, total, directory, verbose) {
                        failed.store(true, Ordering::Relaxed);
                        return;
                    }
                }
            });
        }
    });
    if failed.load(Ordering::Relaxed) {
        return Err("compilation failed".to_string());
    }
    Ok(total)
}

fn compile_one(
    step: &CompileStep,
    number: usize,
    total: usize,
    directory: &Path,
    verbose: bool,
) -> bool {
    println!("[{number}/{total}] Compiling {}", step.source);
    if verbose {
        println!("  {}", step.arguments.join(" "));
    }
    let outcome = run(&step.arguments, directory);
    if !outcome.output.is_empty() {
        eprint!("{}", outcome.output);
    }
    if !outcome.success {
        return false;
    }
    match fs::write(
        directory.join(&step.command_file),
        command_text(&step.arguments),
    ) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("error: cannot write '{}': {error}", step.command_file);
            false
        }
    }
}

/// Links or archives stale targets in order, so libraries are current before
/// the targets that link them are checked.
fn link_stale(links: &[LinkStep], directory: &Path, verbose: bool) -> Result<usize, String> {
    let mut linked = 0;
    for step in links {
        if !is_stale(&link_freshness(step, directory)) {
            continue;
        }
        let output = directory.join(&step.output);
        create_parent(&output)?;
        if step.kind == TargetKind::Static {
            /* ar adds and replaces members but never removes them */
            let _ = fs::remove_file(&output);
        }
        let action = if step.kind == TargetKind::Static {
            "Archiving"
        } else {
            "Linking"
        };
        println!("{action} {} ({})", step.target, step.output);
        if verbose {
            println!("  {}", step.arguments.join(" "));
        }
        let outcome = run(&step.arguments, directory);
        if !outcome.output.is_empty() {
            eprint!("{}", outcome.output);
        }
        if !outcome.success {
            return Err(format!(
                "{} failed for target '{}'",
                action.to_lowercase(),
                step.target
            ));
        }
        fs::write(
            directory.join(&step.command_file),
            command_text(&step.arguments),
        )
        .map_err(|error| format!("cannot write '{}': {error}", step.command_file))?;
        linked += 1;
    }
    Ok(linked)
}

/// Copies files and folders into the output folder. A file is copied when the
/// destination is missing, older, or a different size.
fn copy_files(copies: &[CopyStep], directory: &Path, verbose: bool) -> Result<usize, String> {
    let mut copy_count = 0;
    for step in copies {
        let from = directory.join(&step.from);
        let to = directory.join(&step.to);
        if from.is_dir() {
            for relative in walk(&from, &|_| true, &[])? {
                copy_count += usize::from(copy_if_newer(
                    &from.join(&relative),
                    &to.join(&relative),
                    verbose,
                )?);
            }
        } else if from.is_file() {
            copy_count += usize::from(copy_if_newer(&from, &to, verbose)?);
        } else {
            return Err(format!(
                "target '{}': files entry '{}' does not exist",
                step.target, step.from
            ));
        }
    }
    Ok(copy_count)
}

fn copy_if_newer(source: &Path, destination: &Path, verbose: bool) -> Result<bool, String> {
    let source_metadata = fs::metadata(source)
        .map_err(|error| format!("cannot read '{}': {error}", source.display()))?;
    if let Ok(destination_metadata) = fs::metadata(destination) {
        let same_size = destination_metadata.len() == source_metadata.len();
        let not_older = destination_metadata
            .modified()
            .is_ok_and(|destination_time| {
                source_metadata
                    .modified()
                    .is_ok_and(|source_time| destination_time >= source_time)
            });
        if same_size && not_older {
            return Ok(false);
        }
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
