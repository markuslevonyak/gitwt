//! The project directory gitwt creates, and what is removed if setup fails.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf, absolute};

use crate::error::Error;

/// A project root that is removed again when setup fails.
pub(crate) struct Destination {
    /// Absolute path used for Git commands.
    pub absolute: PathBuf,
    /// Path the user typed. Error messages use it unchanged.
    pub display: PathBuf,
    /// Ancestor this command created, removed again if setup fails.
    ///
    /// `create_dir_all` also creates missing parents. Those go with the
    /// destination, matching `git clone`.
    created_tree: Option<PathBuf>,
    armed: bool,
    worktree: Option<OsString>,
}

impl Destination {
    pub(crate) fn prepare(display: &Path) -> Result<Self, Error> {
        // Collapse `.` and `..` before any create. Otherwise
        // `missing/../../important` is "absent" to `exists` and
        // `create_dir_all` writes into the directory that already exists.
        let absolute = normalize_lexical(display)?;
        match fs::symlink_metadata(&absolute) {
            Ok(meta) => {
                if empty_dir(&absolute, &meta, display)? {
                    return Ok(Self {
                        absolute,
                        display: display.to_path_buf(),
                        created_tree: None,
                        armed: true,
                        worktree: None,
                    });
                }
                return Err(not_empty(display));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(inspect(display, err)),
        }

        let created_tree = highest_created_ancestor(&absolute);
        if let Err(err) = fs::create_dir_all(&absolute) {
            remove_created_directory(&created_tree);
            return Err(Error::fatal(format!(
                "Failed to create directory '{}': {err}",
                display.display()
            )));
        }
        Ok(Self {
            absolute,
            display: display.to_path_buf(),
            created_tree: Some(created_tree),
            armed: true,
            worktree: None,
        })
    }

    pub(crate) fn set_worktree<S>(&mut self, relative: S)
    where
        S: Into<OsString>,
    {
        self.worktree = Some(relative.into());
    }

    pub(crate) fn ready_path(&self) -> PathBuf {
        // Drop `..` lexically, as `prepare` did when creating the
        // directory. Following `..` through a symlink would name a
        // different tree.
        let base = normalize_display(&self.display);
        match &self.worktree {
            Some(worktree) => base.join(worktree),
            None => base,
        }
    }

    /// Keep the directory. Called after setup succeeds.
    pub(crate) fn disarm(&mut self) {
        self.armed = false;
    }

    /// Disarm cleanup and, on success, print the worktree path.
    pub(crate) fn finish(
        mut self,
        quiet: bool,
        result: Result<(), Error>,
    ) -> Result<(), Error> {
        match result {
            Ok(()) => {
                let ready = self.ready_path();
                self.disarm();
                if !quiet {
                    write_ready_line(&mut io::stdout(), &ready)?;
                }
                Ok(())
            }
            Err(err) if err.broken_pipe() => {
                // Git died printing. Leave the directory it created.
                self.disarm();
                Err(err)
            }
            Err(err) => Err(err),
        }
    }
}

/// Git's messages use `/`, including on Windows.
fn path_for_message(path: &Path) -> String {
    let text = path.display().to_string();
    #[cfg(windows)]
    let text = text.replace('\\', "/");
    text
}

fn write_ready_line<W>(out: &mut W, path: &Path) -> Result<(), Error>
where
    W: Write,
{
    match writeln!(out, "Worktree ready at '{}'.", path_for_message(path)) {
        Ok(()) => Ok(()),
        // The reader went away. The worktree is already in place.
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(Error::io("Failed to write to stdout", err)),
    }
}

impl Drop for Destination {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Some(tree) = &self.created_tree {
            remove_created_directory(tree);
            return;
        }
        let _ = fs::remove_dir_all(self.absolute.join(".bare"));
        let _ = fs::remove_file(self.absolute.join(".git"));
        if let Some(worktree) = self.worktree.as_deref() {
            remove_worktree(&self.absolute, worktree);
        }
    }
}

