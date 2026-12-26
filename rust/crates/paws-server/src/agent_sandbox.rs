//! Agent process sandbox (bug hunt 26 Dec 2026, partial).
//!
//! env_clear closed the environment channel. The agent still
//! runs as the server OS user, so a prompt-injected agent can
//! read the SQLite DB and the key files beside it. This module
//! wraps agent spawns in bubblewrap when the operator opts in
//! with `PAWS_AGENT_SANDBOX=bwrap`:
//!
//! - whole filesystem read-only, then `/home` and `/root`
//!   replaced by empty tmpfs, so the DB, session secret, and
//!   credential key under the server home are not visible;
//! - the thread worktree bound read-write at its real path;
//! - known CLI config dirs bound read-only when they exist, so
//!   a CLI logged in through its own files keeps working (the
//!   agent can read its own account config, not other users');
//! - network stays shared: the CLI must reach its model API.
//!   Filesystem confinement is the point here, not egress.
//! - configured but bwrap missing: fail closed, never spawn
//!   unsandboxed by surprise.
//!
//! Honest limit: opt-in and unproven on the production host.
//! Default stays off until a real agent turn passes under
//! bwrap there. Tenant isolation and approval gating in this
//! change do not depend on it.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SandboxMode {
    Off,
    Bwrap,
}

/// Parse `PAWS_AGENT_SANDBOX`. Unset, empty, and `off` mean
/// off. `bwrap` means on. Anything else is an operator typo
/// and fails closed: silently treating `bubblewrap` or `on`
/// as off would run agents unsandboxed while the operator
/// believes they are confined.
pub fn parse_sandbox_mode(value: Option<&str>) -> Result<SandboxMode, String> {
    match value.map(str::trim) {
        None | Some("") | Some("off") => Ok(SandboxMode::Off),
        Some("bwrap") => Ok(SandboxMode::Bwrap),
        Some(other) => Err(format!(
            "PAWS_AGENT_SANDBOX={other} tidak dikenal; pakai bwrap atau off. Agent tidak dijalankan."
        )),
    }
}

pub fn sandbox_mode() -> Result<SandboxMode, String> {
    parse_sandbox_mode(std::env::var("PAWS_AGENT_SANDBOX").ok().as_deref())
}

/// CLI config dirs worth binding read-only, relative to HOME.
const CONFIG_DIRS: &[&str] = &[".claude", ".codex", ".config/opencode", ".cursor"];

