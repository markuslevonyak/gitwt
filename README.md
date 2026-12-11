# gitwt

`gitwt` initializes or clones a Git repository into the bare + worktrees
layout. After setup, create and remove worktrees with ordinary `git worktree`
commands.

```
my-project/
├── .bare/          # bare repository (the Git database)
├── .git            # gitdir: ./.bare
└── master/         # first worktree (the default branch)
```

Requires Git 2.42 or newer.

## Installation

```sh
cargo install gitwt
```

From a checkout, run `just install`.

## Commands

```
gitwt init [directory]
gitwt clone <repository> [directory]
```

`gitwt init` follows `init.defaultBranch`, then Git's compiled default.
`gitwt clone` names the directory the way `git clone` does when the directory
is omitted. The directory is created if it is missing, and an existing
directory must be empty.

```sh
gitwt init my-project
cd my-project/master

gitwt clone git@github.com:user/repo.git
cd repo/main
```

The first worktree's path is the branch name, or the tag name when checkout is
detached at a tag. A slash in that name is a directory separator. A detached
commit that is not a branch or tag is checked out in a directory named with the
abbreviated commit ID.

### `gitwt init`

```
gitwt init [-q | --quiet]
           [-b <branch> | --initial-branch=<branch>]
           [<directory>]
```

### `gitwt clone`

```
gitwt clone [-q | --quiet] [-v | --verbose] [--progress]
            [-o <name> | --origin=<name>] [-b <branch> | --branch=<branch>]
            [-c <key=value> | --config=<key=value>]
            <repository> [<directory>]
```

The result matches a normal `git clone` ref layout: one local branch with its
upstream set, other heads under `refs/remotes/<origin>/`, tags, and
`origin/HEAD` when Git can determine it. An empty repository still produces the
layout, with an unborn branch. `--bare`, `--mirror`, and `--separate-git-dir`
are rejected. Other `git clone` options are not accepted yet.

## Development

[Rust](https://www.rust-lang.org/) (edition 2024) and
[just](https://github.com/casey/just) are required.

```sh
just build
just lint
just test
just check
```
