//! Initialize or clone a Git repository into the bare + worktrees layout.
//!
//! After `gitwt init` or `gitwt clone`, create and remove worktrees with
//! ordinary `git worktree` commands.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::ffi::OsString;
use std::process::ExitCode;

mod cli;
mod clone;
mod dest;
mod error;
mod git;
mod init;
mod layout;
mod name;

pub use error::FATAL_EXIT_CODE;

/// Run gitwt with the given arguments, including the program name.
///
/// Errors are written to stderr. The returned code is the process exit code.
pub fn run<I, S>(args: I) -> ExitCode
where
    I: IntoIterator<Item = S>,
    S: Into<OsString> + Clone,
{
    match cli::parse(args) {
        Ok(command) => match dispatch(command) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => err.report(),
        },
        Err(code) => code,
    }
}

fn dispatch(command: cli::Command) -> Result<(), error::Error> {
    match command {
        cli::Command::Init(args) => init::init(args),
        cli::Command::Clone(args) => clone::clone(args),
    }
}
