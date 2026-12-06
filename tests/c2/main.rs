//! The single test entrypoint. Each module holds one area's suite.

mod build;
mod build_plan;
mod cli;
mod common;
mod config;
mod discovery;
mod entries;
mod flags;
mod plan;
mod project;
mod targets;
mod watch_state;

use std::process::ExitCode;
use testferrum::cli::run_cli;

fn main() -> ExitCode {
    run_cli(vec![
        cli::tests(),
        config::tests(),
        flags::tests(),
        plan::tests(),
        entries::tests(),
        discovery::tests(),
        watch_state::tests(),
        targets::tests(),
        build_plan::tests(),
        project::tests(),
        build::tests(),
    ])
}
