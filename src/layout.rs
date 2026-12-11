//! Files and refs shared by `init` and `clone`.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Output;

#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;

use crate::dest::validate_worktree_path;
use crate::error::Error;
use crate::git::{
    self, bytes_as_os, captured, inherit, os_as_bytes, repo_args,
    stdout_bytes, stdout_text,
};

pub(crate) const GITFILE: &str = "gitdir: ./.bare\n";

pub(crate) fn write_gitfile(root: &Path) -> Result<(), Error> {
    fs::write(root.join(".git"), GITFILE)
        .map_err(|err| Error::io("Failed to write '.git'", err))
}

pub(crate) fn enable_reflogs(root: &Path) -> Result<(), Error> {
    // A bare clone leaves this unset. A value passed with `-c` must stay.
    if config_value(root, "core.logAllRefUpdates")?.is_some() {
        return Ok(());
    }
    inherit(repo_args(
        root,
        &["config", "core.logAllRefUpdates", "true"],
    ))
}

/// What `HEAD` refers to immediately after `git init --bare` or
/// `git clone --bare`.
pub(crate) enum Head {
    /// A branch that already has commits.
    Branch(OsString),
    /// A symbolic branch with no commits yet.
    Unborn(OsString),
    /// `HEAD` is a raw commit ID.
    Detached(String),
}

pub(crate) fn read_head(root: &Path) -> Result<Head, Error> {
    let symbolic =
        captured_raw_repo(root, &["symbolic-ref", "--quiet", "HEAD"])?;
    if symbolic.status.success() {
        let name = stdout_bytes(&symbolic);
        let Some(branch) = name.strip_prefix(b"refs/heads/") else {
            return Err(Error::fatal(format!(
                "HEAD '{}' is not a branch under 'refs/heads/'.",
                String::from_utf8_lossy(&name)
            )));
        };
        let branch = bytes_as_os(branch);
        let verified = captured_raw_repo(
            root,
            &["rev-parse", "--verify", "--quiet", "HEAD"],
        )?;
        if verified.status.success() {
            Ok(Head::Branch(branch))
        } else {
            Ok(Head::Unborn(branch))
        }
    } else {
        let oid = stdout_text(&captured(repo_args(
            root,
            &["rev-parse", "--verify", "HEAD"],
        ))?);
        if oid.is_empty() {
            return Err(Error::fatal("Could not read HEAD."));
        }
        Ok(Head::Detached(oid))
    }
}

/// Turn the local branches created by `git clone --bare` into remote-tracking
/// branches.
///
/// A bare clone copies every remote head into `refs/heads/*` and writes no
/// fetch refspec. A normal clone keeps one local branch and puts the rest at
/// `refs/remotes/<remote>/*`.
pub(crate) fn rewrite_heads_as_remote_tracking(
    root: &Path,
    remote: &OsStr,
) -> Result<(), Error> {
    let listing = captured(repo_args(
        root,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/heads",
        ],
    ))?;
    // A ref name cannot contain a newline. Keep the bytes so a name that is
    // not Unicode is not replaced.
    for record in listing.stdout.split(|byte| *byte == b'\n') {
        let record = record.strip_suffix(b"\r").unwrap_or(record);
        if record.is_empty() {
            continue;
        }
        let Some(space) = record.iter().position(|byte| *byte == b' ') else {
            continue;
        };
        let Ok(oid) = std::str::from_utf8(&record[..space]) else {
            continue;
        };
        let refname = &record[space + 1..];
        let Some(branch) = refname.strip_prefix(b"refs/heads/") else {
            continue;
        };
        let remote_ref = remote_ref(remote, bytes_as_os(branch));
        let mut update = repo_args(root, &["update-ref"]);
        update.push(remote_ref);
        update.push(oid.into());
        inherit(update)?;
        let mut delete = repo_args(root, &["update-ref", "-d"]);
        delete.push(bytes_as_os(refname));
        inherit(delete)?;
    }
    let key = join_suffix(&join_ref("remote.", remote), ".fetch");
    let fetch =
        join_suffix(&join_ref("+refs/heads/*:refs/remotes/", remote), "/*");
    // `--local` ignores a global refspec. `--add` keeps one from `-c`.
    if !local_config_values(root, &key)?
        .iter()
        .any(|value| value == &fetch)
    {
        let mut args = repo_args(root, &["config", "--add"]);
        args.push(key);
        args.push(fetch);
        inherit(args)?;
    }
    Ok(())
}

