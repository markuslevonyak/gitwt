use std::fs;

use super::common::{Temp, git_ok, gitwt, main_config, text};

#[test]
fn init_creates_the_bare_worktree_layout() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let output = gitwt(temp.path(), &config, &["init", "proj"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("Worktree ready at 'proj/main'.\n"));

    let root = temp.path().join("proj");
    assert_eq!(
        fs::read_to_string(root.join(".git")).unwrap(),
        "gitdir: ./.bare\n"
    );
    assert_eq!(
        text(
            &git_ok(&root, &config, &["rev-parse", "--is-bare-repository"])
                .stdout
        )
        .trim(),
        "true"
    );
    let worktree = root.join("main");
    assert!(!worktree.join("a.txt").exists());
    let status = text(&git_ok(&worktree, &config, &["status", "-sb"]).stdout);
    assert!(status.contains("No commits yet on main"), "{status}");
    assert_eq!(
        text(
            &git_ok(&worktree, &config, &["symbolic-ref", "--short", "HEAD"])
                .stdout
        )
        .trim(),
        "main"
    );
    assert_eq!(
        text(
            &git_ok(
                &worktree,
                &config,
                &["rev-parse", "--is-bare-repository"]
            )
            .stdout
        )
        .trim(),
        "false"
    );
    assert!(root.join(".bare").join("HEAD").is_file());
}

