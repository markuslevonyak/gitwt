//! Directory names guessed the way `git clone` guesses them.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};
#[cfg(windows)]
use std::os::windows::ffi::{OsStrExt, OsStringExt};

use crate::error::Error;

/// The directory `git clone <repo>` would create when no directory is given.
pub(crate) fn destination_name(repo: &OsStr) -> Result<OsString, Error> {
    let path = Path::new(repo);
    let is_bundle = repo_is_bundle(path);
    // A URL is text, so Git's basename runs on its bytes. A Windows path, or a
    // path that is not Unicode, is named from its last component.
    if let Some(text) = repo.to_str()
        && !is_local_path(text)
    {
        return directory_name(text.as_bytes(), is_bundle);
    }
    local_directory_name(path, is_bundle)
}

fn is_local_path(text: &str) -> bool {
    #[cfg(windows)]
    {
        // `C:` and `\` are path syntax. Any other colon is `host:path`.
        if text.contains("://") {
            return false;
        }
        let bytes = text.as_bytes();
        if bytes.len() >= 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
        {
            return true;
        }
        text.contains('\\') || !text.contains(':')
    }
    #[cfg(not(windows))]
    {
        // Paths and URLs both go through Git's basename.
        let _ = text;
        false
    }
}

fn local_directory_name(
    path: &Path,
    is_bundle: bool,
) -> Result<OsString, Error> {
    // `repo/.git` names the parent. The `.git` entry is the repository.
    let named = if path.file_name() == Some(OsStr::new(".git")) {
        path.parent().and_then(Path::file_name)
    } else {
        path.file_name()
    };
    let Some(name) = named else {
        return Err(guess_error());
    };
    let suffix = if is_bundle { ".bundle" } else { ".git" };
    let name = strip_one_suffix(name, suffix);
    if name.is_empty() {
        return Err(guess_error());
    }
    Ok(name)
}

fn strip_one_suffix(name: &OsStr, suffix: &str) -> OsString {
    if let Some(text) = name.to_str() {
        return text
            .strip_suffix(suffix)
            .map(OsString::from)
            .unwrap_or_else(|| name.to_os_string());
    }
    strip_raw_suffix(name, suffix).unwrap_or_else(|| name.to_os_string())
}

#[cfg(unix)]
fn strip_raw_suffix(name: &OsStr, suffix: &str) -> Option<OsString> {
    let bytes = name.as_bytes();
    let suffix = suffix.as_bytes();
    bytes
        .strip_suffix(suffix)
        .map(|rest| OsString::from_vec(rest.to_vec()))
}

#[cfg(windows)]
fn strip_raw_suffix(name: &OsStr, suffix: &str) -> Option<OsString> {
    let wide: Vec<u16> = name.encode_wide().collect();
    let suffix: Vec<u16> = OsStr::new(suffix).encode_wide().collect();
    if wide.len() < suffix.len() || !wide.ends_with(&suffix) {
        return None;
    }
    Some(OsString::from_wide(&wide[..wide.len() - suffix.len()]))
}

/// Git's `git_url_basename`, for a non-bare destination.
fn directory_name(bytes: &[u8], is_bundle: bool) -> Result<OsString, Error> {
    let mut start = skip_scheme(bytes);
    let mut end = bytes.len();
    start = skip_userinfo(bytes, start, end);
    end = strip_trailing(bytes, start, end);
    end = strip_hostname_port(bytes, start, end);
    start = last_component(bytes, start, end);
    let len = strip_vcs_suffix(bytes, start, end - start, is_bundle);

    if len == 0 || (len == 1 && bytes[start] == b'/') {
        return Err(guess_error());
    }

    let squashed = squash_whitespace(&bytes[start..start + len]);
    let name = String::from_utf8(squashed).map_err(|_| guess_error())?;
    if name.is_empty() {
        return Err(guess_error());
    }
    Ok(name.into())
}

fn skip_scheme(bytes: &[u8]) -> usize {
    bytes
        .windows(3)
        .position(|window| window == b"://")
        .map_or(0, |pos| pos + 3)
}

