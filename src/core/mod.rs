//! Pure modules: they take data and return data, and never touch files,
//! processes, the environment or the clock.

pub mod build_plan;
pub mod config;
pub mod depfile;
pub mod discovery;
pub mod entries;
pub mod flags;
pub mod plan;
pub mod targets;
pub mod watch_state;
