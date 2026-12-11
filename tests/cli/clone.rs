use std::fs;
use std::path::Path;
use std::process::Command;

use super::common::{
    Temp, abbrev_head, git, git_ok, gitwt, main_config, refs, scrub_git_env,
    source_repo, text,
};

fn assert_clone_b_head_matches_git(
    temp: &Temp,
    config: &Path,
    src: &Path,
    name: &str,
) {
    let git_side = temp.path().join(format!("git-{name}"));
    fs::create_dir_all(&git_side).unwrap();
    git_ok(
        &git_side,
        config,
        &["clone", "-q", "-b", "HEAD", src.to_str().unwrap(), "cloned"],
    );
    let git_root = git_side.join("cloned");
    let output = gitwt(
        temp.path(),
        config,
        &["clone", "-q", "-b", "HEAD", src.to_str().unwrap(), name],
    );
    assert!(output.status.success(), "{name}: {}", text(&output.stderr));
    let wt = temp.path().join(name).join("HEAD");
    assert_eq!(
        text(&git_ok(&wt, config, &["rev-parse", "HEAD"]).stdout),
        text(&git_ok(&git_root, config, &["rev-parse", "HEAD"]).stdout),
        "{name}"
    );
    assert_eq!(
        text(&git_ok(&wt, config, &["status", "-sb"]).stdout),
        text(&git_ok(&git_root, config, &["status", "-sb"]).stdout),
        "{name}"
    );
    assert_eq!(
        fs::read_to_string(wt.join("a.txt")).unwrap(),
        fs::read_to_string(git_root.join("a.txt")).unwrap(),
        "{name}"
    );
}

fn assert_same_clone_directory(
    temp: &Temp,
    config: &Path,
    repo: &str,
    directory: &str,
    absent: &str,
    label: &str,
) {
    let git_side = temp.path().join(format!("git-{label}"));
    fs::create_dir_all(&git_side).unwrap();
    git_ok(&git_side, config, &["clone", "-q", repo]);
    assert!(git_side.join(directory).is_dir(), "{label}");

    let wt_side = temp.path().join(format!("wt-{label}"));
    fs::create_dir_all(&wt_side).unwrap();
    let output = gitwt(&wt_side, config, &["clone", "-q", repo]);
    assert!(output.status.success(), "{label}: {}", text(&output.stderr));
    assert!(wt_side.join(directory).join("main").is_dir(), "{label}");
    assert!(!wt_side.join(absent).exists(), "{label}");
}

fn assert_worktree_survives_move(
    temp: &Temp,
    config: &Path,
    name: &str,
    worktree: &str,
) {
    let root = temp.path().join(name);
    let gitfile =
        fs::read_to_string(root.join(worktree).join(".git")).unwrap();
    let rest = gitfile.trim_start().strip_prefix("gitdir: ").unwrap_or("");
    assert!(rest.contains('/'), "{name}: {gitfile}");
    assert!(!rest.starts_with('/'), "{name}: {gitfile}");
    assert!(!gitfile.contains('\\'), "{name}: {gitfile}");
    let moved = temp.path().join(format!("{name}-moved"));
    fs::rename(&root, &moved).unwrap();
    let status = git(&moved.join(worktree), config, &["status", "-sb"]);
    assert!(status.status.success(), "{name}: {}", text(&status.stderr));
}

