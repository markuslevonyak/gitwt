//! Command-line entry point for gitwt.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    gitwt::run(env::args_os())
}
