//! `gitwt init`.

use std::ffi::OsString;
use std::path::Path;

use crate::cli::InitArgs;
use crate::dest::{Destination, validate_worktree_path};
use crate::error::Error;
use crate::git;
use crate::layout::{self, Head};

pub(crate) fn init(args: InitArgs) -> Result<(), Error> {
    git::ensure_supported()?;
    reject_incompatible(&args)?;

    let display = args.directory.as_deref().unwrap_or(Path::new("."));
    let mut dest = Destination::prepare(display)?;
    let result = init_into(&args, &mut dest);
    dest.finish(args.quiet, result)
}

fn reject_incompatible(args: &InitArgs) -> Result<(), Error> {
    if args.bare {
        return Err(Error::fatal(
            "'gitwt init' always creates a bare repository plus \
             worktrees. '--bare' is not supported.",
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

fn init_into(args: &InitArgs, dest: &mut Destination) -> Result<(), Error> {
    let bare = dest.absolute.join(".bare");
    let mut git_args: Vec<OsString> = vec!["init".into(), "--bare".into()];
    if args.quiet {
        git_args.push("-q".into());
    }
    if let Some(branch) = &args.branch {
        git_args.push("-b".into());
        git_args.push(branch.clone());
    }
    git_args.push("--".into());
    git_args.push(bare.as_os_str().into());
    git::inherit(git_args)?;

    layout::write_gitfile(&dest.absolute)?;
    layout::enable_reflogs(&dest.absolute)?;

    let Head::Unborn(branch) = layout::read_head(&dest.absolute)? else {
        return Err(Error::fatal(
            "'git init' did not create an unborn branch.",
        ));
    };
    validate_worktree_path(&branch)?;
    dest.set_worktree(branch.clone());
    layout::add_orphan_worktree(&dest.absolute, &branch)
}
