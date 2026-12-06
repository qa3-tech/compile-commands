//! c2: writes `compile_commands.json` and builds C and C++ projects from
//! `project.yaml`.
//!
//! Pure modules (`cli`, `config`, `plan`, `targets`, `flags`, `discovery`,
//! `entries`, `build_plan`, `depfile`, `watch`) decide; `app` and `builder`
//! read, run and write.

pub mod app;
pub mod build_plan;
pub mod builder;
pub mod cli;
pub mod config;
pub mod depfile;
pub mod discovery;
pub mod entries;
pub mod flags;
pub mod plan;
pub mod targets;
pub mod watch;