pub fn bwrap_args(workdir: Option<&Path>, home: &Path) -> Vec<String> {
    let mut args: Vec<String> = [
        "--die-with-parent",
        "--new-session",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--ro-bind",
        "/",
        "/",
        "--tmpfs",
        "/home",
        "--tmpfs",
        "/root",
        "--tmpfs",
        "/tmp",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    // HOME stays the real home path: the CLI looks for its
    // config at $HOME/.claude and $HOME/.codex, and those dirs
    // are bound read-only at their real paths below. The rest
    // of home is the empty tmpfs, so the DB and key files stay
    // hidden. Create the home skeleton inside the tmpfs first
    // so HOME exists even when no config dir does.
    let home_str = home.to_string_lossy().into_owned();
    if home.starts_with("/home/") || home.starts_with("/root/") {
        args.push("--dir".into());
        args.push(home_str.clone());
    }
    for dir in CONFIG_DIRS {
        let path = home.join(dir);
        if path.is_dir() {
            args.push("--ro-bind".into());
            args.push(path.to_string_lossy().into_owned());
            args.push(path.to_string_lossy().into_owned());
        }
    }
    if let Some(workdir) = workdir {
        args.push("--bind".into());
        args.push(workdir.to_string_lossy().into_owned());
        args.push(workdir.to_string_lossy().into_owned());
    }
    // Always chdir inside the sandbox. Without it the child
    // inherits the server cwd, which sits under the tmpfs
    // /home and does not exist inside: getcwd fails and CLIs
    // break in odd ways. Probes have no workdir, so they land
    // in the sandbox /tmp.
    args.push("--chdir".into());
    args.push(
        workdir
            .map(|w| w.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/tmp".to_string()),
    );
    if !home_str.is_empty() {
        args.push("--setenv".into());
        args.push("HOME".into());
        args.push(home_str);
    }
    args.push("--".into());
    args
}

/// Build the tokio command for an agent spawn, sandboxed when
/// configured. Returns Err when sandboxing was requested but
/// bwrap is unavailable: fail closed.
pub fn agent_command(cli: &str, workdir: Option<&Path>) -> Result<tokio::process::Command, String> {
    if sandbox_mode()? == SandboxMode::Off {
        return Ok(tokio::process::Command::new(cli));
    }
    let bwrap = which_bwrap().ok_or_else(|| {
        "PAWS_AGENT_SANDBOX=bwrap tetapi bwrap tidak ditemukan di PATH".to_string()
    })?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut cmd = tokio::process::Command::new(bwrap);
    cmd.args(bwrap_args(workdir, &home));
    cmd.arg(cli);
    Ok(cmd)
}

fn which_bwrap() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("bwrap"))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bwrap_hides_home_and_binds_worktree() {
        let args = bwrap_args(
            Some(Path::new("/srv/work/tree")),
            Path::new("/home/meowlabs"),
        );
        let joined = args.join(" ");
        assert!(joined.contains("--tmpfs /home"), "{joined}");
        assert!(joined.contains("--tmpfs /root"), "{joined}");
        assert!(
            joined.contains("--bind /srv/work/tree /srv/work/tree"),
            "{joined}"
        );
        assert!(!joined.contains("paws.db"), "{joined}");
        assert!(!joined.contains(".paws_"), "{joined}");
        // HOME is the real home so $HOME/.claude resolves to the
        // bound config dir, and cwd is the worktree, never the
        // inherited server cwd under the tmpfs /home.
        assert!(joined.contains("--setenv HOME /home/meowlabs"), "{joined}");
        assert!(joined.contains("--chdir /srv/work/tree"), "{joined}");
        // Probe shape: no workdir lands in sandbox /tmp.
        let probe = bwrap_args(None, Path::new("/home/meowlabs")).join(" ");
        assert!(probe.contains("--chdir /tmp"), "{probe}");
        assert!(probe.contains("--setenv HOME /home/meowlabs"), "{probe}");
    }

    #[test]
    fn unknown_sandbox_value_fails_closed() {
        assert_eq!(parse_sandbox_mode(None), Ok(SandboxMode::Off));
        assert_eq!(parse_sandbox_mode(Some("")), Ok(SandboxMode::Off));
        assert_eq!(parse_sandbox_mode(Some("off")), Ok(SandboxMode::Off));
        assert_eq!(parse_sandbox_mode(Some("bwrap")), Ok(SandboxMode::Bwrap));
        for typo in ["bubblewrap", "on", "true", "BWRAP", "1"] {
            assert!(parse_sandbox_mode(Some(typo)).is_err(), "{typo}");
        }
    }

    #[test]
    fn bwrap_actually_hides_a_secret_file() {
        if which_bwrap().is_none() {
            // Honest skip: say so in the test output instead of
            // passing silently. CI and the sandbox have bwrap,
            // so this branch means the host really lacks it.
            eprintln!("SKIP bwrap_actually_hides_a_secret_file: bwrap not on PATH");
            return;
        }
        let dir = std::env::temp_dir().join(format!("paws-sandbox-test-{}", std::process::id()));
        let home = dir.join("home");
        let work = dir.join("work");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(home.join("secret.txt"), "jangan bocor").unwrap();
        std::fs::write(work.join("ok.txt"), "boleh").unwrap();
        // Home under /tmp is hidden by the /tmp tmpfs too; the
        // secret path must not be readable either way.
        let mut cmd = std::process::Command::new(which_bwrap().unwrap());
        cmd.args(bwrap_args(Some(&work), &home));
        cmd.args([
            "/bin/sh",
            "-c",
            "cat \"$1\" 2>/dev/null; cat \"$2\"",
            "sh",
            home.join("secret.txt").to_str().unwrap(),
            work.join("ok.txt").to_str().unwrap(),
        ]);
        let out = cmd.output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(!text.contains("jangan bocor"), "{text}");
        // The bound worktree must actually be readable, or the
        // secret check above passes for the wrong reason (the
        // whole sandbox failed to start).
        assert!(text.contains("boleh"), "worktree not readable: {text}");
        assert!(out.status.success(), "bwrap exited {:?}", out.status);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
