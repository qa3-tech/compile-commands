//! The entry point: parses arguments (pure), then dispatches to a subcommand.

use crate::commands;
use std::process::ExitCode;

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub config_path: String,
    pub output_path: String,
    pub mode: Option<String>,
    /// Targets to show or build; empty means all.
    pub target_names: Vec<String>,
    pub verbose: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WatchOptions {
    pub options: Options,
    pub interval_seconds: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuildOptions {
    pub options: Options,
    /// Compiles at once; `None` uses every CPU.
    pub jobs: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Generate(Options),
    Watch(WatchOptions),
    Build(BuildOptions),
    Help,
    Version,
    Invalid(String),
}

pub const DEFAULT_INTERVAL_SECONDS: u64 = 2;
pub const MAX_INTERVAL_SECONDS: u64 = 3600;
pub const MAX_JOBS: usize = 256;

pub const HELP: &str = "c2: compile_commands.json and builds from project.yaml

Usage:
  c2 generate [options]              Write compile_commands.json once
  c2 watch [options] [-i <seconds>]  Rewrite it whenever the result changes
  c2 build [options] [-j <jobs>]     Compile, link and copy what changed
  c2 --help | --version

Options:
  -c, --config <file>     Config file (default: project.yaml)
  -o, --output <file>     generate and watch: output file (default: compile_commands.json)
  -m, --mode <name>       Use a build mode's flags and output folder
  -t, --target <name>     Only this target and the libraries it links; repeatable
  -v, --verbose           Show the compiler, flags, files and commands
  -i, --interval <secs>   watch only: seconds between checks, 1 to 3600 (default: 2)
  -j, --jobs <count>      build only: compiles at once, 1 to 256 (default: CPU count)

Environment:
  CC, CFLAGS, CPPFLAGS, LDFLAGS, AR replace the matching config values when set.";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Subcommand {
    Generate,
    Watch,
    Build,
}

/// Everything any subcommand accepts; each subcommand takes its part.
struct Parsed {
    options: Options,
    interval_seconds: u64,
    jobs: Option<usize>,
}

enum Parsing {
    Done(Parsed),
    Invalid(String),
}

#[must_use]
pub fn default_options() -> Options {
    Options {
        config_path: "project.yaml".to_string(),
        output_path: "compile_commands.json".to_string(),
        mode: None,
        target_names: Vec::new(),
        verbose: false,
    }
}

/// Runs the command the arguments name. Called by `main`.
#[must_use = "the exit code tells the shell whether c2 succeeded"]
pub fn run(arguments: &[String]) -> ExitCode {
    match parse(arguments) {
        Command::Help => {
            println!("{HELP}");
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
        Command::Generate(options) => commands::generate::run(&options),
        Command::Watch(watch_options) => commands::watch::run(&watch_options),
        Command::Build(build_options) => commands::build::run(&build_options),
    }
}

/// Parses the arguments after the program name.
#[must_use]
pub fn parse(arguments: &[String]) -> Command {
    let Some(first) = arguments.first() else {
        return Command::Help;
    };
    let subcommand = match first.as_str() {
        "-h" | "--help" | "help" => return Command::Help,
        "-V" | "--version" => return Command::Version,
        "generate" => Subcommand::Generate,
        "watch" => Subcommand::Watch,
        "build" => Subcommand::Build,
        unknown => {
            return Command::Invalid(format!(
                "unknown command '{unknown}'. Use c2 --help for usage."
            ));
        }
    };
    match parse_options(&arguments[1..], subcommand) {
        Parsing::Invalid(message) => Command::Invalid(message),
        Parsing::Done(parsed) => match subcommand {
            Subcommand::Generate => Command::Generate(parsed.options),
            Subcommand::Watch => Command::Watch(WatchOptions {
                options: parsed.options,
                interval_seconds: parsed.interval_seconds,
            }),
            Subcommand::Build => Command::Build(BuildOptions {
                options: parsed.options,
                jobs: parsed.jobs,
            }),
        },
    }
}

fn parse_options(arguments: &[String], subcommand: Subcommand) -> Parsing {
    let mut parsed = Parsed {
        options: default_options(),
        interval_seconds: DEFAULT_INTERVAL_SECONDS,
        jobs: None,
    };
    let mut index = 0;

    while index < arguments.len() {
        let flag = arguments[index].as_str();
        if let "-v" | "--verbose" = flag {
            parsed.options.verbose = true;
            index += 1;
            continue;
        }
        let Some(value) = arguments.get(index + 1) else {
            return Parsing::Invalid(format!(
                "unknown or incomplete option '{flag}'. Use c2 --help for usage."
            ));
        };
        match flag {
            "-c" | "--config" => parsed.options.config_path.clone_from(value),
            "-o" | "--output" if subcommand != Subcommand::Build => {
                parsed.options.output_path.clone_from(value);
            }
            "-m" | "--mode" => parsed.options.mode = Some(value.clone()),
            "-t" | "--target" => parsed.options.target_names.push(value.clone()),
            "-i" | "--interval" if subcommand == Subcommand::Watch => {
                let Some(seconds) = parse_bounded(value, MAX_INTERVAL_SECONDS) else {
                    return Parsing::Invalid(format!(
                        "--interval needs whole seconds from 1 to {MAX_INTERVAL_SECONDS}, got: {value}"
                    ));
                };
                parsed.interval_seconds = seconds;
            }
            "-j" | "--jobs" if subcommand == Subcommand::Build => {
                let Some(jobs) = parse_bounded(value, MAX_JOBS as u64) else {
                    return Parsing::Invalid(format!(
                        "--jobs needs a count from 1 to {MAX_JOBS}, got: {value}"
                    ));
                };
                parsed.jobs = usize::try_from(jobs).ok();
            }
            _ => {
                return Parsing::Invalid(format!(
                    "unknown option '{flag}'. Use c2 --help for usage."
                ));
            }
        }
        index += 2;
    }
    Parsing::Done(parsed)
}

fn parse_bounded(text: &str, maximum: u64) -> Option<u64> {
    text.parse::<u64>()
        .ok()
        .filter(|value| (1..=maximum).contains(value))
}
