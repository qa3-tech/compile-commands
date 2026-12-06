//! Watch mode as one state and one step: each tick's outcome goes in, the next
//! state, messages to show and an optional write come out. The driver in
//! `app` performs the write and the sleep.

#[derive(Debug, Clone, PartialEq)]
pub struct WatchState {
    /// Text last written, so unchanged results are not rewritten.
    pub written_text: Option<String>,
    /// Warnings last shown, so they print once rather than every tick.
    pub shown_warnings: Vec<String>,
    pub shown_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tick {
    Rendered {
        text: String,
        entry_count: usize,
        warnings: Vec<String>,
    },
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Info(String),
    Warning(String),
    Error(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepOutput {
    pub next: WatchState,
    pub messages: Vec<Message>,
    /// Text to write to the output file, if it changed.
    pub write: Option<String>,
}

#[must_use]
pub fn initial_state() -> WatchState {
    WatchState {
        written_text: None,
        shown_warnings: Vec::new(),
        shown_error: None,
    }
}

#[must_use]
pub fn step(state: &WatchState, tick: Tick, output_path: &str) -> StepOutput {
    match tick {
        Tick::Failed(message) => {
            let messages = if state.shown_error.as_ref() == Some(&message) {
                Vec::new()
            } else {
                vec![Message::Error(message.clone())]
            };
            StepOutput {
                next: WatchState {
                    shown_error: Some(message),
                    ..state.clone()
                },
                messages,
                write: None,
            }
        }
        Tick::Rendered {
            text,
            entry_count,
            warnings,
        } => rendered_step(state, text, entry_count, warnings, output_path),
    }
}

fn rendered_step(
    state: &WatchState,
    text: String,
    entry_count: usize,
    warnings: Vec<String>,
    output_path: &str,
) -> StepOutput {
    let mut messages: Vec<Message> = Vec::new();
    if warnings != state.shown_warnings {
        messages.extend(warnings.iter().cloned().map(Message::Warning));
    }
    let changed = state.written_text.as_ref() != Some(&text);
    if changed {
        let verb = if state.written_text.is_none() {
            "generated"
        } else {
            "updated"
        };
        messages.push(Message::Info(format!(
            "{output_path} {verb} ({entry_count} entries)"
        )));
    } else if state.shown_error.is_some() {
        messages.push(Message::Info(format!(
            "{output_path} is current again ({entry_count} entries)"
        )));
    }
    StepOutput {
        next: WatchState {
            written_text: Some(text.clone()),
            shown_warnings: warnings,
            shown_error: None,
        },
        messages,
        write: if changed { Some(text) } else { None },
    }
}