/// The highest path component that does not exist yet.
///
/// For `a/b/c` when only `a` exists, this is `a/b`. A symlink counts as
/// existing, including a dangling one, so failure cleanup does not unlink it.
fn highest_created_ancestor(path: &Path) -> PathBuf {
    let mut top = path.to_path_buf();
    let mut current = path;
    while let Some(parent) = current.parent() {
        if parent.as_os_str().is_empty() || parent == Path::new(".") {
            break;
        }
        if fs::symlink_metadata(parent).is_ok() {
            break;
        }
        top = parent.to_path_buf();
        current = parent;
    }
    top
}

/// Drop `.` and `..` without making the path absolute or touching the
/// filesystem.
fn normalize_display(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::ParentDir) | None => out.push(".."),
                Some(
                    Component::RootDir
                    | Component::Prefix(_)
                    | Component::CurDir,
                ) => {
                    out.pop();
                }
            },
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// Absolutize `path`, then drop `.` and `..` without touching the filesystem.
fn normalize_lexical(path: &Path) -> Result<PathBuf, Error> {
    Ok(normalize_display(&resolve_absolute(path)?))
}

/// Remove a directory this command created. A symlink is left in place.
fn remove_created_directory(path: &Path) {
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
        let _ = fs::remove_dir_all(path);
    }
}

fn not_empty(path: &Path) -> Error {
    Error::fatal(format!(
        "Destination path '{}' already exists and is not an empty directory.",
        path.display()
    ))
}

fn inspect(path: &Path, err: io::Error) -> Error {
    Error::fatal(format!(
        "Failed to inspect directory '{}': {err}",
        path.display()
    ))
}

fn empty_dir(
    path: &Path,
    meta: &fs::Metadata,
    display: &Path,
) -> Result<bool, Error> {
    let is_dir = if meta.file_type().is_symlink() {
        // `git init` follows a symlink. A missing target is refused and left
        // in place.
        match fs::metadata(path) {
            Ok(target) => target.is_dir(),
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => return Err(inspect(display, err)),
        }
    } else {
        meta.is_dir()
    };
    if is_dir { is_empty(path) } else { Ok(false) }
}

fn is_empty(path: &Path) -> Result<bool, Error> {
    let mut entries = fs::read_dir(path).map_err(|err| {
        Error::fatal(format!(
            "Failed to read directory '{}': {err}",
            path.display()
        ))
    })?;
    Ok(entries.next().is_none())
}

fn resolve_absolute(path: &Path) -> Result<PathBuf, Error> {
    absolute(path).map_err(|err| {
        Error::fatal(format!(
            "Failed to resolve directory '{}': {err}",
            path.display()
        ))
    })
}

fn remove_worktree(root: &Path, relative: &std::ffi::OsStr) {
    if validate_worktree_path(relative).is_err() {
        return;
    }
    let full = root.join(relative);
    let _ = fs::remove_dir_all(&full);
    let mut current = full.parent().map(Path::to_path_buf);
    while let Some(dir) = current {
        if dir == root {
            break;
        }
        if fs::remove_dir(&dir).is_err() {
            break;
        }
        current = dir.parent().map(Path::to_path_buf);
    }
}