#[test]
fn clone_accepts_an_empty_existing_directory() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    let dest = temp.path().join("empty-dest");
    fs::create_dir_all(&dest).unwrap();
    let output = gitwt(
        temp.path(),
        &config,
        &["clone", "-q", src.to_str().unwrap(), "empty-dest"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(dest.join("main").is_dir());
    assert!(dest.join(".bare").is_dir());
}

#[test]
fn clone_branch_head_follows_git_clone() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);

    let missing = gitwt(
        temp.path(),
        &config,
        &[
            "clone",
            "-q",
            "-b",
            "HEAD",
            src.to_str().unwrap(),
            "missing",
        ],
    );
    assert_eq!(
        missing.status.code(),
        Some(i32::from(gitwt::FATAL_EXIT_CODE)),
        "{}",
        text(&missing.stderr)
    );
    assert!(
        text(&missing.stderr).contains("Remote branch 'HEAD' not found"),
        "{}",
        text(&missing.stderr)
    );
    assert!(!temp.path().join("missing").exists());

    let old = text(&git_ok(&src, &config, &["rev-parse", "HEAD"]).stdout);
    fs::write(src.join("a.txt"), "new\n").unwrap();
    git_ok(&src, &config, &["add", "a.txt"]);
    git_ok(&src, &config, &["commit", "-q", "-m", "second"]);
    git_ok(&src, &config, &["update-ref", "refs/tags/HEAD", old.trim()]);

    let git_side = temp.path().join("git-side");
    fs::create_dir_all(&git_side).unwrap();
    git_ok(
        &git_side,
        &config,
        &["clone", "-q", "-b", "HEAD", src.to_str().unwrap(), "cloned"],
    );
    let git_root = git_side.join("cloned");
    assert_eq!(
        text(&git_ok(&git_root, &config, &["rev-parse", "HEAD"]).stdout)
            .trim(),
        old.trim()
    );

    let output = gitwt(
        temp.path(),
        &config,
        &["clone", "-q", "-b", "HEAD", src.to_str().unwrap(), "wt"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let root = temp.path().join("wt");
    let wt = root.join("HEAD");
    assert!(wt.is_dir());
    let status = text(&git_ok(&wt, &config, &["status", "-sb"]).stdout);
    assert!(status.contains("HEAD (no branch)"), "{status}");
    assert_eq!(
        text(&git_ok(&root, &config, &["rev-parse", "HEAD"]).stdout).trim(),
        old.trim()
    );
    assert!(!root.join(".bare/refs/heads/HEAD").exists());
    assert_eq!(fs::read_to_string(wt.join("a.txt")).unwrap(), "hello\n");
    assert_eq!(
        fs::read_to_string(root.join(".bare/refs/remotes/origin/HEAD"))
            .unwrap(),
        "ref: refs/remotes/origin/main\n"
    );
}

#[test]
fn clone_branch_of_a_bundle_keeps_the_remote_head() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    let bundle = temp.path().join("b.bundle");
    git_ok(
        &src,
        &config,
        &["bundle", "create", bundle.to_str().unwrap(), "--all"],
    );
    let output = gitwt(
        temp.path(),
        &config,
        &[
            "clone",
            "-q",
            "-b",
            "feature/topic",
            bundle.to_str().unwrap(),
            "wt",
        ],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let root = temp.path().join("wt");
    assert!(root.join("feature/topic").is_dir());
    assert_eq!(
        fs::read_to_string(root.join(".bare/refs/remotes/origin/HEAD"))
            .unwrap(),
        "ref: refs/remotes/origin/main\n"
    );
}

#[test]
fn clone_branch_path_follows_git_worktree_add() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    let output = gitwt(
        temp.path(),
        &config,
        &["clone", "-b", "feature/topic", src.to_str().unwrap(), "wt"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(
        text(&output.stdout)
            .contains("Worktree ready at 'wt/feature/topic'.\n")
    );
    let root = temp.path().join("wt");
    let worktree = root.join("feature/topic");
    assert!(worktree.is_dir());
    assert!(root.join(".bare/worktrees/topic").is_dir());
    let status = text(&git_ok(&worktree, &config, &["status", "-sb"]).stdout);
    assert!(
        status.starts_with("## feature/topic...origin/feature/topic"),
        "{status}"
    );
    assert_eq!(
        fs::read_to_string(root.join(".bare/refs/remotes/origin/HEAD"))
            .unwrap(),
        "ref: refs/remotes/origin/main\n"
    );
    let branches = text(
        &git_ok(&worktree, &config, &["branch", "--format=%(refname)"]).stdout,
    );
    assert_eq!(branches.trim(), "refs/heads/feature/topic");
    assert_eq!(abbrev_head(&root, &config), "feature/topic");
    git_ok(&root, &config, &["log", "-1", "--oneline"]);
    let listed = text(&git_ok(&root, &config, &["worktree", "list"]).stdout);
    assert_eq!(listed.matches("[feature/topic]").count(), 1, "{listed}");
    assert!(listed.contains("(bare)"), "{listed}");
}

#[test]
fn clone_checks_out_a_branch_named_head() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = temp.path().join("src");
    fs::create_dir_all(&src).unwrap();
    git_ok(&src, &config, &["init", "-q", "-b", "main"]);
    fs::write(src.join("a.txt"), "main\n").unwrap();
    git_ok(&src, &config, &["add", "a.txt"]);
    git_ok(&src, &config, &["commit", "-q", "-m", "main"]);
    git_ok(&src, &config, &["update-ref", "refs/heads/HEAD", "HEAD"]);
    git_ok(&src, &config, &["symbolic-ref", "HEAD", "refs/heads/HEAD"]);
    fs::write(src.join("a.txt"), "other\n").unwrap();
    git_ok(&src, &config, &["add", "a.txt"]);
    git_ok(&src, &config, &["commit", "-q", "-m", "other"]);
    git_ok(&src, &config, &["symbolic-ref", "HEAD", "refs/heads/main"]);

    assert_clone_b_head_matches_git(&temp, &config, &src, "wt");

    let main_tip =
        text(&git_ok(&src, &config, &["rev-parse", "refs/heads/main"]).stdout);
    git_ok(
        &src,
        &config,
        &["update-ref", "refs/tags/HEAD", main_tip.trim()],
    );
    assert_clone_b_head_matches_git(&temp, &config, &src, "wt-tag");

    let def = temp.path().join("def");
    fs::create_dir_all(&def).unwrap();
    git_ok(&def, &config, &["init", "-q", "-b", "HEAD"]);
    fs::write(def.join("a.txt"), "hello\n").unwrap();
    git_ok(&def, &config, &["add", "a.txt"]);
    git_ok(&def, &config, &["commit", "-q", "-m", "init"]);
    assert_clone_b_head_matches_git(&temp, &config, &def, "wt-default");
}

#[test]
fn clone_checks_out_a_default_branch_named_head() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = temp.path().join("src");
    fs::create_dir_all(&src).unwrap();
    git_ok(&src, &config, &["init", "-q", "-b", "HEAD"]);
    fs::write(src.join("a.txt"), "hello\n").unwrap();
    git_ok(&src, &config, &["add", "a.txt"]);
    git_ok(&src, &config, &["commit", "-q", "-m", "init"]);
    let tip = text(&git_ok(&src, &config, &["rev-parse", "HEAD"]).stdout);

    let output = gitwt(
        temp.path(),
        &config,
        &["clone", "-q", src.to_str().unwrap(), "wt"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let root = temp.path().join("wt");
    let wt = root.join("HEAD");
    assert_eq!(fs::read_to_string(wt.join("a.txt")).unwrap(), "hello\n");
    assert_eq!(
        text(
            &git_ok(
                &root.join(".bare"),
                &config,
                &["rev-parse", "refs/heads/HEAD"]
            )
            .stdout
        )
        .trim(),
        tip.trim()
    );
    assert_eq!(
        fs::read_to_string(root.join(".bare/refs/remotes/origin/HEAD"))
            .unwrap(),
        "ref: refs/remotes/origin/HEAD\n"
    );
    let status = text(&git_ok(&wt, &config, &["status", "-sb"]).stdout);
    assert!(status.contains("HEAD...origin"), "{status}");
}

#[test]
fn clone_detaches_at_a_tag_and_at_a_detached_head() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);

    let tagged = gitwt(
        temp.path(),
        &config,
        &["clone", "-q", "-b", "v1.0", src.to_str().unwrap(), "tagged"],
    );
    assert!(tagged.status.success(), "{}", text(&tagged.stderr));
    assert!(tagged.stdout.is_empty(), "{}", text(&tagged.stdout));
    let tagged_root = temp.path().join("tagged");
    let tagged_wt = tagged_root.join("v1.0");
    let status = text(&git_ok(&tagged_wt, &config, &["status", "-sb"]).stdout);
    assert!(status.contains("HEAD (no branch)"), "{status}");
    assert_eq!(
        fs::read_to_string(tagged_root.join(".bare/refs/remotes/origin/HEAD"))
            .unwrap(),
        "ref: refs/remotes/origin/main\n"
    );
    assert_eq!(abbrev_head(&tagged_root, &config), "HEAD");
    assert_eq!(
        text(&git_ok(&tagged_root, &config, &["rev-parse", "HEAD"]).stdout)
            .trim(),
        text(&git_ok(&src, &config, &["rev-parse", "v1.0^{commit}"]).stdout)
            .trim()
    );

    git_ok(&src, &config, &["checkout", "-q", "--detach", "HEAD"]);
    fs::write(src.join("b.txt"), "detached\n").unwrap();
    git_ok(&src, &config, &["add", "b.txt"]);
    git_ok(&src, &config, &["commit", "-q", "-m", "detach"]);
    let output = gitwt(
        temp.path(),
        &config,
        &["clone", "-q", src.to_str().unwrap(), "det"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let det_root = temp.path().join("det");
    let mut worktrees = Vec::new();
    for entry in fs::read_dir(&det_root).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name != ".bare" && name != ".git" {
            worktrees.push(name);
        }
    }
    assert_eq!(worktrees.len(), 1, "{worktrees:?}");
    let det = det_root.join(&worktrees[0]);
    let status = text(&git_ok(&det, &config, &["status", "-sb"]).stdout);
    assert!(status.contains("HEAD (no branch)"), "{status}");
    assert!(
        !temp
            .path()
            .join("det/.bare/refs/remotes/origin/HEAD")
            .exists()
    );
    assert_eq!(abbrev_head(&det_root, &config), "HEAD");
    git_ok(&det_root, &config, &["rev-parse", "--verify", "HEAD"]);
}

#[test]
fn clone_detaches_at_a_tag_whose_name_is_an_option() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    git_ok(&src, &config, &["update-ref", "refs/tags/--force", "HEAD"]);
    let output = gitwt(
        temp.path(),
        &config,
        &[
            "clone",
            "-q",
            "-b",
            "--force",
            src.to_str().unwrap(),
            "tagged",
        ],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let root = temp.path().join("tagged");
    let wt = root.join("--force");
    assert!(wt.is_dir());
    let status = text(&git_ok(&wt, &config, &["status", "-sb"]).stdout);
    assert!(status.contains("HEAD (no branch)"), "{status}");
    assert_eq!(
        fs::read_to_string(root.join(".bare/refs/remotes/origin/HEAD"))
            .unwrap(),
        "ref: refs/remotes/origin/main\n"
    );
    assert_eq!(abbrev_head(&root, &config), "HEAD");
    assert_eq!(
        text(&git_ok(&root, &config, &["rev-parse", "HEAD"]).stdout).trim(),
        text(
            &git_ok(
                &src,
                &config,
                &["rev-parse", "refs/tags/--force^{commit}"]
            )
            .stdout
        )
        .trim()
    );
}

#[test]
fn clone_empty_repository_sets_unborn_upstream() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let empty = temp.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    git_ok(&empty, &config, &["init", "-q", "-b", "dev"]);
    let output = gitwt(
        temp.path(),
        &config,
        &["clone", empty.to_str().unwrap(), "wt"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("Worktree ready at 'wt/dev'.\n"));
    let worktree = temp.path().join("wt/dev");
    let status = text(&git_ok(&worktree, &config, &["status", "-sb"]).stdout);
    assert!(
        status.contains("No commits yet on dev...origin/dev"),
        "{status}"
    );
    assert_eq!(
        text(
            &git_ok(
                &worktree,
                &config,
                &["config", "--get", "branch.dev.remote"]
            )
            .stdout
        )
        .trim(),
        "origin"
    );
    assert_eq!(
        text(
            &git_ok(
                &worktree,
                &config,
                &["config", "--get", "branch.dev.merge"]
            )
            .stdout
        )
        .trim(),
        "refs/heads/dev"
    );
}

#[test]
fn clone_honors_branch_autosetuprebase() {
    let temp = Temp::new();
    let src = source_repo(&temp, &main_config(&temp));

    let always = temp.config(
        "[init]\n\tdefaultBranch = main\n\
         [branch]\n\tautoSetupRebase = always\n",
    );
    let output = gitwt(
        temp.path(),
        &always,
        &["clone", "-q", src.to_str().unwrap(), "always"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        text(
            &git_ok(
                &temp.path().join("always"),
                &always,
                &["config", "--get", "branch.main.rebase"]
            )
            .stdout
        )
        .trim(),
        "true"
    );

    let local = temp.config(
        "[init]\n\tdefaultBranch = main\n\
         [branch]\n\tautoSetupRebase = local\n",
    );
    let output = gitwt(
        temp.path(),
        &local,
        &["clone", "-q", src.to_str().unwrap(), "local"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let rebase = git(
        &temp.path().join("local"),
        &local,
        &["config", "--get", "branch.main.rebase"],
    );
    assert!(!rebase.status.success(), "{}", text(&rebase.stdout));
}

#[test]
fn clone_honors_origin_config_and_directory_guessing() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    let repo_git = temp.path().join("repo.git");
    git_ok(
        temp.path(),
        &config,
        &["clone", "-q", "--bare", src.to_str().unwrap(), "repo.git"],
    );
    // The bare repo.git is a valid clone source. Guess the directory name
    // `repo`.
    let output = gitwt(
        temp.path(),
        &config,
        &[
            "clone",
            "-q",
            "-o",
            "upstream",
            "-c",
            "user.name=Ada",
            repo_git.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let root = temp.path().join("repo");
    assert!(root.join("main").is_dir());
    assert_eq!(
        text(&git_ok(&root, &config, &["remote"]).stdout).trim(),
        "upstream"
    );
    let dashed = gitwt(
        temp.path(),
        &config,
        &[
            "clone",
            "-q",
            "-o",
            "--evil",
            src.to_str().unwrap(),
            "dashed",
        ],
    );
    assert!(dashed.status.success(), "{}", text(&dashed.stderr));
    assert_eq!(
        text(
            &git_ok(&temp.path().join("dashed"), &config, &["remote"]).stdout
        )
        .trim(),
        "--evil"
    );
    assert_eq!(
        text(
            &git_ok(&root, &config, &["config", "--get", "user.name"]).stdout
        )
        .trim(),
        "Ada"
    );
    assert_eq!(
        text(
            &git_ok(
                &root,
                &config,
                &["config", "--get", "remote.upstream.fetch"]
            )
            .stdout
        )
        .trim(),
        "+refs/heads/*:refs/remotes/upstream/*"
    );
}

#[test]
fn clone_ignores_a_decoy_directory_beside_a_bundle() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);

    let bundle = temp.path().join("notes.bundle");
    git_ok(
        &src,
        &config,
        &["bundle", "create", bundle.to_str().unwrap(), "--all"],
    );
    let decoy = temp.path().join("notes.bundle.git");
    fs::create_dir_all(&decoy).unwrap();
    fs::write(decoy.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    assert_same_clone_directory(
        &temp,
        &config,
        bundle.to_str().unwrap(),
        "notes",
        "notes.bundle",
        "decoy-head",
    );

    let weird = temp.path().join("weird.git");
    git_ok(
        &src,
        &config,
        &["bundle", "create", weird.to_str().unwrap(), "--all"],
    );
    fs::create_dir_all(temp.path().join("weird.git.git/.git")).unwrap();
    assert_same_clone_directory(
        &temp,
        &config,
        weird.to_str().unwrap(),
        "weird.git",
        "weird",
        "decoy-dotgit",
    );
}

#[test]
fn clone_ignores_an_ambient_git_dir() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    let victim = temp.path().join("victim");
    fs::create_dir_all(&victim).unwrap();
    git_ok(&victim, &config, &["init", "-q", "-b", "main"]);
    fs::write(victim.join("keep.txt"), "keep\n").unwrap();
    git_ok(&victim, &config, &["add", "keep.txt"]);
    git_ok(&victim, &config, &["commit", "-q", "-m", "keep"]);
    git_ok(&victim, &config, &["branch", "feature/local"]);

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gitwt"));
    cmd.args(["clone", "-q", src.to_str().unwrap(), "wt"])
        .current_dir(temp.path());
    scrub_git_env(&mut cmd, &config);
    cmd.env("GIT_DIR", victim.join(".git"));
    let output = cmd.output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(temp.path().join("wt/main").is_dir());

    let branches = text(
        &git_ok(&victim, &config, &["branch", "--format=%(refname)"]).stdout,
    );
    assert!(branches.contains("refs/heads/feature/local"), "{branches}");
    assert!(branches.contains("refs/heads/main"), "{branches}");
    let remotes = text(
        &git_ok(&victim, &config, &["for-each-ref", "refs/remotes"]).stdout,
    );
    assert!(remotes.is_empty(), "{remotes}");
}

#[test]
fn clone_ignores_an_eight_byte_gitdir_prefix() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    let bundle = temp.path().join("notes.bundle");
    git_ok(
        &src,
        &config,
        &["bundle", "create", bundle.to_str().unwrap(), "--all"],
    );

    fs::write(temp.path().join("notes.bundle.git"), b"gitdir: ").unwrap();
    assert_same_clone_directory(
        &temp,
        &config,
        bundle.to_str().unwrap(),
        "notes",
        "notes.bundle",
        "prefix-file",
    );
    fs::remove_file(temp.path().join("notes.bundle.git")).unwrap();

    let nested = temp.path().join("notes.bundle.git");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join(".git"), b"gitdir: ").unwrap();
    assert_same_clone_directory(
        &temp,
        &config,
        bundle.to_str().unwrap(),
        "notes",
        "notes.bundle",
        "prefix-dotgit",
    );
}

#[test]
fn clone_ignores_git_config_env() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    let diverted = temp.path().join("diverted");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gitwt"));
    cmd.args(["clone", "-q", src.to_str().unwrap(), "wt"])
        .current_dir(temp.path());
    scrub_git_env(&mut cmd, &config);
    cmd.env("GIT_CONFIG", &diverted);
    let output = cmd.output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(!diverted.exists(), "{}", text(&output.stderr));

    let root = temp.path().join("wt");
    assert_eq!(
        text(
            &git_ok(
                &root,
                &config,
                &["config", "--get", "remote.origin.fetch"]
            )
            .stdout
        )
        .trim(),
        "+refs/heads/*:refs/remotes/origin/*"
    );
    assert_eq!(
        text(
            &git_ok(
                &root,
                &config,
                &["config", "--get", "branch.main.remote"]
            )
            .stdout
        )
        .trim(),
        "origin"
    );
    assert_eq!(
        text(
            &git_ok(
                &root,
                &config,
                &["config", "--get", "core.logAllRefUpdates"]
            )
            .stdout
        )
        .trim(),
        "true"
    );
}

