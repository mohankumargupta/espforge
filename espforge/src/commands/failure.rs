//! One failure policy for every command: why a command stopped, how it is
//! reported, and the exit code it earns.
//!
//! Exit codes: 0 success, 1 the user's input is at fault (already explained),
//! 2 an internal or IO failure. Backing out of a prompt is a success: nothing
//! was written and nothing went wrong. Deciding this from typed failures keeps
//! every command from inventing its own policy.
//!
//! A failure is *reported*, not *printed*, where it happens: the terminal
//! renderer and the JSON envelope are two renderings of the same value, and
//! [`exit_code`] picks one. That is what lets `--format json` fail without a
//! stray `❌` line landing in the JSON stream.

use std::process::ExitCode;

use espforge_core::project::ProjectError;
use espforge_core::source::Source;
use espforge_diagnostics::Diagnostic;
use serde_json::Value;

use super::json::{self, Format};
use super::report;

/// Why a command stopped.
#[derive(Debug)]
pub enum Failure {
    /// The user's input is at fault; this one line is the report.
    User(String),
    /// The user's input is at fault; these located problems are the report.
    Diagnostics(Box<At>),
    /// The user backed out of a prompt: nothing was written, nothing is wrong.
    Cancelled,
    /// Something broke inside espforge or the OS, with its full chain.
    Internal(String),
}

/// Located problems plus the source text their spans point into.
#[derive(Debug)]
pub struct At {
    pub name: String,
    pub text: String,
    pub items: Vec<Diagnostic>,
}

/// A one-line user error, reported by [`exit_code`].
pub fn user(msg: impl std::fmt::Display) -> Failure {
    Failure::User(msg.to_string())
}

/// A core failure with an exit code: located spec problems stay located, user
/// problems stay one line, ours stay internal (exit 2).
pub fn failed(error: ProjectError, source: &Source) -> Failure {
    match error {
        ProjectError::Spec(items) => Failure::Diagnostics(Box::new(At {
            name: source.name.clone(),
            text: source.text.clone(),
            items,
        })),
        ProjectError::User(message) => user(message),
        ProjectError::Internal(e) => Failure::Internal(format!("{e:#}")),
    }
}

/// The exit code a command earns: 0, 1 or 2.
///
/// `payload` is the successful `--format json` envelope; a human run passes
/// `None` because it has already printed. `command` is the envelope's name.
pub fn exit_code(
    command: &str,
    format: Format,
    result: Result<Option<Value>, Failure>,
) -> ExitCode {
    match result {
        Ok(payload) => {
            if format == Format::Json {
                json::print(&payload.unwrap_or_else(|| json::envelope(command)));
            }
            ExitCode::SUCCESS
        }
        Err(Failure::Cancelled) => {
            if format == Format::Json {
                json::print(&json::cancelled(command));
            }
            ExitCode::SUCCESS
        }
        Err(Failure::User(message)) => {
            match format {
                Format::Human => eprintln!("❌ {message}"),
                Format::Json => json::print(&json::failure(command, &message)),
            }
            ExitCode::from(1)
        }
        Err(Failure::Diagnostics(at)) => {
            match format {
                Format::Human => report::diagnostics(&at.name, &at.text, &at.items),
                Format::Json => json::print(&json::diagnostics_failure(command, &at.items)),
            }
            ExitCode::from(1)
        }
        Err(Failure::Internal(message)) => {
            match format {
                Format::Human => eprintln!("❌ {message}"),
                Format::Json => json::print(&json::failure(command, &message)),
            }
            ExitCode::from(2)
        }
    }
}
