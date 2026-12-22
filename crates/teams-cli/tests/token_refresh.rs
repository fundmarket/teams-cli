// Only Unix lets the environment relocate the config directory, so elsewhere these tests
// would use the real config file.
#![cfg(unix)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

const EXPIRED_TOKENS: &str = r#"
access_token = "access"
refresh_token = "refresh"
expires_at = 1
"#;

/// Runs `teams me` with the given config while `TEAMS_CLIENT_ID` and `TEAMS_TENANT_ID` are
/// set, and returns stderr. The unreachable proxy keeps requests off the network.
fn failed_me(name: &str, config: &str) -> String {
    let home: PathBuf =
        std::env::temp_dir().join(format!("teams-cli-refresh-{name}-{}", std::process::id()));
    let config_home = home.join("Library/Application Support");
    fs::create_dir_all(config_home.join("teams-cli")).unwrap();
    fs::write(config_home.join("teams-cli/config.toml"), config).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_teams"))
        .arg("me")
        .env_clear()
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .env("TEAMS_CLIENT_ID", "env-client")
        .env("TEAMS_TENANT_ID", "env-tenant")
        .output()
        .unwrap();

    fs::remove_dir_all(&home).unwrap();
    assert!(!output.status.success());
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn refresh_does_not_take_the_client_id_from_the_environment() {
    let stderr = failed_me("client", EXPIRED_TOKENS);
    assert!(stderr.contains("no client ID saved"), "{stderr}");
}

#[test]
fn refresh_uses_the_saved_tenant_over_the_environment() {
    let config = format!("client_id = \"saved-client\"\ntenant = \"saved-tenant\"{EXPIRED_TOKENS}");
    let stderr = failed_me("tenant", &config);
    assert!(stderr.contains("/saved-tenant/"), "{stderr}");
}

#[test]
fn refresh_without_a_saved_tenant_uses_the_default() {
    let config = format!("client_id = \"saved-client\"{EXPIRED_TOKENS}");
    let stderr = failed_me("default-tenant", &config);
    assert!(stderr.contains("/common/"), "{stderr}");
}
