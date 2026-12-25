//! Phase 21: git worktree + diff for agent threads (server).
//!
//! The `git` CLI via `std::process`, no new crate. Every call
//! takes argv directly (never a shell) and always has a timeout:
//! a hung `git` must not hang the endpoint. Paths stay under
//! one configured root (`PAWS_WORKTREE_ROOT`, default
//! `./data/worktrees`); the caller never passes a worktree path
//! from the request body, it is derived from the thread id.

use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Timeout for one `git` call (probe, diff, status, commit).
pub const GIT_TIMEOUT: Duration = Duration::from_secs(30);

/// Timeout for a push / `gh` call (network may be slow).
pub const PUSH_TIMEOUT: Duration = Duration::from_secs(120);

/// The root all thread worktrees live under.
pub fn worktree_root() -> PathBuf {
    env::var("PAWS_WORKTREE_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("./data/worktrees"))
}

/// The worktree path for one thread id. Derived, never taken
/// from a request: `<root>/<thread-id>`.
pub fn worktree_path_for(root: &Path, thread_id: &str) -> PathBuf {
    root.join(thread_id)
}

/// One finished command: exit success, stdout, stderr (both
/// truncated to 4 KiB so a chatty command cannot flood a log or
/// a response).
#[derive(Clone, Debug)]
pub struct CmdOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

fn truncate(s: String) -> String {
    const LIMIT: usize = 4096;
    if s.len() > LIMIT {
        // Cut at a char boundary, not a byte offset: slicing
        // `&s[..LIMIT]` panics when byte 4096 lands inside a
        // multibyte char.
        let mut end = LIMIT;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…[terpotong]", &s[..end])
    } else {
        s
    }
}

/// Run `argv[0]` with `argv[1..]` in `cwd`, killing the child
/// when `timeout` passes. `Err` is a spawn failure or a
/// timeout; a non-zero exit is `Ok` with `success: false`.
/// No shell is ever involved: argv goes straight to `exec`.
pub fn run_cmd(argv: &[&str], cwd: Option<&Path>, timeout: Duration) -> Result<CmdOutput, String> {
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| "perintah kosong".to_string())?;
    run_cmd_inner(program, args, cwd, timeout)
}

fn run_cmd_inner(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<CmdOutput, String> {
    let mut cmd = Command::new(program);
    crate::child_env::apply_std(&mut cmd, &[]);
    let mut child = cmd
        .args(args)
        .current_dir(cwd.unwrap_or_else(|| Path::new(".")))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("gagal menjalankan {program}: {e}"))?;
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut out = String::new();
        if let Some(mut pipe) = stdout_pipe.take() {
            let _ = pipe.read_to_string(&mut out);
        }
        out
    });
    let err_thread = std::thread::spawn(move || {
        let mut err = String::new();
        if let Some(mut pipe) = stderr_pipe.take() {
            let _ = pipe.read_to_string(&mut err);
        }
        err
    });
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(format!(
                        "{program} tidak menjawab dalam {} detik",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => break Err(format!("gagal menunggu {program}: {e}")),
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    let status = status?;
    Ok(CmdOutput {
        success: status.success(),
        stdout: truncate(stdout),
        stderr: truncate(stderr),
    })
}

/// `true` when `path` is inside a git worktree / repo.
pub fn is_git_repo(path: &Path) -> bool {
    run_cmd(
        &["git", "-C", &path_to_str(path), "rev-parse", "--git-dir"],
        None,
        GIT_TIMEOUT,
    )
    .map(|o| o.success)
    .unwrap_or(false)
}

fn path_to_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Create the thread worktree on `branch` under `path`.
/// When the branch already exists (a retried create), the
/// worktree is added on the existing branch instead. The
/// parent directory is created first.
pub fn create_worktree(repo: &Path, path: &Path, branch: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("gagal membuat {}: {e}", parent.display()))?;
    }
    if path.exists() {
        return Err(format!("worktree {} sudah ada", path.display()));
    }
    let repo = path_to_str(repo);
    let dest = path_to_str(path);
    let branch_exists = run_cmd(
        &[
            "git",
            "-C",
            &repo,
            "rev-parse",
            "--verify",
            "--quiet",
            branch,
        ],
        None,
        GIT_TIMEOUT,
    )
    .map(|o| o.success)
    .unwrap_or(false);
    let out = if branch_exists {
        run_cmd(
            &["git", "-C", &repo, "worktree", "add", &dest, branch],
            None,
            GIT_TIMEOUT,
        )?
    } else {
        run_cmd(
            &["git", "-C", &repo, "worktree", "add", &dest, "-b", branch],
            None,
            GIT_TIMEOUT,
        )?
    };
    if out.success {
        Ok(())
    } else {
        Err(format!(
            "git worktree add gagal: {}",
            first_line(&out.stderr).unwrap_or("tanpa pesan")
        ))
    }
}