fn skip_userinfo(bytes: &[u8], mut start: usize, end: usize) -> usize {
    let mut index = start;
    while index < end && bytes[index] != b'/' {
        if bytes[index] == b'@' {
            start = index + 1;
        }
        index += 1;
    }
    start
}

fn strip_trailing(bytes: &[u8], start: usize, mut end: usize) -> usize {
    while start < end
        && (bytes[end - 1] == b'/' || is_ascii_space(bytes[end - 1]))
    {
        end -= 1;
    }
    if end.saturating_sub(start) > 5
        && bytes[end - 5] == b'/'
        && &bytes[end - 4..end] == b".git"
    {
        end -= 5;
        while start < end && bytes[end - 1] == b'/' {
            end -= 1;
        }
    }
    end
}

/// Drop a trailing `:port` when the remainder is only a hostname.
///
/// A path such as `/mirror/pkg:2222.git` keeps the component `2222`.
fn strip_hostname_port(bytes: &[u8], start: usize, mut end: usize) -> usize {
    let slice = &bytes[start..end];
    if !slice.contains(&b'/') && slice.contains(&b':') {
        let mut ptr = end;
        while start < ptr && bytes[ptr - 1].is_ascii_digit() {
            ptr -= 1;
        }
        if start < ptr && bytes[ptr - 1] == b':' {
            end = ptr - 1;
        }
    }
    end
}

fn last_component(bytes: &[u8], start: usize, end: usize) -> usize {
    let mut ptr = end;
    while start < ptr && bytes[ptr - 1] != b'/' && bytes[ptr - 1] != b':' {
        ptr -= 1;
    }
    ptr
}

fn strip_vcs_suffix(
    bytes: &[u8],
    start: usize,
    mut len: usize,
    is_bundle: bool,
) -> usize {
    let suffix: &[u8] = if is_bundle { b".bundle" } else { b".git" };
    if len >= suffix.len()
        && &bytes[start + len - suffix.len()..start + len] == suffix
    {
        len -= suffix.len();
    }
    len
}

fn guess_error() -> Error {
    Error::fatal(
        "No directory name could be guessed.\n\
         Please specify a directory on the command line",
    )
}

