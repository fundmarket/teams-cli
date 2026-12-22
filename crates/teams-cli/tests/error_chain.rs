// Only Unix lets the environment relocate the config directory, so elsewhere these tests
// would use the real config file.
#![cfg(unix)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

const VALID_TOKEN: &str = r#"
access_token = "access"
expires_at = 9999999999
"#;

/// Runs `teams` with an unexpired token and returns stderr. The unreachable proxy keeps
/// requests off the network and makes them fail with a nested connection error.
fn stderr_without_network(name: &str, args: &[&str]) -> String {
    let home: PathBuf =
        std::env::temp_dir().join(format!("teams-cli-error-{name}-{}", std::process::id()));
    let config_home = home.join("Library/Application Support");
    fs::create_dir_all(config_home.join("teams-cli")).unwrap();
    fs::write(config_home.join("teams-cli/config.toml"), VALID_TOKEN).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_teams"))
        .args(args)
        .env_clear()
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .output()
        .unwrap();

    fs::remove_dir_all(&home).unwrap();
    String::from_utf8(output.stderr).unwrap()
}

fn assert_causes_appear_once(stderr: &str) {
    for cause in ["error sending request", "Connection refused"] {
        assert_eq!(stderr.matches(cause).count(), 1, "{cause:?} in {stderr}");
    }
}

#[test]
fn auth_status_prints_each_cause_once() {
    let stderr = stderr_without_network("status", &["auth", "status"]);
    assert!(
        stderr.contains("Token is set but failed to authenticate"),
        "{stderr}"
    );
    assert_causes_appear_once(&stderr);
}

#[test]
fn failed_command_prints_each_cause_once() {
    let stderr = stderr_without_network("me", &["me"]);
    assert!(stderr.contains("Caused by"), "{stderr}");
    assert_causes_appear_once(&stderr);
}