fn first_line(s: &str) -> Option<&str> {
    s.lines().find(|l| !l.trim().is_empty())
}

/// The current HEAD commit of the worktree, or `None` when the
/// worktree has no commit yet.
pub fn current_head(worktree: &Path) -> Option<String> {
    let out = run_cmd(
        &["git", "-C", &path_to_str(worktree), "rev-parse", "HEAD"],
        None,
        GIT_TIMEOUT,
    )
    .ok()?;
    if out.success {
        Some(out.stdout.trim().to_string())
    } else {
        None
    }
}

/// Commit the worktree's pending changes as one checkpoint
/// commit. Returns the new HEAD, or `None` when there was
/// nothing to commit. The commit author is the Paws server, not
/// a person: `Paws <paws@meowlabs.id>`.
pub fn checkpoint(worktree: &Path, message: &str) -> Result<Option<String>, String> {
    let wt = path_to_str(worktree);
    let status = run_cmd(
        &["git", "-C", &wt, "status", "--porcelain"],
        None,
        GIT_TIMEOUT,
    )?;
    if !status.success {
        return Err(format!(
            "git status gagal: {}",
            first_line(&status.stderr).unwrap_or("tanpa pesan")
        ));
    }
    if status.stdout.trim().is_empty() {
        return Ok(None);
    }
    let add = run_cmd(&["git", "-C", &wt, "add", "-A"], None, GIT_TIMEOUT)?;
    if !add.success {
        return Err(format!(
            "git add gagal: {}",
            first_line(&add.stderr).unwrap_or("tanpa pesan")
        ));
    }
    let commit = run_cmd(
        &[
            "git",
            "-C",
            &wt,
            "-c",
            "user.name=Paws",
            "-c",
            "user.email=paws@meowlabs.id",
            "commit",
            "-m",
            message,
        ],
        None,
        GIT_TIMEOUT,
    )?;
    if !commit.success {
        return Err(format!(
            "git commit gagal: {}",
            first_line(&commit.stderr).unwrap_or("tanpa pesan")
        ));
    }
    Ok(current_head(worktree))
}

/// One measured diff: the raw unified text plus the numbers
/// the UI renders (never invented: parsed from `git diff
/// --numstat` over the same range).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnDiff {
    pub text: String,
    pub files_changed: u32,
    pub added: u32,
    pub removed: u32,
}