fn squash_whitespace(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut prev_space = true;
    for &byte in input {
        let byte = if byte < 0x20 { b' ' } else { byte };
        if is_ascii_space(byte) {
            if prev_space {
                continue;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
        out.push(byte);
    }
    if prev_space && !out.is_empty() {
        out.pop();
    }
    out
}

fn is_ascii_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// Match the `is_bundle` flag `git clone` passes to `git_url_basename`.
///
/// Git looks for a repository at `path`, `path/.git`, `path.git`, and
/// `path.git/.git` before a bundle. A stray `HEAD` or an empty `.git` is not a
/// repository, so the bundle keeps its own name.
fn repo_is_bundle(path: &Path) -> bool {
    if is_git_directory(path) || is_git_directory(&git_suffix(path)) {
        return false;
    }
    path.is_file() || bundle_sibling(path).is_file()
}

fn git_suffix(path: &Path) -> PathBuf {
    let mut candidate = path.as_os_str().to_os_string();
    candidate.push(".git");
    PathBuf::from(candidate)
}

fn bundle_sibling(path: &Path) -> PathBuf {
    let mut candidate = path.as_os_str().to_os_string();
    candidate.push(".bundle");
    PathBuf::from(candidate)
}

fn is_git_directory(path: &Path) -> bool {
    // Git uses stat, so a symlink to a repository is a repository.
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if meta.is_dir() {
        if git_dir_signature(path) {
            return true;
        }
        let dot_git = path.join(".git");
        if git_dir_signature(&dot_git) || is_gitfile(&dot_git) {
            return true;
        }
    }
    is_gitfile(path)
}

/// A git directory has a valid `HEAD` and either `refs` plus `objects` or a
/// `commondir` that has them. Git uses this before the bundle check.
fn git_dir_signature(path: &Path) -> bool {
    if !path.is_dir() || !valid_head(&path.join("HEAD")) {
        return false;
    }
    let common = common_dir(path);
    common.join("refs").is_dir() && common.join("objects").is_dir()
}

fn common_dir(path: &Path) -> PathBuf {
    let file = path.join("commondir");
    // A fifo blocks in `read`. A commondir is a short path.
    let Ok(meta) = fs::metadata(&file) else {
        return path.to_path_buf();
    };
    if !meta.is_file() {
        return path.to_path_buf();
    }
    let Ok(mut opened) = File::open(&file) else {
        return path.to_path_buf();
    };
    let mut buf = [0_u8; 4096];
    let Ok(len) = opened.read(&mut buf) else {
        return path.to_path_buf();
    };
    let text = buf[..len].trim_ascii();
    if text.is_empty() {
        return path.to_path_buf();
    }
    let Ok(text) = std::str::from_utf8(text) else {
        return path.to_path_buf();
    };
    let rel = Path::new(text);
    if rel.is_absolute() {
        rel.to_path_buf()
    } else {
        path.join(rel)
    }
}

fn valid_head(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        let Ok(target) = fs::read_link(path) else {
            return false;
        };
        return head_symlink_is_ref(&target);
    }
    // A fifo would block in `open`. Git only reads a regular file.
    if !meta.is_file() {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut buf = [0_u8; 256];
    let Ok(len) = file.read(&mut buf) else {
        return false;
    };
    let buf = &buf[..len];
    if let Some(rest) = buf.strip_prefix(b"ref:") {
        return rest.trim_ascii_start().starts_with(b"refs/");
    }
    buf.len() >= 40 && buf[..40].iter().all(u8::is_ascii_hexdigit)
}

fn head_symlink_is_ref(target: &Path) -> bool {
    if let Some(text) = target.to_str() {
        return text.starts_with("refs/");
    }
    // Git accepts a `HEAD` symlink to `refs/…` that is not Unicode.
    #[cfg(unix)]
    {
        target.as_os_str().as_bytes().starts_with(b"refs/")
    }
    #[cfg(not(unix))]
    {
        false
    }
}

fn is_gitfile(path: &Path) -> bool {
    // A fifo blocks in `open`. Git requires a regular file longer than the
    // `gitdir: ` prefix.
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() <= 8 {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut signature = [0_u8; 8];
    file.read_exact(&mut signature).is_ok() && &signature == b"gitdir: "
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::TempDir;

    use super::{destination_name, directory_name, local_directory_name};

    #[test]
    fn decoy_directories_do_not_hide_a_bundle() {
        let scratch = TempDir::new().unwrap();
        let bundle = scratch.path().join("notes.bundle");
        fs::write(&bundle, "bundle\n").unwrap();
        let decoy = scratch.path().join("notes.bundle.git");

        fs::create_dir(&decoy).unwrap();
        fs::write(decoy.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(destination_name(bundle.as_os_str()).unwrap(), "notes");

        fs::remove_dir_all(&decoy).unwrap();
        fs::create_dir_all(decoy.join(".git")).unwrap();
        assert_eq!(destination_name(bundle.as_os_str()).unwrap(), "notes");

        fs::remove_dir_all(&decoy).unwrap();
        fs::create_dir(&decoy).unwrap();
        fs::write(decoy.join(".git"), "not a gitfile\n").unwrap();
        assert_eq!(destination_name(bundle.as_os_str()).unwrap(), "notes");

        fs::remove_dir_all(&decoy).unwrap();
        fs::create_dir_all(decoy.join("objects")).unwrap();
        fs::write(decoy.join("config"), "[core]\n").unwrap();
        assert_eq!(destination_name(bundle.as_os_str()).unwrap(), "notes");

        fs::create_dir_all(decoy.join("refs")).unwrap();
        fs::write(decoy.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(
            destination_name(bundle.as_os_str()).unwrap(),
            "notes.bundle"
        );
    }

    #[test]
    fn local_directory_name_uses_the_final_component() {
        assert_eq!(
            local_directory_name(Path::new("proj/app.git"), false).unwrap(),
            "app"
        );
        assert_eq!(
            local_directory_name(Path::new("repo/.git"), false).unwrap(),
            "repo"
        );
        assert_eq!(
            local_directory_name(Path::new("notes.bundle"), true).unwrap(),
            "notes"
        );
        assert!(local_directory_name(Path::new(".git"), false).is_err());
    }

    #[test]
    fn matches_git_clone_examples() {
        let cases = [
            ("/path/to/repo.git", "repo"),
            ("/path/to/repo.git/", "repo"),
            ("/path/to/repo", "repo"),
            ("repo.git", "repo"),
            ("repo.git.git", "repo.git"),
            ("host.xz:project/.git", "project"),
            ("git@github.com:user/repo.git", "repo"),
            ("https://github.com/user/repo.git", "repo"),
            ("https://github.com/user/repo/", "repo"),
            ("https://user:token@github.com/org/repo.git", "repo"),
            ("ssh://git@github.com/user/repo.git", "repo"),
            ("ssh://git@github.com:22/user/repo.git", "repo"),
            ("ssh://example.com:2222", "example.com"),
            ("http://example.com/user/notes.txt", "notes.txt"),
            ("/mirror/pkg:2222.git", "2222"),
            ("  spaced.git", "spaced"),
            ("weird\tname.git", "weird name"),
        ];
        for (repo, want) in cases {
            assert_eq!(
                directory_name(repo.as_bytes(), false).unwrap(),
                want,
                "{repo}"
            );
        }
    }

    #[test]
    fn rejects_a_name_that_is_only_dot_git() {
        assert!(directory_name(b".git", false).is_err());
        assert!(directory_name(b"/.git", false).is_err());
        assert_eq!(
            directory_name(b"https://example.com/.git", false).unwrap(),
            "example.com"
        );
    }

    #[test]
    fn strips_bundle_suffix_only_for_bundles() {
        assert_eq!(directory_name(b"notes.bundle", true).unwrap(), "notes");
        assert_eq!(
            directory_name(b"notes.bundle", false).unwrap(),
            "notes.bundle"
        );
        assert_eq!(directory_name(b"weird.git", true).unwrap(), "weird.git");
    }

    #[cfg(unix)]
    mod unix {
        use std::ffi::OsStr;
        use std::fs;
        use std::process::Command;
        use std::sync::mpsc;
        use std::thread;
        use std::time::Duration;

        use tempfile::TempDir;

        use super::super::destination_name;

        #[test]
        fn bundle_probe_does_not_block_on_a_fifo() {
            let scratch = TempDir::new().unwrap();
            let fifo = scratch.path().join("clonefifo");
            assert!(
                Command::new("mkfifo")
                    .arg(&fifo)
                    .status()
                    .unwrap()
                    .success()
            );
            let path = fifo.to_str().unwrap().to_string();
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let _ = tx.send(destination_name(OsStr::new(&path)));
            });
            let name = rx
                .recv_timeout(Duration::from_secs(2))
                .expect("bundle probe blocked on a fifo")
                .unwrap();
            assert_eq!(name, "clonefifo");
        }

        #[test]
        fn commondir_fifo_does_not_block_the_bundle_probe() {
            let scratch = TempDir::new().unwrap();
            let bundle = scratch.path().join("notes.bundle");
            fs::write(&bundle, "bundle\n").unwrap();
            let repo = scratch.path().join("notes.bundle.git");
            fs::create_dir_all(repo.join("refs")).unwrap();
            fs::create_dir_all(repo.join("objects")).unwrap();
            fs::write(repo.join("HEAD"), "ref: refs/heads/main\n").unwrap();
            let fifo = repo.join("commondir");
            assert!(
                Command::new("mkfifo")
                    .arg(&fifo)
                    .status()
                    .unwrap()
                    .success()
            );
            let path = bundle.as_os_str().to_os_string();
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let _ = tx.send(destination_name(&path));
            });
            let name = rx
                .recv_timeout(Duration::from_secs(2))
                .expect("bundle probe blocked on a commondir fifo")
                .unwrap();
            assert_eq!(name, "notes.bundle");
        }
    }
}
