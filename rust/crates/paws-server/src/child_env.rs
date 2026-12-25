//! Child process environment allowlist (bug hunt 26 Dec 2026).
//!
//! Every process Paws spawns (agent CLI probe, ACP test, agent
//! turn, git worktree helper, zapsend CLI) starts from
//! `env_clear` plus this allowlist. Before this module the
//! child inherited the whole server environment, including
//! `PAWS_SESSION_SECRET`, `PAWS_AI_CREDENTIALS_KEY`, and
//! `PAWS_RUNNER_TOKEN` when set through env. An agent reading
//! untrusted content could print its own environment and take
//! those values.
//!
//! What passes: the minimum a CLI needs to run (PATH, HOME,
//! locale, timezone, temp and XDG dirs, CA bundle paths, proxy
//! settings with any userinfo stripped) plus the per-user
//! account env the caller passes in `extra_env` (that user's
//! own AI credentials, injected for that agent only). Server
//! keys are refused even when they arrive through `extra_env`,
//! so a caller bug cannot re-open the hole. The git/gh helper
//! alone also inherits GH_TOKEN, GITHUB_TOKEN, SSH_AUTH_SOCK
//! and GIT_SSH_COMMAND; agent spawns never see those.
//!
//! Honest limit: this closes the environment channel only.
//! The child still runs as the server OS user and can read
//! files that user can read. Process sandboxing and tenant
//! isolation stay the gate before a second user.

/// Parent env keys a child may inherit. Everything else is
/// dropped, in particular every `PAWS_*` server setting.
const ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "TZ",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
];

/// Proxy keys whose value is a URL that may embed credentials
/// as userinfo (`http://user:pass@host:8080`). The userinfo is
/// stripped before the value reaches any child. NO_PROXY is a
/// host list, not a URL, so it passes as-is.
const PROXY_URL_KEYS: &[&str] = &[
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
];

/// Extra parent keys only the git/gh helper may inherit, so a
/// deployment that authenticates through env or ssh-agent
/// keeps working. Agent spawns never get these. Production
/// auth checked 26 Dec 2026 is file based (gh hosts.yml plus
/// the gh credential helper, both reached through HOME), but
/// forwarding these four to the helper alone costs nothing
/// and keeps the env and ssh-agent routes open.
const GIT_HELPER_ALLOWLIST: &[&str] = &[
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "SSH_AUTH_SOCK",
    "GIT_SSH_COMMAND",
];

/// Strip userinfo from a proxy URL. `None` when nothing
/// usable remains. Handles `scheme://user:pass@host/path`
/// and the schemeless `user:pass@host` form.
fn sanitize_proxy_url(value: &str) -> Option<String> {
    let (scheme, rest) = match value.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, value),
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    let host = match authority.rsplit_once('@') {
        Some((_, host)) => host,
        None => authority,
    };
    if host.is_empty() {
        return None;
    }
    Some(match scheme {
        Some(scheme) => format!("{scheme}://{host}{tail}"),
        None => format!("{host}{tail}"),
    })
}

/// The value a child may see for `key`, or `None` to drop it.
fn child_value(key: &str, value: String) -> Option<String> {
    if PROXY_URL_KEYS.contains(&key) {
        sanitize_proxy_url(&value)
    } else {
        Some(value)
    }
}

/// Keys that must never reach a child, from any source.
fn is_server_key(key: &str) -> bool {
    key.starts_with("PAWS_")
}

/// Build the child env from a parent env source and the
/// caller's per-agent extras. Extras win over inherited
/// values with the same key. Pure, so tests do not mutate
/// the test process environment.
pub fn build_env<I>(parent: I, extra_env: &[(String, String)]) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (String, String)>,
{
    build_env_inner(parent, extra_env, false)
}

/// Like `build_env`, plus the git/gh helper allowlist.
pub fn build_git_env<I>(parent: I, extra_env: &[(String, String)]) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (String, String)>,
{
    build_env_inner(parent, extra_env, true)
}

fn build_env_inner<I>(
    parent: I,
    extra_env: &[(String, String)],
    git_helper: bool,
) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (String, String)>,
{
    let mut out: Vec<(String, String)> = Vec::new();
    for (key, value) in parent {
        let allowed = ALLOWLIST.contains(&key.as_str())
            || (git_helper && GIT_HELPER_ALLOWLIST.contains(&key.as_str()));
        if allowed && !is_server_key(&key) {
            if let Some(value) = child_value(&key, value) {
                out.push((key, value));
            }
        }
    }
    for (key, value) in extra_env {
        if is_server_key(key) {
            continue;
        }
        out.retain(|(k, _)| k != key);
        if let Some(value) = child_value(key, value.clone()) {
            out.push((key.clone(), value));
        }
    }
    out
}