/// `git diff <base>..<head>` in the worktree, with numstat
/// numbers. Either commit missing answers `Err` (the caller
/// turns it into an honest empty diff, never a fake one).
pub fn diff_range(worktree: &Path, base: &str, head: &str) -> Result<TurnDiff, String> {
    let wt = path_to_str(worktree);
    let range = format!("{base}..{head}");
    let diff = run_cmd(&["git", "-C", &wt, "diff", &range], None, GIT_TIMEOUT)?;
    if !diff.success {
        return Err(format!(
            "git diff gagal: {}",
            first_line(&diff.stderr).unwrap_or("tanpa pesan")
        ));
    }
    let numstat = run_cmd(
        &["git", "-C", &wt, "diff", "--numstat", &range],
        None,
        GIT_TIMEOUT,
    )?;
    let mut files_changed = 0u32;
    let mut added = 0u32;
    let mut removed = 0u32;
    if numstat.success {
        for line in numstat.stdout.lines() {
            let mut parts = line.split('\t');
            let a = parts.next().unwrap_or("0");
            let r = parts.next().unwrap_or("0");
            // Binary files report `-` instead of a number.
            if let (Ok(a), Ok(r)) = (a.parse::<u32>(), r.parse::<u32>()) {
                files_changed += 1;
                added += a;
                removed += r;
            } else {
                files_changed += 1;
            }
        }
    }
    Ok(TurnDiff {
        text: diff.stdout,
        files_changed,
        added,
        removed,
    })
}

/// The cumulative tab: `git status --porcelain` of the
/// worktree, one `XY <path>` line per changed file, plus the
/// count. An empty list means a clean worktree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorktreeStatus {
    pub files: Vec<String>,
}

pub fn status_summary(worktree: &Path) -> Result<WorktreeStatus, String> {
    let wt = path_to_str(worktree);
    let out = run_cmd(
        &["git", "-C", &wt, "status", "--porcelain"],
        None,
        GIT_TIMEOUT,
    )?;
    if !out.success {
        return Err(format!(
            "git status gagal: {}",
            first_line(&out.stderr).unwrap_or("tanpa pesan")
        ));
    }
    Ok(WorktreeStatus {
        files: out
            .stdout
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
    })
}

/// Push the thread branch to `origin`. `Err` carries the
/// short git error, never a credential.
pub fn push_branch(worktree: &Path, branch: &str) -> Result<(), String> {
    let wt = path_to_str(worktree);
    let out = run_cmd(
        &["git", "-C", &wt, "push", "-u", "origin", branch],
        None,
        PUSH_TIMEOUT,
    )?;
    if out.success {
        Ok(())
    } else {
        Err(format!(
            "git push gagal: {}",
            first_line(&out.stderr).unwrap_or("tanpa pesan")
        ))
    }
}

/// `true` when the `gh` CLI is on PATH.
pub fn gh_available() -> bool {
    run_cmd(&["gh", "--version"], None, GIT_TIMEOUT)
        .map(|o| o.success)
        .unwrap_or(false)
}