#[test]
fn clone_keeps_config_passed_with_c() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    let output = gitwt(
        temp.path(),
        &config,
        &[
            "clone",
            "-q",
            "-c",
            "core.logAllRefUpdates=false",
            "-c",
            "remote.origin.fetch=+refs/heads/*:refs/remotes/origin/up/*",
            "-c",
            "remote.aaa.url=https://example.invalid",
            src.to_str().unwrap(),
            "wt",
        ],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let root = temp.path().join("wt");
    assert_eq!(
        text(
            &git_ok(
                &root,
                &config,
                &["config", "--get", "core.logAllRefUpdates"]
            )
            .stdout
        )
        .trim(),
        "false"
    );
    let fetch = text(
        &git_ok(
            &root,
            &config,
            &["config", "--get-all", "remote.origin.fetch"],
        )
        .stdout,
    );
    assert!(
        fetch.contains("+refs/heads/*:refs/remotes/origin/up/*"),
        "{fetch}"
    );
    assert!(
        fetch.contains("+refs/heads/*:refs/remotes/origin/*"),
        "{fetch}"
    );
    assert_eq!(
        text(
            &git_ok(
                &root,
                &config,
                &["config", "--get", "branch.main.remote"]
            )
            .stdout
        )
        .trim(),
        "origin"
    );
    let heads = text(
        &git_ok(
            &root,
            &config,
            &["for-each-ref", "--format=%(refname)", "refs/remotes/origin"],
        )
        .stdout,
    );
    assert!(heads.contains("refs/remotes/origin/main"), "{heads}");
    assert!(!heads.contains("refs/remotes/aaa/"), "{heads}");
}

