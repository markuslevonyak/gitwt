use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[cfg(unix)]
use std::process::Stdio;

use tempfile::TempDir;

pub(super) struct Temp {
    dir: TempDir,
}

impl Temp {
    pub(super) fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
        }
    }

    pub(super) fn path(&self) -> &Path {
        self.dir.path()
    }

    pub(super) fn config(&self, body: &str) -> PathBuf {
        let path = self.path().join("gitconfig");
        fs::write(
            &path,
            format!(
                "[user]\n\tname = Test\n\temail = test@example.com\n\
                 [commit]\n\tgpgsign = false\n{body}"
            ),
        )
        .unwrap();
        path
    }
}

pub(super) fn scrub_git_env(cmd: &mut Command, config: &Path) {
    for (key, _) in env::vars() {
        if key.starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    cmd.env("GIT_CONFIG_GLOBAL", config);
    cmd.env("GIT_CONFIG_SYSTEM", "/dev/null");
    cmd.env("GIT_CONFIG_NOSYSTEM", "1");
}

pub(super) fn gitwt(cwd: &Path, config: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gitwt"));
    cmd.args(args).current_dir(cwd);
    scrub_git_env(&mut cmd, config);
    cmd.output().unwrap()
}

pub(super) fn git(cwd: &Path, config: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(cwd);
    scrub_git_env(&mut cmd, config);
    cmd.output().unwrap()
}

pub(super) fn git_ok(cwd: &Path, config: &Path, args: &[&str]) -> Output {
    let output = git(cwd, config, args);
    assert!(
        output.status.success(),
        "git {args:?} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

pub(super) fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_string()
}

pub(super) fn abbrev_head(root: &Path, config: &Path) -> String {
    text(&git_ok(root, config, &["rev-parse", "--abbrev-ref", "HEAD"]).stdout)
        .trim()
        .to_string()
}

pub(super) fn main_config(temp: &Temp) -> PathBuf {
    temp.config("[init]\n\tdefaultBranch = main\n")
}

pub(super) fn source_repo(temp: &Temp, config: &Path) -> PathBuf {
    let path = temp.path().join("src");
    fs::create_dir_all(&path).unwrap();
    git_ok(&path, config, &["init", "-q", "-b", "main"]);
    fs::write(path.join("a.txt"), "hello\n").unwrap();
    git_ok(&path, config, &["add", "a.txt"]);
    git_ok(&path, config, &["commit", "-q", "-m", "init"]);
    git_ok(&path, config, &["branch", "feature/topic"]);
    git_ok(&path, config, &["tag", "v1.0"]);
    path
}

pub(super) fn refs(cwd: &Path, config: &Path) -> Vec<String> {
    let output = git_ok(cwd, config, &["for-each-ref", "--format=%(refname)"]);
    let mut names: Vec<String> =
        text(&output.stdout).lines().map(str::to_string).collect();
    names.sort();
    names
}

#[cfg(unix)]
pub(super) fn output_with_stdout_closed(
    cwd: &Path,
    config: &Path,
    args: &[&str],
) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gitwt"));
    cmd.args(args).current_dir(cwd);
    scrub_git_env(&mut cmd, config);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    drop(child.stdout.take());
    child.wait_with_output().unwrap()
}
