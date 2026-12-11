//! Failures reported by gitwt.

use std::io::{self, Write};
use std::process::{ExitCode, ExitStatus};

#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;

use thiserror::Error as ThisError;

/// Exit status Git uses for a fatal error.
pub const FATAL_EXIT_CODE: u8 = 128;

/// Status of a process killed by SIGPIPE (`128 + 13`).
const BROKEN_PIPE_EXIT: u8 = 141;

/// A failure that should end the process.
#[derive(Debug, ThisError)]
pub(crate) enum Error {
    /// A message printed as `fatal: ...`.
    #[error("{0}")]
    Fatal(String),

    /// The `git` binary is not on `PATH`.
    #[error("'git' was not found on PATH.")]
    GitNotFound,

    /// Spawning `git` failed before it could report an error.
    #[error("Failed to run 'git': {0}")]
    GitSpawn(#[source] io::Error),

    /// A filesystem operation failed.
    #[error("{context}: {source}")]
    Io {
        /// What gitwt was doing when the operation failed.
        context: &'static str,
        /// The underlying I/O error.
        #[source]
        source: io::Error,
    },

    /// Git already wrote this failure to stderr.
    #[error("'git' exited with status {code}.")]
    GitExit {
        /// Process status returned by Git. A signal is `128 + signal`.
        code: u8,
    },
}

impl Error {
    /// An error gitwt prints itself, with [`FATAL_EXIT_CODE`].
    pub(crate) fn fatal<S>(message: S) -> Self
    where
        S: Into<String>,
    {
        Self::Fatal(message.into())
    }

    /// A filesystem failure gitwt prints itself, with [`FATAL_EXIT_CODE`].
    pub(crate) fn io(context: &'static str, source: io::Error) -> Self {
        Self::Io { context, source }
    }

    /// Write the error, when gitwt owns the message, and return the exit code.
    pub(crate) fn report(self) -> ExitCode {
        let code = self.exit_code();
        if !matches!(self, Self::GitExit { .. }) {
            let mut err = io::stderr().lock();
            let _ = writeln!(err, "fatal: {self}");
        }
        ExitCode::from(code)
    }

    /// Git died writing to a closed pipe (`128 + SIGPIPE`).
    pub(crate) fn broken_pipe(&self) -> bool {
        matches!(
            self,
            Self::GitExit {
                code: BROKEN_PIPE_EXIT,
            }
        )
    }

    fn exit_code(&self) -> u8 {
        match self {
            Self::GitExit { code } => *code,
            Self::Fatal(_)
            | Self::GitNotFound
            | Self::GitSpawn(_)
            | Self::Io { .. } => FATAL_EXIT_CODE,
        }
    }
}

impl From<ExitStatus> for Error {
    fn from(status: ExitStatus) -> Self {
        Self::GitExit {
            code: status_code(status),
        }
    }
}

fn status_code(status: ExitStatus) -> u8 {
    // A signal has no exit code. Shells use `128 + signal`.
    #[cfg(unix)]
    if let Some(signal) = status.signal() {
        let raw = i32::from(FATAL_EXIT_CODE).saturating_add(signal);
        return u8::try_from(raw).unwrap_or(FATAL_EXIT_CODE);
    }
    let code = status.code().unwrap_or(i32::from(FATAL_EXIT_CODE));
    u8::try_from(code).unwrap_or(FATAL_EXIT_CODE)
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        if err.kind() == io::ErrorKind::NotFound {
            Self::GitNotFound
        } else {
            Self::GitSpawn(err)
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    use super::Error;

    #[test]
    fn a_fatal_status_is_not_a_broken_pipe() {
        let status = Command::new("sh")
            .args(["-c", "exit 128"])
            .status()
            .unwrap();
        let err = Error::from(status);
        assert!(!err.broken_pipe());
        assert_eq!(err.exit_code(), 128);
    }

    #[test]
    fn an_exit_status_of_141_is_a_broken_pipe() {
        let status = Command::new("sh")
            .args(["-c", "exit 141"])
            .status()
            .unwrap();
        let err = Error::from(status);
        assert!(err.broken_pipe());
        assert_eq!(err.exit_code(), 141);
    }

    #[test]
    fn another_signal_stays_distinguishable() {
        let status = Command::new("sh")
            .args(["-c", "kill -TERM $$"])
            .status()
            .unwrap();
        assert_eq!(status.signal(), Some(15));
        let err = Error::from(status);
        assert!(!err.broken_pipe());
        assert_eq!(err.exit_code(), 143);
    }

    #[test]
    fn sigpipe_exits_141_and_keeps_the_signal() {
        let status = Command::new("sh")
            .args(["-c", "kill -PIPE $$"])
            .status()
            .unwrap();
        assert_eq!(status.signal(), Some(13));
        assert!(status.code().is_none());
        let err = Error::from(status);
        assert!(err.broken_pipe());
        assert_eq!(err.exit_code(), 141);
    }
}
