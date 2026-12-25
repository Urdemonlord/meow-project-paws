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
//! settings) plus the per-user account env the caller passes
//! in `extra_env` (that user's own AI credentials, injected
//! for that agent only). Server keys are refused even when
//! they arrive through `extra_env`, so a caller bug cannot
//! re-open the hole.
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
    let mut out: Vec<(String, String)> = Vec::new();
    for (key, value) in parent {
        if ALLOWLIST.contains(&key.as_str()) && !is_server_key(&key) {
            out.push((key, value));
        }
    }
    for (key, value) in extra_env {
        if is_server_key(key) {
            continue;
        }
        out.retain(|(k, _)| k != key);
        out.push((key.clone(), value.clone()));
    }
    out
}

/// The child env for this server process plus `extra_env`.
pub fn child_env(extra_env: &[(String, String)]) -> Vec<(String, String)> {
    build_env(std::env::vars(), extra_env)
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