/// Open a PR for the thread branch with `gh`. The title and
/// body are passed as argv (no shell, no backticks in the
/// body). Returns the PR URL from stdout when `gh` prints one.
pub fn open_pr(worktree: &Path, title: &str, body: &str) -> Result<String, String> {
    let wt = path_to_str(worktree);
    let out = run_cmd(
        &["gh", "pr", "create", "--title", title, "--body", body],
        Some(Path::new(&wt)),
        PUSH_TIMEOUT,
    )?;
    if out.success {
        Ok(out.stdout.trim().to_string())
    } else {
        Err(format!(
            "gh pr create gagal: {}",
            first_line(&out.stderr).unwrap_or("tanpa pesan")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn git(args: &[&str], cwd: &Path) {
        let cwd_str = path_to_str(cwd);
        let mut argv: Vec<&str> = vec!["git", "-C", &cwd_str];
        argv.extend_from_slice(args);
        let out = run_cmd(&argv, None, GIT_TIMEOUT).expect("git");
        assert!(out.success, "git {args:?}: {}", out.stderr);
    }

    /// A scratch repo with one commit, in a temp dir.
    fn scratch_repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&["init", "-b", "main"], &repo);
        git(
            &[
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@t",
                "commit",
                "--allow-empty",
                "-m",
                "awal",
            ],
            &repo,
        );
        // The empty commit above needs a file-less commit; use
        // --allow-empty so the repo has a HEAD to branch from.
        dir
    }

    fn write(repo: &Path, name: &str, content: &str) {
        std::fs::write(repo.join(name), content).unwrap();
    }

    #[test]
    fn run_cmd_times_out_and_reports() {
        let start = Instant::now();
        let err = run_cmd(&["sleep", "30"], None, Duration::from_millis(200)).unwrap_err();
        assert!(err.contains("tidak menjawab"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn run_cmd_missing_binary_is_an_error_not_a_panic() {
        let err = run_cmd(&["paws-tidak-ada-binary-xyz"], None, GIT_TIMEOUT).unwrap_err();
        assert!(err.contains("gagal menjalankan"), "{err}");
    }

    #[test]
    fn is_git_repo_and_worktree_diff_roundtrip() {
        let dir = scratch_repo();
        let repo = dir.path().join("repo");
        assert!(is_git_repo(&repo));
        assert!(!is_git_repo(dir.path()));
        let root = dir.path().join("worktrees");
        let wt = worktree_path_for(&root, "th1");
        create_worktree(&repo, &wt, "agent/claude-code-th1").expect("create worktree");
        assert!(is_git_repo(&wt));
        let base = current_head(&wt).expect("head");
        write(&wt, "a.txt", "satu\ndua\n");
        write(&wt, "b.txt", "baru\n");
        let head = checkpoint(&wt, "Turn 1: tambah a dan b").expect("checkpoint");
        let head = head.expect("a commit was made");
        assert_ne!(base, head);
        // Nothing left to commit after the checkpoint.
        assert_eq!(checkpoint(&wt, "kosong").unwrap(), None);
        let diff = diff_range(&wt, &base, &head).expect("diff");
        assert_eq!(diff.files_changed, 2);
        assert_eq!(diff.added, 3);
        assert_eq!(diff.removed, 0);
        assert!(diff.text.contains("a.txt"), "{}", diff.text);
        // Cumulative status: clean after checkpoint, dirty after edit.
        assert!(status_summary(&wt).unwrap().files.is_empty());
        write(&wt, "a.txt", "satu\ndua\ntiga\n");
        let status = status_summary(&wt).unwrap();
        assert_eq!(status.files.len(), 1);
        assert!(status.files[0].contains("a.txt"), "{:?}", status.files);
        // Re-creating the same worktree path is refused.
        assert!(create_worktree(&repo, &wt, "agent/claude-code-th1").is_err());
        // Branch per thread (Arya, 30 Nov 2026): two threads
        // of the same agent get different branches, so both
        // worktrees can exist at once and run in parallel.
        let wt2 = worktree_path_for(&root, "th2");
        create_worktree(&repo, &wt2, "agent/claude-code-th2").expect("second thread worktree");
        assert!(is_git_repo(&wt2));
        // Re-creating the same worktree path is still refused.
        assert!(create_worktree(&repo, &wt2, "agent/claude-code-th2").is_err());
        let removed = run_cmd(
            &[
                "git",
                "-C",
                &path_to_str(&repo),
                "worktree",
                "remove",
                "--force",
                &path_to_str(&wt),
            ],
            None,
            GIT_TIMEOUT,
        )
        .expect("worktree remove");
        assert!(removed.success, "{}", removed.stderr);
        // After removal, the same branch can be checked out
        // again on a fresh path.
        let wt3 = worktree_path_for(&root, "th3");
        create_worktree(&repo, &wt3, "agent/claude-code-th1").expect("reuse branch after remove");
        // An unknown commit range is an honest error, not an empty diff.
        assert!(diff_range(&wt2, "0000000000000000000000000000000000000000", &head).is_err());
    }

    #[test]
    fn create_worktree_refuses_non_repo() {
        let dir = tempfile::tempdir().unwrap();
        let wt = worktree_path_for(dir.path(), "th1");
        assert!(create_worktree(dir.path(), &wt, "agent/x").is_err());
    }
}