/// The remote `git clone` created.
///
/// `--origin` wins, then `clone.defaultRemoteName`, then `origin`.
/// `git remote` is the wrong source: an extra `-c remote.aaa.url=...` is
/// listed first.
pub(crate) fn remote_name(
    root: &Path,
    origin: Option<&OsStr>,
) -> Result<OsString, Error> {
    let name = match origin {
        Some(origin) => origin.to_os_string(),
        None => config_value(root, "clone.defaultRemoteName")?
            .filter(|name| !name.is_empty())
            .map(OsString::from)
            .unwrap_or_else(|| OsString::from("origin")),
    };
    if !remote_configured(root, &name)? {
        return Err(Error::fatal(format!(
            "Clone did not configure remote '{}'.",
            name.to_string_lossy()
        )));
    }
    Ok(name)
}

fn remote_configured(root: &Path, name: &OsStr) -> Result<bool, Error> {
    let output = captured_raw_repo(root, &["remote"])?;
    if !output.status.success() {
        return Err(Error::fatal("Clone did not configure a remote."));
    }
    let wanted = os_as_bytes(name);
    Ok(output
        .stdout
        .split(|byte| *byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .any(|line| line == wanted.as_slice()))
}

pub(crate) fn ref_exists(
    root: &Path,
    refname: impl AsRef<OsStr>,
) -> Result<bool, Error> {
    let mut args = repo_args(root, &["show-ref", "--verify", "--quiet"]);
    args.push(refname.as_ref().to_os_string());
    let output = git::captured_raw(args)?;
    Ok(output.status.success())
}

pub(crate) fn commit_id(
    root: &Path,
    rev: impl AsRef<OsStr>,
) -> Result<String, Error> {
    let mut args = repo_args(root, &["rev-parse", "--verify"]);
    args.push(rev.as_ref().to_os_string());
    Ok(stdout_text(&captured(args)?))
}

/// Point `refs/remotes/<remote>/HEAD` at a branch without querying the remote.
pub(crate) fn set_remote_head(
    root: &Path,
    remote: &OsStr,
    branch: impl AsRef<OsStr>,
) -> Result<(), Error> {
    let mut args = repo_args(root, &["symbolic-ref"]);
    args.push(remote_ref(remote, "HEAD"));
    args.push(remote_ref(remote, branch));
    inherit(args)
}

pub(crate) fn add_tracking_worktree(
    root: &Path,
    branch: impl AsRef<OsStr>,
    remote: &OsStr,
    tip: &str,
    quiet: bool,
) -> Result<(), Error> {
    let branch = branch.as_ref();
    validate_worktree_path(branch)?;
    let local_ref = join_ref("refs/heads/", branch);
    // The branch name is a full ref, not an option. `worktree add -b` rejects
    // names such as `--force` that `git clone` accepts.
    let mut create = repo_args(root, &["update-ref"]);
    create.push(local_ref.clone());
    create.push(tip.into());
    inherit(create)?;
    let mut args = repo_args(root, &["worktree", "add", "--detach"]);
    push_quiet(&mut args, quiet);
    args.push("--".into());
    args.push(branch.into());
    args.push(tip.into());
    inherit(args)?;
    point_worktree_at_branch(root, branch, &local_ref)?;
    configure_upstream(root, branch, remote)?;
    point_common_head_at_branch(root, branch)?;
    relativize_worktree_links(root, branch)
}

pub(crate) fn add_orphan_worktree(
    root: &Path,
    branch: impl AsRef<OsStr>,
) -> Result<(), Error> {
    let branch = branch.as_ref();
    validate_worktree_path(branch)?;
    // `--orphan -b <name>` rejects a name Git's own `init -b` accepts. Create
    // a throwaway unborn branch, then point the worktree at the real name. The
    // throwaway ref is never written. Always quiet: the name is not the branch
    // the user asked for.
    let mut args = repo_args(
        root,
        &["worktree", "add", "-q", "--orphan", "-b", "gitwt-unborn"],
    );
    args.push("--".into());
    args.push(branch.into());
    inherit(args)?;
    let local_ref = join_ref("refs/heads/", branch);
    point_worktree_at_branch(root, branch, &local_ref)?;
    point_common_head_at_branch(root, branch)?;
    relativize_worktree_links(root, branch)
}

pub(crate) fn add_detached_worktree(
    root: &Path,
    path: impl AsRef<OsStr>,
    commit: impl AsRef<OsStr>,
    quiet: bool,
) -> Result<(), Error> {
    let path = path.as_ref();
    let commit = commit.as_ref();
    validate_worktree_path(path)?;
    let mut args = repo_args(root, &["worktree", "add", "--detach"]);
    push_quiet(&mut args, quiet);
    args.push("--".into());
    args.push(path.into());
    args.push(commit.to_os_string());
    inherit(args)?;
    detach_common_head(root, commit)?;
    relativize_worktree_links(root, path)
}

// `git -C <project>` reads the bare HEAD. Rewriting remote heads can delete
// the branch that HEAD names.
fn point_common_head_at_branch(
    root: &Path,
    branch: &OsStr,
) -> Result<(), Error> {
    let local_ref = join_ref("refs/heads/", branch);
    let mut args = repo_args(root, &["symbolic-ref", "HEAD"]);
    args.push(local_ref);
    inherit(args)
}

// A tag or a raw commit has no branch for the bare HEAD to name.
fn detach_common_head(root: &Path, commit: &OsStr) -> Result<(), Error> {
    let peeled = join_suffix(commit, "^{commit}");
    let mut resolve =
        repo_args(root, &["rev-parse", "--verify", "--end-of-options"]);
    resolve.push(peeled);
    let oid = stdout_text(&captured(resolve)?);
    inherit(repo_args(
        root,
        &["update-ref", "--no-deref", "HEAD", oid.as_str()],
    ))
}

// `git worktree add` records an absolute gitdir. A relative one keeps
// `git status` working after the project directory moves. The administrative
// gitdir file stays absolute; Git rejects a relative path there.
fn relativize_worktree_links(
    root: &Path,
    worktree: &OsStr,
) -> Result<(), Error> {
    let dot_git = root.join(worktree).join(".git");
    let admin = read_gitdir_path(&dot_git)?;
    let Some(id) = admin.file_name() else {
        return Err(Error::fatal("Worktree gitdir is empty."));
    };
    // Git canonicalizes the absolute gitdir. Step up by the worktree's own
    // components so a symlink in the destination stays inside the project.
    let depth = Path::new(worktree)
        .components()
        .filter(|component| matches!(component, Component::Normal(_)))
        .count();
    let mut relative = PathBuf::new();
    for _ in 0..depth {
        relative.push("..");
    }
    relative.push(".bare");
    relative.push("worktrees");
    relative.push(id);
    let mut body = b"gitdir: ".to_vec();
    body.extend(path_bytes(&relative));
    body.push(b'\n');
    fs::write(&dot_git, body)
        .map_err(|err| Error::io("Failed to write worktree gitdir", err))
}

// `gitdir:` paths use `/` on every OS.
fn path_bytes(path: &Path) -> Vec<u8> {
    let mut out = Vec::new();
    for component in path.components() {
        if !out.is_empty() {
            out.push(b'/');
        }
        match component {
            Component::ParentDir => out.extend(b".."),
            Component::CurDir => out.push(b'.'),
            Component::Normal(name) => out.extend(os_as_bytes(name)),
            Component::RootDir => out.push(b'/'),
            Component::Prefix(prefix) => {
                out.extend(os_as_bytes(prefix.as_os_str()));
            }
        }
    }
    out
}

pub(crate) fn join_ref(
    prefix: impl AsRef<OsStr>,
    name: impl AsRef<OsStr>,
) -> OsString {
    let mut bytes = os_as_bytes(prefix.as_ref());
    bytes.extend(os_as_bytes(name.as_ref()));
    bytes_as_os(&bytes)
}

pub(crate) fn remote_ref(remote: &OsStr, name: impl AsRef<OsStr>) -> OsString {
    join_ref(join_suffix(&join_ref("refs/remotes/", remote), "/"), name)
}

fn read_gitdir_path(path: &Path) -> Result<PathBuf, Error> {
    let bytes = fs::read(path)
        .map_err(|err| Error::io("Failed to read worktree gitdir", err))?;
    let bytes = bytes.as_slice().trim_ascii();
    let bytes = bytes.strip_prefix(b"gitdir:").unwrap_or(bytes).trim_ascii();
    if bytes.is_empty() {
        return Err(Error::fatal("Worktree gitdir is empty."));
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(PathBuf::from(text));
    }
    // A non-Unicode absolute path is stored as raw bytes.
    #[cfg(unix)]
    {
        Ok(PathBuf::from(OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    Err(Error::fatal("Worktree gitdir is not valid text."))
}

fn point_worktree_at_branch(
    root: &Path,
    worktree: &OsStr,
    local_ref: &OsStr,
) -> Result<(), Error> {
    let mut args = repo_args(&root.join(worktree), &["symbolic-ref", "HEAD"]);
    args.push(local_ref.to_os_string());
    inherit(args)
}

fn push_quiet(args: &mut Vec<OsString>, quiet: bool) {
    if quiet {
        args.push("-q".into());
    }
}

pub(crate) fn configure_upstream(
    root: &Path,
    branch: impl AsRef<OsStr>,
    remote: &OsStr,
) -> Result<(), Error> {
    let branch = branch.as_ref();
    let remote_key = join_ref("branch.", join_suffix(branch, ".remote"));
    let merge_key = join_ref("branch.", join_suffix(branch, ".merge"));
    let merge = join_ref("refs/heads/", branch);
    let mut set_remote = repo_args(root, &["config"]);
    set_remote.push(remote_key);
    set_remote.push(remote.to_os_string());
    inherit(set_remote)?;
    let mut set_merge = repo_args(root, &["config"]);
    set_merge.push(merge_key);
    set_merge.push(merge);
    inherit(set_merge)?;
    // `local` does not apply: the upstream is a remote.
    let Some(mode) = config_value(root, "branch.autoSetupRebase")? else {
        return Ok(());
    };
    let rebase = match mode.as_str() {
        "never" | "local" => false,
        "remote" | "always" => true,
        _ => {
            return Err(Error::fatal(
                "Malformed value for 'branch.autosetuprebase'.",
            ));
        }
    };
    if !rebase {
        return Ok(());
    }
    let key = join_ref("branch.", join_suffix(branch, ".rebase"));
    let mut args = repo_args(root, &["config"]);
    args.push(key);
    args.push("true".into());
    inherit(args)
}

fn join_suffix(name: &OsStr, suffix: &str) -> OsString {
    let mut bytes = os_as_bytes(name);
    bytes.extend(suffix.as_bytes());
    bytes_as_os(&bytes)
}

pub(crate) fn short_oid(root: &Path, oid: &str) -> Result<String, Error> {
    let short = stdout_text(&captured(repo_args(
        root,
        &["rev-parse", "--short", oid],
    ))?);
    if short.is_empty() {
        Err(Error::fatal(format!(
            "Could not abbreviate commit '{oid}'.",
        )))
    } else {
        Ok(short)
    }
}

fn captured_raw_repo(root: &Path, args: &[&str]) -> Result<Output, Error> {
    crate::git::captured_raw(repo_args(root, args))
}

fn config_value(root: &Path, key: &str) -> Result<Option<String>, Error> {
    let output = captured_raw_repo(root, &["config", "--get", key])?;
    if output.status.success() {
        let text = stdout_text(&output);
        return Ok((!text.is_empty()).then_some(text));
    }
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    Err(config_failure(&output, key))
}

fn local_config_values(
    root: &Path,
    key: &OsStr,
) -> Result<Vec<OsString>, Error> {
    let mut args = repo_args(root, &["config", "--local", "--get-all"]);
    args.push(key.to_os_string());
    let output = git::captured_raw(args)?;
    if output.status.success() {
        return Ok(output
            .stdout
            .split(|byte| *byte == b'\n')
            .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
            .filter(|line| !line.is_empty())
            .map(bytes_as_os)
            .collect());
    }
    if output.status.code() == Some(1) {
        return Ok(Vec::new());
    }
    Err(config_failure(&output, key))
}

fn config_failure(output: &Output, key: impl AsRef<OsStr>) -> Error {
    let detail = String::from_utf8_lossy(&output.stderr);
    let detail = detail.trim();
    if detail.is_empty() {
        Error::fatal(format!(
            "Failed to read config '{}'.",
            key.as_ref().to_string_lossy()
        ))
    } else {
        Error::fatal(detail.to_string())
    }
}
