//! `c2 generate`: writes `compile_commands.json` once.

use crate::cli::Options;
use crate::project::{self, Rendered};
use std::process::ExitCode;

#[must_use = "the exit code tells the shell whether c2 succeeded"]
pub fn run(options: &Options) -> ExitCode {
    let Some(directory) = project::current_directory() else {
        return ExitCode::FAILURE;
    };
    let rendered = match project::render_project(options, &project::read_environment(), &directory)
    {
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
        project::print_details(&rendered);
    }
    match project::write_if_changed(&directory.join(&options.output_path), &rendered.text) {
        Ok(wrote) => {
            println!("{}", status(options, &rendered, wrote));
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn status(options: &Options, rendered: &Rendered, wrote: bool) -> String {
    let output = &options.output_path;
    let count = rendered.entry_count;
    if wrote {
        format!("Generated {output} with {count} entries")
    } else {
        format!("{output} is up to date ({count} entries)")
    }
}
