//! Invocations of the `git` binary on `PATH`.

use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};

#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use crate::error::Error;

/// Minimum Git that can add a worktree on an unborn branch (`--orphan`).
const MIN_GIT: (u32, u32) = (2, 42);

/// `git -C` does not override these. Leaving them set retargets later
/// commands, or sends `git config` writes to `$GIT_CONFIG`.
const REPO_ENV: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_DIR",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_WORK_TREE",
];

fn command() -> Command {
    let mut cmd = Command::new("git");
    for name in REPO_ENV {
        cmd.env_remove(name);
    }
    cmd
}

pub(crate) fn ensure_supported() -> Result<(), Error> {
    let output = command().arg("version").stdin(Stdio::null()).output()?;
    if !output.status.success() {
        forward(&output);
        return Err(output.status.into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let Some((major, minor)) = parse_version(text.trim()) else {
        return Err(Error::fatal(format!(
            "Could not parse the git version from '{}'.",
            text.trim()
        )));
    };
    if (major, minor) < MIN_GIT {
        return Err(Error::fatal(format!(
            "'gitwt' requires Git {}.{} or newer (found '{}').",
            MIN_GIT.0,
            MIN_GIT.1,
            text.trim()
        )));
    }
    Ok(())
}

pub(crate) fn parse_version(text: &str) -> Option<(u32, u32)> {
    let rest = text.strip_prefix("git version ")?;
    let numeric: String = rest
        .chars()
        .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
        .collect();
    let mut parts = numeric.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

pub(crate) fn inherit<I, S>(args: I) -> Result<(), Error>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let status = command().args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(status.into())
    }
}

pub(crate) fn captured<I, S>(args: I) -> Result<Output, Error>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = command().args(args).stdin(Stdio::null()).output()?;
    if output.status.success() {
        Ok(output)
    } else {
        forward(&output);
        Err(output.status.into())
    }
}

/// Run git and return its output even when the status is non-zero.
///
/// Leave stderr as Git wrote it. Failing to spawn `git` is an error.
pub(crate) fn captured_raw<I, S>(args: I) -> Result<Output, Error>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Ok(command().args(args).stdin(Stdio::null()).output()?)
}

pub(crate) fn stdout_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .trim_end_matches(['\n', '\r'])
        .to_string()
}

/// Stdout with trailing newlines removed, without decoding the bytes.
pub(crate) fn stdout_bytes(output: &Output) -> Vec<u8> {
    let mut bytes = output.stdout.clone();
    while bytes
        .last()
        .is_some_and(|byte| *byte == b'\n' || *byte == b'\r')
    {
        bytes.pop();
    }
    bytes
}

pub(crate) fn bytes_as_os(bytes: &[u8]) -> OsString {
    #[cfg(unix)]
    {
        OsString::from_vec(bytes.to_vec())
    }
    #[cfg(not(unix))]
    {
        OsString::from(String::from_utf8_lossy(bytes).as_ref())
    }
}

pub(crate) fn os_as_bytes(value: &OsStr) -> Vec<u8> {
    #[cfg(unix)]
    {
        value.as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        value.to_string_lossy().into_owned().into_bytes()
    }
}

pub(crate) fn repo_args(root: &Path, args: &[&str]) -> Vec<OsString> {
    let mut cmd = Vec::with_capacity(args.len() + 2);
    cmd.push(OsStr::new("-C").to_os_string());
    cmd.push(root.as_os_str().to_os_string());
    cmd.extend(args.iter().map(|arg| OsStr::new(arg).to_os_string()));
    cmd
}

fn forward(output: &Output) {
    let mut err = io::stderr().lock();
    let _ = err.write_all(&output.stderr);
}

#[cfg(test)]
mod tests {
    use super::parse_version;

    #[test]
    fn parses_git_version_lines() {
        assert_eq!(parse_version("git version 2.47.3"), Some((2, 47)));
        assert_eq!(parse_version("git version 2.42"), Some((2, 42)));
        assert_eq!(
            parse_version("git version 2.39.0.windows.1"),
            Some((2, 39))
        );
        assert_eq!(
            parse_version("git version 2.47.3 (Apple Git-150)"),
            Some((2, 47))
        );
        assert_eq!(parse_version("not git"), None);
    }
}