#[test]
fn clone_matches_a_normal_clone_ref_layout() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    git_ok(
        temp.path(),
        &config,
        &["clone", "-q", src.to_str().unwrap(), "normal"],
    );
    let output = gitwt(
        temp.path(),
        &config,
        &["clone", src.to_str().unwrap(), "wt"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("Worktree ready at 'wt/main'.\n"));

    let normal = temp.path().join("normal");
    let root = temp.path().join("wt");
    let worktree = root.join("main");
    assert_eq!(
        fs::read_to_string(root.join(".git")).unwrap(),
        "gitdir: ./.bare\n"
    );
    assert_eq!(refs(&worktree, &config), refs(&normal, &config));
    assert_eq!(
        text(&git_ok(&worktree, &config, &["status", "-sb"]).stdout),
        text(&git_ok(&normal, &config, &["status", "-sb"]).stdout)
    );
    assert_eq!(
        fs::read_to_string(worktree.join("a.txt")).unwrap(),
        "hello\n"
    );
    assert_eq!(
        text(
            &git_ok(&root, &config, &["rev-parse", "--is-bare-repository"])
                .stdout
        )
        .trim(),
        "true"
    );
    assert_eq!(
        text(
            &git_ok(
                &root,
                &config,
                &["config", "--get", "remote.origin.fetch"]
            )
            .stdout
        )
        .trim(),
        "+refs/heads/*:refs/remotes/origin/*"
    );
    let branches = text(
        &git_ok(&worktree, &config, &["branch", "--format=%(refname)"]).stdout,
    );
    assert_eq!(branches.trim(), "refs/heads/main");
    assert_eq!(abbrev_head(&root, &config), "main");

    let added = git_ok(
        &worktree,
        &config,
        &[
            "worktree",
            "add",
            "--track",
            "-b",
            "feature/topic",
            "../feature/topic",
            "origin/feature/topic",
        ],
    );
    assert!(added.status.success(), "{}", text(&added.stderr));
    assert!(root.join("feature/topic").is_dir());
    assert_eq!(
        text(
            &git_ok(
                &root.join("feature/topic"),
                &config,
                &["symbolic-ref", "--short", "HEAD"]
            )
            .stdout
        )
        .trim(),
        "feature/topic"
    );
}

