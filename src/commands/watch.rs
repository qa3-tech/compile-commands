//! `c2 watch`: rewrites `compile_commands.json` whenever the result changes.
//! The decisions live in `core::watch_state`; this file renders, writes and
//! sleeps.

use crate::cli::WatchOptions;
use crate::core::watch_state::{self, Message, Tick};
use crate::project::{self, Rendered};
use std::process::ExitCode;
use std::time::Duration;

/// The only intentional endless loop: render, step, perform the write, sleep.
#[must_use = "the exit code tells the shell whether c2 succeeded"]
pub fn run(watch_options: &WatchOptions) -> ExitCode {
    let options = &watch_options.options;
    let Some(directory) = project::current_directory() else {
        return ExitCode::FAILURE;
    };
    let environment = project::read_environment();
    let output_path = directory.join(&options.output_path);
    println!(
        "Watching {} and its source groups every {} s. Ctrl+C to stop.",
        options.config_path, watch_options.interval_seconds
    );

    let mut state = watch_state::initial_state();
    loop {
        let rendered = project::render_project(options, &environment, &directory);
        let output = watch_state::step(&state, tick(&rendered), &options.output_path);
        state = output.next;
        print_messages(&output.messages);
        if let Some(text) = output.write {
            if options.verbose
                && let Ok(result) = &rendered
            {
                project::print_details(result);
            }
            if let Err(message) = project::write_if_changed(&output_path, &text) {
                eprintln!("error: {message}");
                state.written_text = None; /* try again next tick */
            }
        }
        std::thread::sleep(Duration::from_secs(watch_options.interval_seconds));
    }
}

fn tick(rendered: &Result<Rendered, String>) -> Tick {
    match rendered {
        Ok(result) => Tick::Rendered {
            text: result.text.clone(),
            entry_count: result.entry_count,
            warnings: result.warnings.clone(),
        },
        Err(message) => Tick::Failed(message.clone()),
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