/// Parent env pairs that are valid UTF-8. `std::env::vars`
/// panics when any value is not UTF-8; `vars_os` plus this
/// filter drops those pairs instead.
fn utf8_pairs<I>(parent: I) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
{
    parent
        .into_iter()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

/// The child env for this server process plus `extra_env`.
pub fn child_env(extra_env: &[(String, String)]) -> Vec<(String, String)> {
    build_env(utf8_pairs(std::env::vars_os()), extra_env)
}

/// The git/gh helper env for this server process.
pub fn git_child_env() -> Vec<(String, String)> {
    build_git_env(utf8_pairs(std::env::vars_os()), &[])
}

/// Clear a tokio command's environment and apply the
/// allowlist plus `extra_env`.
pub fn apply_tokio(cmd: &mut tokio::process::Command, extra_env: &[(String, String)]) {
    cmd.env_clear();
    cmd.envs(child_env(extra_env));
}

/// Clear a std command's environment and apply the
/// allowlist plus `extra_env`.
pub fn apply_std(cmd: &mut std::process::Command, extra_env: &[(String, String)]) {
    cmd.env_clear();
    cmd.envs(child_env(extra_env));
}

/// True only for the git and gh programs, by file name, so
/// `/usr/bin/git` counts and `sleep` or `git-credential-x`
/// do not.
fn is_git_helper_program(program: &std::ffi::OsStr) -> bool {
    let name = std::path::Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    matches!(name, "git" | "gh" | "git.exe" | "gh.exe")
}

/// Clear a std command's environment and apply the git/gh
/// helper allowlist. Narrowed to the git and gh programs:
/// any other program gets the plain child env, so a caller
/// bug cannot hand git credentials to an arbitrary binary.
/// Only `worktree.rs` may call this.
pub fn apply_std_git(cmd: &mut std::process::Command) {
    apply_std_git_with_parent(cmd, utf8_pairs(std::env::vars_os()));
}

/// `apply_std_git` with the parent env injected, so tests do
/// not mutate the process environment (parallel tests race
/// on `set_var`).
fn apply_std_git_with_parent(cmd: &mut std::process::Command, parent: Vec<(String, String)>) {
    cmd.env_clear();
    if is_git_helper_program(cmd.get_program()) {
        cmd.envs(build_git_env(parent, &[]));
    } else {
        cmd.envs(build_env(parent, &[]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parent() -> Vec<(String, String)> {
        vec![
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("HOME".to_string(), "/home/founder".to_string()),
            ("LANG".to_string(), "id_ID.UTF-8".to_string()),
            (
                "PAWS_SESSION_SECRET".to_string(),
                "server-secret".to_string(),
            ),
            (
                "PAWS_AI_CREDENTIALS_KEY".to_string(),
                "server-key".to_string(),
            ),
            ("PAWS_RUNNER_TOKEN".to_string(), "runner".to_string()),
            ("DATABASE_URL".to_string(), "sqlite://x".to_string()),
            (
                "ANTHROPIC_API_KEY".to_string(),
                "server-account".to_string(),
            ),
        ]
    }

    #[test]
    fn server_env_never_reaches_child() {
        let env = build_env(parent(), &[]);
        let keys: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"PATH"));
        assert!(keys.contains(&"HOME"));
        assert!(keys.contains(&"LANG"));
        assert!(!keys.contains(&"PAWS_SESSION_SECRET"));
        assert!(!keys.contains(&"PAWS_AI_CREDENTIALS_KEY"));
        assert!(!keys.contains(&"PAWS_RUNNER_TOKEN"));
        assert!(!keys.contains(&"DATABASE_URL"));
        // A provider key sitting in the server env is not the
        // calling user's account env. It does not pass either.
        assert!(!keys.contains(&"ANTHROPIC_API_KEY"));
    }

    #[test]
    fn account_env_passes_and_wins() {
        let extra = vec![
            ("ANTHROPIC_AUTH_TOKEN".to_string(), "user-token".to_string()),
            ("PATH".to_string(), "/opt/agent/bin".to_string()),
        ];
        let env = build_env(parent(), &extra);
        let get = |k: &str| {
            env.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("ANTHROPIC_AUTH_TOKEN"), Some("user-token"));
        assert_eq!(get("PATH"), Some("/opt/agent/bin"));
        assert_eq!(env.iter().filter(|(k, _)| k == "PATH").count(), 1);
    }

    #[test]
    fn server_key_refused_even_from_extra() {
        let extra = vec![("PAWS_SESSION_SECRET".to_string(), "injected".to_string())];
        let env = build_env(parent(), &extra);
        assert!(!env.iter().any(|(k, _)| k == "PAWS_SESSION_SECRET"));
    }

    #[test]
    fn proxy_userinfo_is_stripped_clean_proxy_passes() {
        let parent = vec![
            (
                "HTTPS_PROXY".to_string(),
                "http://user:pass@proxy.example:8080".to_string(),
            ),
            (
                "http_proxy".to_string(),
                "http://proxy.example:3128".to_string(),
            ),
            (
                "HTTP_PROXY".to_string(),
                "user:pass@proxy.example:8080".to_string(),
            ),
            ("NO_PROXY".to_string(), "localhost,127.0.0.1".to_string()),
        ];
        let env = build_env(parent, &[]);
        let get = |k: &str| {
            env.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("HTTPS_PROXY"), Some("http://proxy.example:8080"));
        assert_eq!(get("http_proxy"), Some("http://proxy.example:3128"));
        assert_eq!(get("HTTP_PROXY"), Some("proxy.example:8080"));
        assert_eq!(get("NO_PROXY"), Some("localhost,127.0.0.1"));
        assert!(!env.iter().any(|(_, v)| v.contains("pass")));
        // Extra env cannot smuggle proxy credentials either,
        // including through ALL_PROXY and all_proxy, which are
        // not in the parent allowlist but can arrive as extras.
        let extra = vec![
            (
                "HTTPS_PROXY".to_string(),
                "http://user:pass@other.example:8080".to_string(),
            ),
            (
                "ALL_PROXY".to_string(),
                "socks5://user:pass@other.example:1080".to_string(),
            ),
            (
                "all_proxy".to_string(),
                "socks5://user:pass@other.example:1080".to_string(),
            ),
        ];
        let env = build_env(Vec::new(), &extra);
        let value = env
            .iter()
            .find(|(k, _)| k == "HTTPS_PROXY")
            .map(|(_, v)| v.as_str());
        assert_eq!(value, Some("http://other.example:8080"));
        for key in ["ALL_PROXY", "all_proxy"] {
            let value = env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
            assert_eq!(value, Some("socks5://other.example:1080"), "{key}");
        }
        assert!(!env.iter().any(|(_, v)| v.contains("pass")));
    }

    #[test]
    fn git_helper_env_only_for_git_and_gh_programs() {
        for program in ["git", "gh", "/usr/bin/git", "/opt/gh/bin/gh"] {
            assert!(
                is_git_helper_program(std::ffi::OsStr::new(program)),
                "{program}"
            );
        }
        for program in ["sleep", "sh", "git-credential-helper", "github", ""] {
            assert!(
                !is_git_helper_program(std::ffi::OsStr::new(program)),
                "{program}"
            );
        }
        // End to end on the command object, parent env
        // injected: a non-git program routed through the git
        // helper path gets no git auth keys, git itself does.
        let parent = vec![
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("GH_TOKEN".to_string(), "must-not-reach-sleep".to_string()),
        ];
        let env_keys = |cmd: &std::process::Command| -> Vec<String> {
            cmd.get_envs()
                .filter_map(|(k, _)| k.to_str().map(str::to_string))
                .collect()
        };
        let mut sleep = std::process::Command::new("sleep");
        apply_std_git_with_parent(&mut sleep, parent.clone());
        let keys = env_keys(&sleep);
        assert!(!keys.iter().any(|k| k == "GH_TOKEN"), "{keys:?}");
        let mut git = std::process::Command::new("git");
        apply_std_git_with_parent(&mut git, parent);
        let keys = env_keys(&git);
        assert!(keys.iter().any(|k| k == "GH_TOKEN"), "{keys:?}");
    }

    #[test]
    fn git_auth_env_only_reaches_git_helper() {
        let mut parent = parent();
        for key in GIT_HELPER_ALLOWLIST {
            parent.push((key.to_string(), format!("value-{key}")));
        }
        let agent = build_env(parent.clone(), &[]);
        for key in GIT_HELPER_ALLOWLIST {
            assert!(!agent.iter().any(|(k, _)| k == key), "{key}");
        }
        let git = build_git_env(parent, &[]);
        for key in GIT_HELPER_ALLOWLIST {
            assert!(
                git.iter()
                    .any(|(k, v)| k == key && v == &format!("value-{key}")),
                "{key}"
            );
        }
        // The helper allowlist does not reopen server keys.
        assert!(!git.iter().any(|(k, _)| k == "PAWS_SESSION_SECRET"));
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_parent_value_is_dropped_not_panicked() {
        use std::os::unix::ffi::OsStringExt;
        let parent = vec![
            (
                std::ffi::OsString::from("PATH"),
                std::ffi::OsString::from("/usr/bin"),
            ),
            (
                std::ffi::OsString::from("HOME"),
                std::ffi::OsString::from_vec(vec![0xff, 0xfe]),
            ),
        ];
        let env = build_env(utf8_pairs(parent), &[]);
        assert!(env.iter().any(|(k, v)| k == "PATH" && v == "/usr/bin"));
        assert!(!env.iter().any(|(k, _)| k == "HOME"));
    }

    /// End to end: a real child spawned through `apply_std`
    /// sees the allowlist and the account env, and does not
    /// see a server-style variable set on this process.
    #[test]
    fn spawned_child_cannot_see_server_env() {
        std::env::set_var("PAWS_SESSION_SECRET", "must-not-leak");
        let extra = vec![(
            "ANTHROPIC_AUTH_TOKEN".to_string(),
            "account-token".to_string(),
        )];
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.arg("-c").arg("env");
        apply_std(&mut cmd, &extra);
        let out = cmd.output().expect("spawn sh");
        std::env::remove_var("PAWS_SESSION_SECRET");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains("ANTHROPIC_AUTH_TOKEN=account-token"),
            "{text}"
        );
        assert!(!text.contains("must-not-leak"), "{text}");
        assert!(!text.contains("PAWS_SESSION_SECRET"), "{text}");
    }
}