#[test]
fn clone_names_a_bundle_the_way_git_clone_does() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    let bundle = temp.path().join("weird.git");
    git_ok(
        &src,
        &config,
        &["bundle", "create", bundle.to_str().unwrap(), "--all"],
    );

    let git_dest = temp.path().join("git-side");
    fs::create_dir_all(&git_dest).unwrap();
    git_ok(
        &git_dest,
        &config,
        &["clone", "-q", bundle.to_str().unwrap()],
    );
    assert!(git_dest.join("weird.git").is_dir());

    let wt_dest = temp.path().join("wt-side");
    fs::create_dir_all(&wt_dest).unwrap();
    let output = gitwt(
        &wt_dest,
        &config,
        &["clone", "-q", bundle.to_str().unwrap()],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(wt_dest.join("weird.git/main").is_dir());
    assert!(!wt_dest.join("weird").exists());
}

#[test]
fn clone_prefers_a_git_directory_over_a_bundle_file() {
    let temp = Temp::new();
    let config = main_config(&temp);

    let bundle_repo = temp.path().join("notes.bundle.git");
    fs::create_dir_all(&bundle_repo).unwrap();
    git_ok(&bundle_repo, &config, &["init", "-q", "-b", "main"]);
    fs::write(bundle_repo.join("a.txt"), "hello\n").unwrap();
    git_ok(&bundle_repo, &config, &["add", "a.txt"]);
    git_ok(&bundle_repo, &config, &["commit", "-q", "-m", "init"]);
    fs::write(temp.path().join("notes.bundle"), "not a bundle\n").unwrap();
    assert_same_clone_directory(
        &temp,
        &config,
        temp.path().join("notes.bundle").to_str().unwrap(),
        "notes.bundle",
        "notes",
        "bundle-file",
    );

    let git_repo = temp.path().join("weird.git.git");
    fs::create_dir_all(&git_repo).unwrap();
    git_ok(&git_repo, &config, &["init", "-q", "-b", "main"]);
    fs::write(git_repo.join("a.txt"), "hello\n").unwrap();
    git_ok(&git_repo, &config, &["add", "a.txt"]);
    git_ok(&git_repo, &config, &["commit", "-q", "-m", "init"]);
    let bundle = temp.path().join("weird.git");
    git_ok(
        &git_repo,
        &config,
        &["bundle", "create", bundle.to_str().unwrap(), "--all"],
    );
    assert_same_clone_directory(
        &temp,
        &config,
        bundle.to_str().unwrap(),
        "weird",
        "weird.git",
        "git-suffix",
    );
}

