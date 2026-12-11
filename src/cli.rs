//! Command-line parsing.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{ArgAction, Args, Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "gitwt",
    version,
    about = "Initialize or clone a Git repository into the bare + \
             worktrees layout.",
    subcommand_required = true,
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// A parsed gitwt command.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Create an empty repository in the bare + worktrees layout.
    Init(InitArgs),
    /// Clone a repository into the bare + worktrees layout.
    Clone(CloneArgs),
}

/// Arguments for `gitwt init`.
#[derive(Debug, Args)]
pub(crate) struct InitArgs {
    /// Directory to create. Defaults to the current directory.
    #[arg(value_name = "directory")]
    pub directory: Option<PathBuf>,

    /// Name of the initial branch.
    #[arg(
        short = 'b',
        long = "initial-branch",
        value_name = "name",
        allow_hyphen_values = true
    )]
    pub branch: Option<OsString>,

    /// Suppress the initialized-repository and worktree messages.
    #[arg(short = 'q', long = "quiet")]
    pub quiet: bool,

    /// Rejected. gitwt always creates a bare repository plus worktrees.
    #[arg(long, hide = true)]
    pub bare: bool,

    /// Rejected. gitwt keeps the Git directory at `.bare` inside the project.
    #[arg(long = "separate-git-dir", hide = true, value_name = "gitdir")]
    pub separate_git_dir: Option<String>,
}

/// Arguments for `gitwt clone`.
#[derive(Debug, Args)]
pub(crate) struct CloneArgs {
    /// Repository to clone.
    #[arg(value_name = "repository")]
    pub repository: OsString,

    /// Directory to create. Defaults to the repository's humanish name.
    #[arg(value_name = "directory")]
    pub directory: Option<PathBuf>,

    /// Check out this branch, or detach at this tag, instead of the remote
    /// HEAD.
    #[arg(
        short = 'b',
        long = "branch",
        value_name = "branch",
        allow_hyphen_values = true
    )]
    pub branch: Option<OsString>,

    /// Remote name. Defaults to `origin`, or to `clone.defaultRemoteName`.
    #[arg(
        short = 'o',
        long = "origin",
        value_name = "name",
        allow_hyphen_values = true
    )]
    pub origin: Option<OsString>,

    /// Suppress clone progress and the final worktree path.
    #[arg(short = 'q', long = "quiet")]
    pub quiet: bool,

    /// Be more verbose. Passed through to Git.
    #[arg(short = 'v', long = "verbose", action = ArgAction::Count)]
    pub verbose: u8,

    /// Force progress status on stderr.
    #[arg(long = "progress")]
    pub progress: bool,

    /// Set a configuration variable in the new repository. Repeatable.
    #[arg(short = 'c', long = "config", value_name = "key=value")]
    pub config: Vec<OsString>,

    /// Rejected. gitwt always creates a bare repository plus worktrees.
    #[arg(long, hide = true)]
    pub bare: bool,

    /// Rejected. gitwt always creates a bare repository plus worktrees.
    #[arg(long, hide = true)]
    pub mirror: bool,

    /// Rejected. gitwt keeps the Git directory at `.bare` inside the project.
    #[arg(long = "separate-git-dir", hide = true, value_name = "gitdir")]
    pub separate_git_dir: Option<String>,
}

/// Parse arguments. Usage errors are printed here and become an exit code.
pub(crate) fn parse<I, S>(args: I) -> Result<Command, ExitCode>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString> + Clone,
{
    match Cli::try_parse_from(args) {
        Ok(cli) => Ok(cli.command),
        Err(err) => {
            let code = match err.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => 0,
                _ => 129,
            };
            let _ = err.print();
            Err(ExitCode::from(code))
        }
    }
}