#[test]
fn init_does_not_announce_the_throwaway_branch() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let output = gitwt(temp.path(), &config, &["init", "proj"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let stderr = text(&output.stderr);
    assert!(!stderr.contains("gitwt-unborn"), "{stderr}");
    assert!(text(&output.stdout).contains("Worktree ready at 'proj/main'.\n"));
}

#[test]
fn init_follows_init_default_branch() {
    let temp = Temp::new();
    let config = temp.config("[init]\n\tdefaultBranch = trunk\n");
    let output = gitwt(temp.path(), &config, &["init", "proj"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(
        text(&output.stdout).contains("Worktree ready at 'proj/trunk'.\n")
    );
    assert!(temp.path().join("proj/trunk").is_dir());
}

#[test]
fn init_prints_the_created_path_when_dotdot_cancels_a_component() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let output = gitwt(temp.path(), &config, &["init", "foo/../bar"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(
        text(&output.stdout).contains("Worktree ready at 'bar/main'.\n"),
        "{}",
        text(&output.stdout)
    );
    assert!(temp.path().join("bar/main").is_dir());
    assert!(!temp.path().join("foo").exists());
}

#[test]
fn init_quiet_is_silent_and_rejects_a_non_empty_directory() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let output = gitwt(temp.path(), &config, &["init", "-q", "quiet"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(output.stdout.is_empty(), "{}", text(&output.stdout));
    assert!(output.stderr.is_empty(), "{}", text(&output.stderr));

    let occupied = temp.path().join("occupied");
    fs::create_dir_all(&occupied).unwrap();
    fs::write(occupied.join("keep.txt"), "keep\n").unwrap();
    let output = gitwt(temp.path(), &config, &["init", "occupied"]);
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("not an empty directory"));
    assert_eq!(
        fs::read_to_string(occupied.join("keep.txt")).unwrap(),
        "keep\n"
    );
    assert!(!occupied.join(".bare").exists());
}

#[test]
fn init_rejects_layout_options_and_existing_worktrees() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let bare = gitwt(temp.path(), &config, &["init", "--bare", "proj"]);
    assert_eq!(bare.status.code(), Some(i32::from(gitwt::FATAL_EXIT_CODE)));
    assert!(text(&bare.stderr).contains("'--bare' is not supported"));
    assert!(!temp.path().join("proj").exists());

    let separate = gitwt(
        temp.path(),
        &config,
        &["init", "--separate-git-dir", "/temp/gitwt-nope", "proj"],
    );
    assert_eq!(
        separate.status.code(),
        Some(i32::from(gitwt::FATAL_EXIT_CODE))
    );
    assert!(
        text(&separate.stderr)
            .contains("'--separate-git-dir' is not supported")
    );
}

#[test]
fn init_treats_an_option_shaped_directory_as_a_path() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let output = gitwt(
        temp.path(),
        &config,
        &["init", "-q", "--", "--template=evil"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(temp.path().join("--template=evil/main").is_dir());
    assert!(!temp.path().join(".git").exists());
    assert!(!temp.path().join(".bare").exists());
}

#[test]
fn init_uses_the_branch_name_as_the_worktree_path() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let output = gitwt(
        temp.path(),
        &config,
        &["init", "-b", "feature/topic", "proj"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(
        text(&output.stdout)
            .contains("Worktree ready at 'proj/feature/topic'.\n")
    );
    assert!(temp.path().join("proj/feature/topic").is_dir());
    assert!(temp.path().join("proj/.bare/worktrees/topic").is_dir());
    assert_eq!(
        text(
            &git_ok(
                &temp.path().join("proj/feature/topic"),
                &config,
                &["symbolic-ref", "--short", "HEAD"]
            )
            .stdout
        )
        .trim(),
        "feature/topic"
    );
}

#[cfg(unix)]
mod unix {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::super::common::{
        Temp, git, gitwt, main_config, output_with_stdout_closed, text,
    };

    #[test]
    fn init_keeps_the_directory_when_stdout_is_closed() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let output =
            output_with_stdout_closed(temp.path(), &config, &["init", "proj"]);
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
    fn init_prints_a_lexical_path_through_a_symlink() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let elsewhere = temp.path().join("elsewhere");
        fs::create_dir_all(elsewhere.join("bar")).unwrap();
        fs::write(elsewhere.join("bar/DECOY"), "decoy\n").unwrap();
        let work = temp.path().join("work");
        fs::create_dir(&work).unwrap();
        symlink(&elsewhere, work.join("foo")).unwrap();

        let output = gitwt(&work, &config, &["init", "foo/../bar"]);
        assert!(output.status.success(), "{}", text(&output.stderr));
        let stdout = text(&output.stdout);
        assert!(
            stdout.contains("Worktree ready at 'bar/main'.\n"),
            "{stdout}"
        );
        assert!(!stdout.contains("elsewhere"), "{stdout}");
        assert!(work.join("bar/main").is_dir());
        assert!(!elsewhere.join("bar/.bare").exists());
        assert_eq!(
            fs::read_to_string(elsewhere.join("bar/DECOY")).unwrap(),
            "decoy\n"
        );
    }

    #[test]
    fn init_uses_a_symlink_to_an_empty_directory() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let target = temp.path().join("target");
        fs::create_dir(&target).unwrap();
        let link = temp.path().join("link");
        symlink(&target, &link).unwrap();
        let output = gitwt(temp.path(), &config, &["init", "-q", "link"]);
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(target.join(".bare").is_dir());
        assert!(target.join(".git").is_file());
        assert!(target.join("main").is_dir());
    }

    #[test]
    fn worktree_gitdir_stays_inside_a_symlinked_destination() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let real = temp.path().join("var/data/real");
        fs::create_dir_all(&real).unwrap();
        let links = temp.path().join("links");
        fs::create_dir_all(&links).unwrap();
        symlink(&real, links.join("L")).unwrap();

        let output = gitwt(&links, &config, &["init", "-q", "L/proj"]);
        assert!(output.status.success(), "{}", text(&output.stderr));
        let via_link = links.join("L/proj/main");
        let status = git(&via_link, &config, &["status", "-sb"]);
        assert!(status.status.success(), "{}", text(&status.stderr));
        let gitfile = fs::read_to_string(via_link.join(".git")).unwrap();
        assert!(gitfile.contains("../.bare/worktrees/"), "{gitfile}");
        assert!(!gitfile.contains("var/data"), "{gitfile}");

        let moved = temp.path().join("moved-proj");
        fs::rename(real.join("proj"), &moved).unwrap();
        let status = git(&moved.join("main"), &config, &["status", "-sb"]);
        assert!(status.status.success(), "{}", text(&status.stderr));
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::OsString;
    use std::fs;
    use std::os::unix::ffi::OsStringExt;
    use std::process::Command;

    use super::super::common::{Temp, main_config, scrub_git_env, text};

    #[test]
    fn init_accepts_a_non_utf8_initial_branch() {
        let temp = Temp::new();
        let config = main_config(&temp);
        let branch = OsString::from_vec(b"weird\xff".to_vec());

        let git_dir = temp.path().join("git-side");
        fs::create_dir(&git_dir).unwrap();
        let mut git_cmd = Command::new("git");
        git_cmd
            .current_dir(&git_dir)
            .args(["init", "-q", "-b"])
            .arg(&branch);
        scrub_git_env(&mut git_cmd, &config);
        assert!(git_cmd.status().unwrap().success());

        let mut wt_cmd = Command::new(env!("CARGO_BIN_EXE_gitwt"));
        wt_cmd
            .current_dir(temp.path())
            .args(["init", "-q", "-b"])
            .arg(&branch)
            .arg("wt");
        scrub_git_env(&mut wt_cmd, &config);
        let output = wt_cmd.output().unwrap();
        assert!(output.status.success(), "{}", text(&output.stderr));

        let mut git_head = Command::new("git");
        git_head
            .current_dir(&git_dir)
            .args(["symbolic-ref", "HEAD"]);
        scrub_git_env(&mut git_head, &config);
        let git_head = git_head.output().unwrap();
        let mut wt_head = Command::new("git");
        wt_head
            .current_dir(temp.path().join("wt/.bare"))
            .args(["symbolic-ref", "HEAD"]);
        scrub_git_env(&mut wt_head, &config);
        let wt_head = wt_head.output().unwrap();
        assert!(git_head.status.success(), "{}", text(&git_head.stderr));
        assert!(wt_head.status.success(), "{}", text(&wt_head.stderr));
        assert_eq!(wt_head.stdout, git_head.stdout);
        assert!(temp.path().join("wt").join(&branch).is_dir());
    }
}