#[test]
fn clone_rejects_bad_targets_and_unsupported_options() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);

    let occupied = temp.path().join("occupied");
    fs::create_dir_all(&occupied).unwrap();
    fs::write(occupied.join("keep.txt"), "keep\n").unwrap();
    let output = gitwt(
        temp.path(),
        &config,
        &["clone", src.to_str().unwrap(), "occupied"],
    );
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("not an empty directory"));
    assert_eq!(
        fs::read_to_string(occupied.join("keep.txt")).unwrap(),
        "keep\n"
    );

    let missing = gitwt(
        temp.path(),
        &config,
        &[
            "clone",
            "-q",
            "-b",
            "nope",
            src.to_str().unwrap(),
            "missing",
        ],
    );
    assert!(!missing.status.success(), "{}", text(&missing.stderr));
    assert!(!temp.path().join("missing").exists());

    let mirror = gitwt(
        temp.path(),
        &config,
        &["clone", "--mirror", src.to_str().unwrap()],
    );
    assert_eq!(
        mirror.status.code(),
        Some(i32::from(gitwt::FATAL_EXIT_CODE))
    );
    assert!(text(&mirror.stderr).contains("'--mirror' is not supported"));

    let depth = gitwt(
        temp.path(),
        &config,
        &["clone", "--depth", "1", src.to_str().unwrap()],
    );
    assert_eq!(depth.status.code(), Some(129));

    let absent = gitwt(
        temp.path(),
        &config,
        &["clone", "/no/such/gitwt-repo", "gone"],
    );
    assert!(!absent.status.success());
    assert!(!temp.path().join("gone").exists());
}

