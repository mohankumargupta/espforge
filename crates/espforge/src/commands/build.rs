//! `espforge build`: `gen`, then `cargo build` in the generated project.
//!
//! Exit codes match `gen`'s (0 success, 1 user, 2 internal). A failing `cargo`
//! is the user's: either the spec produced code that does not compile on their
//! toolchain, or the toolchain is missing from their environment.

use std::process::ExitCode;

use clap::Args;
use espforge_core::build as build_engine;
use espforge_core::project::Written;

use crate::failure::{Failure, bare_failed, exit_code};
use crate::json::{self, Format};
use crate::report;

use super::generate::{self, GenArgs};

#[derive(Args, Debug, Clone, Default)]
pub struct BuildArgs {
    #[command(flatten)]
    pub generate: GenArgs,
    /// Compile with optimizations (`cargo build --release`)
    #[arg(long)]
    pub release: bool,
}

pub fn run(args: BuildArgs) -> ExitCode {
    let format = args.generate.output.format;
    exit_code(
        "build",
        format,
        execute(&args, format).map(|written| match format {
            Format::Human => None,
            Format::Json => Some(json::built(
                &written.summary,
                &written.notes,
                &written.files,
            )),
        }),
    )
}

/// `gen`, then `cargo build`. Human runs narrate as they go; JSON runs stay
/// silent until the envelope, so `build --format json` parses.
fn execute(args: &BuildArgs, format: Format) -> Result<Written, Failure> {
    let written = generate::execute(&args.generate)?;
    if format == Format::Human {
        report::notes(&written.notes);
        println!(
            "build: wrote '{}' to {}",
            written.crate_name,
            args.generate.out.display()
        );
    }
    cargo_build(&args.generate.out, args.release)?;
    if format == Format::Human {
        println!("build: finished");
    }
    Ok(written)
}

fn cargo_build(out: &std::path::Path, release: bool) -> Result<(), Failure> {
    build_engine::cargo_build(out, release).map_err(bare_failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_source_stops_before_cargo() {
        let mut args = BuildArgs {
            generate: GenArgs {
                example: Some("no/such".into()),
                ..Default::default()
            },
            release: false,
        };
        assert!(matches!(
            execute(&args, Format::Human),
            Err(Failure::User(_))
        ));

        args.generate.example = Some("01.Basics/helloworld".into());
        args.generate.answers.options = vec!["nope=1".into()];
        assert!(matches!(
            execute(&args, Format::Human),
            Err(Failure::User(_))
        ));
    }

    #[test]
    fn release_flag_reaches_the_generate_args() {
        let args = BuildArgs {
            generate: GenArgs {
                example: Some("blink".into()),
                ..Default::default()
            },
            release: true,
        };
        assert!(args.release);
        assert!(args.generate.output.format == Format::Human);
    }
}
