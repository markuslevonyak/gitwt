//! `gitwt clone`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::cli::CloneArgs;
use crate::dest::{Destination, validate_worktree_path};
use crate::error::Error;
use crate::git::{self, inherit};
use crate::layout::{self, Head};
use crate::name;

pub(crate) fn clone(args: CloneArgs) -> Result<(), Error> {
    git::ensure_supported()?;
    reject_incompatible(&args)?;

    let guessed;
    let display = match &args.directory {
        Some(directory) => directory.as_path(),
        None => {
            guessed = PathBuf::from(name::destination_name(
                args.repository.as_os_str(),
            )?);
            guessed.as_path()
        }
    };
    let mut dest = Destination::prepare(display)?;
    let result = clone_into(&args, &mut dest);
    dest.finish(args.quiet, result)
}

fn reject_incompatible(args: &CloneArgs) -> Result<(), Error> {
    if args.bare {
        return Err(Error::fatal(
            "'gitwt clone' always creates a bare repository plus \
             worktrees. '--bare' is not supported.",
        ));
    }
    if args.mirror {
        return Err(Error::fatal(
            "'--mirror' is not supported. 'gitwt' stores a normal \
             fetch refspec.",
        ));
    }
    if args.separate_git_dir.is_some() {
        return Err(Error::fatal(
            "'--separate-git-dir' is not supported. The Git \
             directory is '.bare'.",
        ));
    }
    Ok(())
}

fn clone_into(args: &CloneArgs, dest: &mut Destination) -> Result<(), Error> {
    bare_clone(args, dest)?;
    layout::write_gitfile(&dest.absolute)?;
    layout::enable_reflogs(&dest.absolute)?;

    let head = layout::read_head(&dest.absolute)?;
    let remote = layout::remote_name(&dest.absolute, args.origin.as_deref())?;
    layout::rewrite_heads_as_remote_tracking(&dest.absolute, &remote)?;

    checkout(args, dest, &remote, &head)
}

fn bare_clone(args: &CloneArgs, dest: &Destination) -> Result<(), Error> {
    let mut git_args = vec![OsString::from("clone"), OsString::from("--bare")];
    if args.quiet {
        git_args.push("-q".into());
    }
    for _ in 0..args.verbose {
        git_args.push("-v".into());
    }
    if args.progress {
        git_args.push("--progress".into());
    }
    if let Some(origin) = &args.origin {
        git_args.push("-o".into());
        git_args.push(origin.clone());
    }
    for config in &args.config {
        git_args.push("-c".into());
        git_args.push(config.clone());
    }
    git_args.push("--".into());
    git_args.push(args.repository.clone());
    git_args.push(dest.absolute.join(".bare").into());
    inherit(git_args)
}

fn checkout(
    args: &CloneArgs,
    dest: &mut Destination,
    remote: &OsStr,
    head: &Head,
) -> Result<(), Error> {
    // The bare clone leaves HEAD on the remote default. Record that before
    // checking out another branch or tag. Read commits first: `symbolic-ref`
    // replaces `refs/remotes/<remote>/HEAD`, which may be the default branch
    // or another branch of that name.
    let (default_tip, head_branch_tip) = if let Head::Branch(branch) = head {
        let remote_ref = layout::remote_ref(remote, branch);
        if !layout::ref_exists(&dest.absolute, &remote_ref)? {
            return Err(Error::fatal(format!(
                "Remote branch '{}' not found in upstream '{}'.",
                branch.to_string_lossy(),
                remote.to_string_lossy()
            )));
        }
        let tip = layout::commit_id(&dest.absolute, &remote_ref)?;
        let head_branch_tip = if branch == "HEAD" {
            Some(tip.clone())
        } else {
            let head_ref = layout::remote_ref(remote, "HEAD");
            if layout::ref_exists(&dest.absolute, &head_ref)? {
                Some(layout::commit_id(&dest.absolute, &head_ref)?)
            } else {
                None
            }
        };
        layout::set_remote_head(&dest.absolute, remote, branch)?;
        (Some(tip), head_branch_tip)
    } else {
        (None, None)
    };

    if let Some(name) = &args.branch {
        validate_worktree_path(name)?;
        dest.set_worktree(name.clone());
        return checkout_named(
            &dest.absolute,
            remote,
            name,
            head_branch_tip.as_deref(),
            args.quiet,
        );
    }

    match head {
        Head::Branch(branch) => {
            let Some(tip) = default_tip.as_deref() else {
                return Err(Error::fatal(
                    "Could not read the default branch.",
                ));
            };
            validate_worktree_path(branch)?;
            dest.set_worktree(branch.clone());
            layout::add_tracking_worktree(
                &dest.absolute,
                branch,
                remote,
                tip,
                args.quiet,
            )
        }
        Head::Unborn(branch) => {
            validate_worktree_path(branch)?;
            dest.set_worktree(branch.clone());
            layout::add_orphan_worktree(&dest.absolute, branch)?;
            layout::configure_upstream(&dest.absolute, branch, remote)
        }
        Head::Detached(oid) => {
            let path = layout::short_oid(&dest.absolute, oid)?;
            validate_worktree_path(&path)?;
            dest.set_worktree(path.clone());
            layout::add_detached_worktree(
                &dest.absolute,
                &path,
                oid,
                args.quiet,
            )
        }
    }
}

fn checkout_named(
    root: &Path,
    remote: &OsStr,
    name: &OsStr,
    head_branch_tip: Option<&str>,
    quiet: bool,
) -> Result<(), Error> {
    // A saved tip is `refs/heads/HEAD`, read before `symbolic-ref` replaced
    // that path. Without one, the path is only the remote-HEAD symref, and a
    // tag named `HEAD` is still a tag.
    if name == "HEAD" {
        if let Some(tip) = head_branch_tip {
            return layout::add_tracking_worktree(
                root, name, remote, tip, quiet,
            );
        }
    } else {
        let remote_ref = layout::remote_ref(remote, name);
        if layout::ref_exists(root, &remote_ref)? {
            let tip = layout::commit_id(root, &remote_ref)?;
            return layout::add_tracking_worktree(
                root, name, remote, &tip, quiet,
            );
        }
    }
    let tag = layout::join_ref("refs/tags/", name);
    if layout::ref_exists(root, &tag)? {
        // Peel `refs/tags/HEAD`, not the repository HEAD.
        return layout::add_detached_worktree(root, name, &tag, quiet);
    }
    Err(Error::fatal(format!(
        "Remote branch '{}' not found in upstream '{}'.",
        name.to_string_lossy(),
        remote.to_string_lossy()
    )))
}