#[test]
fn clone_writes_a_local_fetch_refspec_despite_a_global_one() {
    let temp = Temp::new();
    let config = temp.config(
        "[init]\n\tdefaultBranch = main\n\
         [remote \"origin\"]\n\
         \tfetch = +refs/heads/*:refs/remotes/origin/*\n",
    );
    let src = source_repo(&temp, &config);
    let output = gitwt(
        temp.path(),
        &config,
        &["clone", "-q", src.to_str().unwrap(), "wt"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let root = temp.path().join("wt");
    assert_eq!(
        text(
            &git_ok(
                &root,
                &config,
                &["config", "--local", "--get", "remote.origin.fetch"]
            )
            .stdout
        )
        .trim(),
        "+refs/heads/*:refs/remotes/origin/*"
    );

    fs::write(src.join("c.txt"), "more\n").unwrap();
    git_ok(&src, &config, &["add", "c.txt"]);
    git_ok(&src, &config, &["commit", "-q", "-m", "more"]);
    let empty = temp.path().join("empty.gitconfig");
    fs::write(
        &empty,
        "[user]\n\tname = Test\n\temail = test@example.com\n\
         [commit]\n\tgpgsign = false\n",
    )
    .unwrap();
    let fetched = git(&root, &empty, &["fetch", "origin"]);
    assert!(fetched.status.success(), "{}", text(&fetched.stderr));
    assert_eq!(
        text(&git_ok(&root, &empty, &["rev-parse", "origin/main"]).stdout)
            .trim(),
        text(&git_ok(&src, &empty, &["rev-parse", "HEAD"]).stdout).trim()
    );
}

#[test]
fn failed_clone_removes_parent_directories_it_created() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let output = gitwt(
        temp.path(),
        &config,
        &["clone", "/no/such/gitwt-repo", "a/b/c"],
    );
    assert!(!output.status.success());
    assert!(!temp.path().join("a").exists());
}

#[test]
fn option_shaped_branch_names_match_git_clone() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let src = source_repo(&temp, &config);
    git_ok(&src, &config, &["update-ref", "refs/heads/--force", "HEAD"]);
    git_ok(
        &src,
        &config,
        &["symbolic-ref", "HEAD", "refs/heads/--force"],
    );

    let output = gitwt(
        temp.path(),
        &config,
        &["clone", "-q", src.to_str().unwrap(), "wt"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let worktree = temp.path().join("wt/--force");
    let status = text(&git(&worktree, &config, &["status", "-sb"]).stdout);
    assert!(
        status.starts_with("## --force...origin/--force"),
        "{status}"
    );

    let init = gitwt(
        temp.path(),
        &config,
        &["init", "-q", "-b", "--force", "fresh"],
    );
    assert!(init.status.success(), "{}", text(&init.stderr));
    let fresh = temp.path().join("fresh/--force");
    let status = text(&git(&fresh, &config, &["status", "-sb"]).stdout);
    assert!(status.contains("No commits yet on --force"), "{status}");
}

#[test]
fn worktree_still_opens_after_the_project_is_renamed() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let output = gitwt(temp.path(), &config, &["init", "-q", "proj"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_worktree_survives_move(&temp, &config, "proj", "main");

    let src = source_repo(&temp, &config);
    let output = gitwt(
        temp.path(),
        &config,
        &[
            "clone",
            "-q",
            "-b",
            "feature/topic",
            src.to_str().unwrap(),
            "nested",
        ],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_worktree_survives_move(&temp, &config, "nested", "feature/topic");

    let output = gitwt(
        temp.path(),
        &config,
        &["clone", "-q", "-b", "v1.0", src.to_str().unwrap(), "tagged"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_worktree_survives_move(&temp, &config, "tagged", "v1.0");
}

#[cfg(unix)]
mod unix {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::super::common::{
        Temp, git_ok, gitwt, main_config, output_with_stdout_closed,
        source_repo, text,
    };
    use super::assert_same_clone_directory;

    #[test]
    fn clone_keeps_the_directory_when_stdout_is_closed() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let src = source_repo(&temp, &config);
        let output = output_with_stdout_closed(
            temp.path(),
            &config,
            &["clone", src.to_str().unwrap(), "proj"],
        );
        assert_eq!(
            output.status.code(),
            Some(141),
            "{}",
            text(&output.stderr)
        );
        assert!(temp.path().join("proj/.bare").is_dir());
        assert!(!text(&output.stderr).contains("panicked"));
    }

    #[test]
    fn clone_treats_a_symlink_to_a_repository_as_a_git_directory() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let src = source_repo(&temp, &config);

        let real = temp.path().join("real-notes");
        fs::create_dir_all(&real).unwrap();
        git_ok(&real, &config, &["init", "-q", "-b", "main"]);
        fs::write(real.join("a.txt"), "hello\n").unwrap();
        git_ok(&real, &config, &["add", "a.txt"]);
        git_ok(&real, &config, &["commit", "-q", "-m", "init"]);
        symlink(&real, temp.path().join("notes.bundle.git")).unwrap();
        let bundle = temp.path().join("notes.bundle");
        git_ok(
            &src,
            &config,
            &["bundle", "create", bundle.to_str().unwrap(), "--all"],
        );
        assert_same_clone_directory(
            &temp,
            &config,
            bundle.to_str().unwrap(),
            "notes.bundle",
            "notes",
            "symlink-bundle",
        );

        let weird_real = temp.path().join("real-weird");
        fs::create_dir_all(&weird_real).unwrap();
        git_ok(&weird_real, &config, &["init", "-q", "-b", "main"]);
        fs::write(weird_real.join("a.txt"), "hello\n").unwrap();
        git_ok(&weird_real, &config, &["add", "a.txt"]);
        git_ok(&weird_real, &config, &["commit", "-q", "-m", "init"]);
        symlink(&weird_real, temp.path().join("weird.git.git")).unwrap();
        let weird = temp.path().join("weird.git");
        git_ok(
            &src,
            &config,
            &["bundle", "create", weird.to_str().unwrap(), "--all"],
        );
        assert_same_clone_directory(
            &temp,
            &config,
            weird.to_str().unwrap(),
            "weird",
            "weird.git",
            "symlink-git",
        );
    }

    #[test]
    fn clone_uses_a_symlink_to_an_empty_directory() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let src = source_repo(&temp, &config);
        let target = temp.path().join("target");
        fs::create_dir(&target).unwrap();
        let link = temp.path().join("link");
        symlink(&target, &link).unwrap();
        let output = gitwt(
            temp.path(),
            &config,
            &["clone", "-q", src.to_str().unwrap(), "link"],
        );
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(target.join(".bare").is_dir());
        assert!(target.join("main").is_dir());
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::OsString;
    use std::fs;
    use std::os::unix::ffi::OsStringExt;
    use std::path::Path;
    use std::process::Command;

    use super::super::common::{
        Temp, git_ok, gitwt, main_config, scrub_git_env, source_repo, text,
    };

    fn dir_names(dir: &Path) -> Vec<OsString> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    }

    fn git_os(cwd: &Path, config: &Path, args: &[OsString]) {
        let mut cmd = Command::new("git");
        cmd.current_dir(cwd).args(args);
        scrub_git_env(&mut cmd, config);
        let output = cmd.output().unwrap();
        assert!(output.status.success(), "{}", text(&output.stderr));
    }

    fn git_stdout(cwd: &Path, config: &Path, args: &[&str]) -> Vec<u8> {
        let mut cmd = Command::new("git");
        cmd.current_dir(cwd).args(args);
        scrub_git_env(&mut cmd, config);
        let output = cmd.output().unwrap();
        assert!(output.status.success(), "{}", text(&output.stderr));
        output.stdout
    }

    fn ref_bytes(cwd: &Path, config: &Path) -> Vec<Vec<u8>> {
        let output =
            git_ok(cwd, config, &["for-each-ref", "--format=%(refname)"]);
        let mut names: Vec<Vec<u8>> = output
            .stdout
            .split(|byte| *byte == b'\n')
            .map(|name| name.strip_suffix(b"\r").unwrap_or(name))
            .filter(|name| !name.is_empty())
            .map(|name| name.to_vec())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn clone_accepts_a_non_utf8_branch_option() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let src = source_repo(&temp, &config);
        let branch = OsString::from_vec(b"weird\xff".to_vec());
        let origin = OsString::from_vec(b"up\xff".to_vec());
        let setting = OsString::from_vec(b"user.name=Ad\xff".to_vec());
        let mut refname = b"refs/heads/".to_vec();
        refname.extend(b"weird\xff");
        git_os(
            &src,
            &config,
            &[
                OsString::from("update-ref"),
                OsString::from_vec(refname),
                "HEAD".into(),
            ],
        );

        for (program, dest) in
            [("git", "git-clone"), (env!("CARGO_BIN_EXE_gitwt"), "wt")]
        {
            let mut cmd = Command::new(program);
            cmd.current_dir(temp.path())
                .arg("clone")
                .arg("-q")
                .arg("-b")
                .arg(&branch)
                .arg("-o")
                .arg(&origin)
                .arg("-c")
                .arg(&setting)
                .arg(&src)
                .arg(dest);
            scrub_git_env(&mut cmd, &config);
            let output = cmd.output().unwrap();
            assert!(
                output.status.success(),
                "{dest}: {}",
                text(&output.stderr)
            );
        }

        let git_root = temp.path().join("git-clone");
        let wt_root = temp.path().join("wt/.bare");
        assert_eq!(
            ref_bytes(&git_root, &config),
            ref_bytes(&wt_root, &config)
        );
        for args in [
            ["remote"].as_slice(),
            ["config", "--local", "--get", "user.name"].as_slice(),
        ] {
            assert_eq!(
                git_stdout(&git_root, &config, args),
                git_stdout(&wt_root, &config, args)
            );
        }
        assert!(temp.path().join("wt").join(&branch).is_dir());
    }

    #[test]
    fn clone_accepts_a_non_utf8_repository_path() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let src_name = OsString::from_vec(b"src\xff".to_vec());
        let src = temp.path().join(&src_name);
        fs::create_dir_all(&src).unwrap();
        git_ok(&src, &config, &["init", "-q", "-b", "main"]);
        fs::write(src.join("a.txt"), "hello\n").unwrap();
        git_ok(&src, &config, &["add", "a.txt"]);
        git_ok(&src, &config, &["commit", "-q", "-m", "init"]);

        for label in ["git-raw", "wt-raw"] {
            let side = temp.path().join(label);
            fs::create_dir_all(&side).unwrap();
            let program = if label.starts_with("git") {
                "git"
            } else {
                env!("CARGO_BIN_EXE_gitwt")
            };
            let mut cmd = Command::new(program);
            cmd.current_dir(&side).arg("clone").arg("-q").arg(&src);
            scrub_git_env(&mut cmd, &config);
            let output = cmd.output().unwrap();
            assert!(
                output.status.success(),
                "{label}: {}",
                text(&output.stderr)
            );
        }
        assert_eq!(
            dir_names(&temp.path().join("git-raw")),
            dir_names(&temp.path().join("wt-raw"))
        );
        assert!(
            temp.path()
                .join("wt-raw")
                .join(&src_name)
                .join("main")
                .is_dir()
        );
    }

    #[test]
    fn clone_keeps_a_non_utf8_branch_name() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let src = source_repo(&temp, &config);
        let branch = OsString::from_vec(b"weird\xff".to_vec());
        let mut refname = b"refs/heads/".to_vec();
        refname.extend(b"weird\xff");
        let ref_os = OsString::from_vec(refname);
        git_os(
            &src,
            &config,
            &[OsString::from("update-ref"), ref_os.clone(), "HEAD".into()],
        );
        git_os(
            &src,
            &config,
            &[OsString::from("symbolic-ref"), "HEAD".into(), ref_os],
        );

        git_ok(
            temp.path(),
            &config,
            &["clone", "-q", src.to_str().unwrap(), "git-clone"],
        );
        let output = gitwt(
            temp.path(),
            &config,
            &["clone", "-q", src.to_str().unwrap(), "wt"],
        );
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert_eq!(
            ref_bytes(&temp.path().join("git-clone"), &config),
            ref_bytes(&temp.path().join("wt/.bare"), &config)
        );
        assert!(temp.path().join("wt").join(&branch).is_dir());
    }
}