/// Refuse a worktree path that would escape the project root or overwrite
/// `.bare`.
pub(crate) fn validate_worktree_path(
    path: impl AsRef<std::ffi::OsStr>,
) -> Result<(), Error> {
    let path = path.as_ref();
    let shown = path.to_string_lossy();
    if path.is_empty() {
        return Err(Error::fatal(
            "Refusing to place the worktree at an empty path.",
        ));
    }
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        return Err(Error::fatal(format!(
            "Refusing to place the worktree at '{shown}'."
        )));
    }
    let mut saw_normal = false;
    for component in candidate.components() {
        match component {
            Component::Normal(name) => {
                saw_normal = true;
                if name == ".git" || name == ".bare" {
                    return Err(Error::fatal(format!(
                        "Refusing to place the worktree at '{shown}'."
                    )));
                }
            }
            Component::CurDir => {}
            Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(Error::fatal(format!(
                    "Refusing to place the worktree at '{shown}'."
                )));
            }
        }
    }
    if !saw_normal {
        return Err(Error::fatal(format!(
            "Refusing to place the worktree at '{shown}'."
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{self, Write};
    use std::path::Path;

    use tempfile::TempDir;

    use super::{
        Destination, highest_created_ancestor, normalize_lexical,
        validate_worktree_path, write_ready_line,
    };

    fn refused(path: &Path) -> String {
        match Destination::prepare(path) {
            Ok(_) => panic!("expected {} to be refused", path.display()),
            Err(err) => err.to_string(),
        }
    }

    struct FailWrite(io::ErrorKind);

    impl Write for FailWrite {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(self.0, "fail"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn highest_created_ancestor_is_the_first_missing_directory() {
        let scratch = TempDir::new().unwrap();
        assert_eq!(
            highest_created_ancestor(&scratch.path().join("a/b/c")),
            scratch.path().join("a")
        );
    }

    #[test]
    fn highest_created_ancestor_is_the_leaf_when_its_parent_exists() {
        let scratch = TempDir::new().unwrap();
        fs::create_dir_all(scratch.path().join("a/b")).unwrap();
        assert_eq!(
            highest_created_ancestor(&scratch.path().join("a/b/c")),
            scratch.path().join("a/b/c")
        );
    }

    #[test]
    fn highest_created_ancestor_stops_above_an_existing_directory() {
        let scratch = TempDir::new().unwrap();
        fs::create_dir(scratch.path().join("a")).unwrap();
        assert_eq!(
            highest_created_ancestor(&scratch.path().join("a/b/c")),
            scratch.path().join("a/b")
        );
    }

    #[test]
    fn normalize_lexical_drops_dot_and_dotdot() {
        let scratch = TempDir::new().unwrap();
        let nested =
            scratch.path().join("outer/inner/missing/../../important");
        assert_eq!(
            normalize_lexical(&nested).unwrap(),
            scratch.path().join("outer/important")
        );
        assert_eq!(
            normalize_lexical(&scratch.path().join("a/./b")).unwrap(),
            scratch.path().join("a/b")
        );
    }

    #[test]
    fn prepare_cleanup_removes_the_normalized_directory() {
        let scratch = TempDir::new().unwrap();
        let inner = scratch.path().join("outer/inner");
        fs::create_dir_all(&inner).unwrap();
        let requested = inner.join("doesnotexist/../../created_outside");
        let dest = Destination::prepare(&requested).unwrap();
        let created = scratch.path().join("outer/created_outside");
        assert!(created.is_dir());
        assert!(!inner.join("doesnotexist").exists());
        drop(dest);
        assert!(!created.exists());
    }

    #[test]
    fn prepare_refuses_a_dotdot_path_into_a_non_empty_directory() {
        let scratch = TempDir::new().unwrap();
        let inner = scratch.path().join("outer/inner");
        fs::create_dir_all(&inner).unwrap();
        let important = scratch.path().join("outer/important");
        fs::create_dir(&important).unwrap();
        fs::write(important.join("keep.txt"), "keep\n").unwrap();

        let err = refused(&inner.join("missing/../../important"));
        assert!(err.contains("not an empty directory"), "{err}");
        assert!(!inner.join("missing").exists());
        assert_eq!(
            fs::read_to_string(important.join("keep.txt")).unwrap(),
            "keep\n"
        );
        assert!(!important.join(".bare").exists());
    }

    #[test]
    fn ready_line_ignores_a_closed_pipe() {
        let err = write_ready_line(
            &mut FailWrite(io::ErrorKind::BrokenPipe),
            Path::new("proj/main"),
        );
        assert!(err.is_ok());
    }

    #[test]
    fn ready_line_quotes_the_worktree_path() {
        let mut buf = Vec::new();
        write_ready_line(&mut buf, &Path::new("proj").join("main")).unwrap();
        let text = String::from_utf8(buf).unwrap();
        assert_eq!(text, "Worktree ready at 'proj/main'.\n");
    }

    #[test]
    fn ready_line_reports_other_write_errors() {
        let err = write_ready_line(
            &mut FailWrite(io::ErrorKind::PermissionDenied),
            Path::new("proj/main"),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("Failed to write to stdout"),
            "{err}"
        );
    }

    #[test]
    fn validate_worktree_path_accepts_a_branch_name() {
        for path in ["main", "feature/topic", "--force", "topic/."] {
            assert!(validate_worktree_path(path).is_ok(), "{path}");
        }
    }

    #[test]
    fn validate_worktree_path_rejects_paths_outside_the_project() {
        for path in [
            "",
            "/tmp/worktree",
            "..",
            "topic/../other",
            ".",
            ".git",
            ".bare",
            "repo/.git",
            "repo/.bare/other",
        ] {
            let err = validate_worktree_path(path).unwrap_err();
            assert!(err.to_string().contains("Refusing"), "{path}: {err}");
        }
    }

    #[cfg(unix)]
    mod unix {
        use std::fs;
        use std::os::unix::fs::symlink;

        use tempfile::TempDir;

        use super::super::{Destination, highest_created_ancestor};
        use super::refused;

        #[test]
        fn highest_created_ancestor_stops_at_a_dangling_symlink() {
            let scratch = TempDir::new().unwrap();
            let link = scratch.path().join("parentlink");
            symlink("missing-target", &link).unwrap();
            assert_eq!(
                highest_created_ancestor(&link.join("child")),
                link.join("child")
            );
        }

        #[test]
        fn prepare_leaves_a_dangling_symlink_in_place() {
            let scratch = TempDir::new().unwrap();
            let link = scratch.path().join("dang");
            symlink("missing-target", &link).unwrap();
            let err = refused(&link);
            assert!(err.contains("not an empty directory"), "{err}");
            assert!(
                fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );

            let parent = scratch.path().join("parentlink");
            symlink("missing-target", &parent).unwrap();
            let err = refused(&parent.join("child"));
            assert!(err.contains("Failed to create"), "{err}");
            assert!(
                fs::symlink_metadata(&parent)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
        }

        #[test]
        fn prepare_refuses_a_symlink_to_a_file() {
            let scratch = TempDir::new().unwrap();
            let file = scratch.path().join("file.txt");
            fs::write(&file, "keep\n").unwrap();
            let link = scratch.path().join("link");
            symlink(&file, &link).unwrap();

            let err = refused(&link);
            assert!(err.contains("not an empty directory"), "{err}");
            assert!(
                fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), "keep\n");
        }

        #[test]
        fn prepare_refuses_a_symlink_to_a_non_empty_directory() {
            let scratch = TempDir::new().unwrap();
            let target = scratch.path().join("target");
            fs::create_dir(&target).unwrap();
            fs::write(target.join("keep.txt"), "keep\n").unwrap();
            let link = scratch.path().join("link");
            symlink(&target, &link).unwrap();

            let err = refused(&link);
            assert!(err.contains("not an empty directory"), "{err}");
            assert!(
                fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(
                fs::read_to_string(target.join("keep.txt")).unwrap(),
                "keep\n"
            );
        }

        #[test]
        fn prepare_uses_a_symlink_to_an_empty_directory() {
            let scratch = TempDir::new().unwrap();
            let target = scratch.path().join("target");
            fs::create_dir(&target).unwrap();
            let link = scratch.path().join("link");
            symlink(&target, &link).unwrap();

            let mut dest = Destination::prepare(&link).unwrap();
            assert!(
                fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            fs::create_dir(link.join(".bare")).unwrap();
            fs::write(link.join(".git"), "gitdir: ./.bare\n").unwrap();
            dest.set_worktree("main");
            fs::create_dir(link.join("main")).unwrap();
            drop(dest);

            assert!(
                fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert!(target.is_dir());
            assert!(!target.join(".bare").exists());
            assert!(!target.join(".git").exists());
            assert!(!target.join("main").exists());
        }
    }
}
