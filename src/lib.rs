//! c2: writes `compile_commands.json` and builds C and C++ projects from
//! `project.yaml`.
//!
//! `cli` parses arguments and dispatches to a subcommand in `commands`.
//! `project` holds the effects the subcommands share. `core` decides.

pub mod cli;
pub mod commands;
pub mod core;
pub mod project;
