// Only Unix lets the environment relocate the config directory, so elsewhere these tests
// would use the real config file.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;
use std::process::Command;

#[test]
fn inaccessible_config_is_not_reported_as_logged_out() {
    let home = std::env::temp_dir().join(format!("teams-cli-config-access-{}", std::process::id()));
    let config_home = home.join("Library/Application Support");
    let config_dir = config_home.join("teams-cli");
    fs::create_dir_all(&config_home).unwrap();
    // A symlink loop is inaccessible to every user; root ignores permission bits.
    symlink(&config_dir, &config_dir).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_teams"))
        .arg("me")
        .env_clear()
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .output()
        .unwrap();

    fs::remove_dir_all(&home).unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    let path = config_dir.join("config.toml");
    let expected = format!("failed to read config at {}", path.display());
    assert!(stderr.contains(&expected), "{stderr}");
    assert!(!stderr.contains("not authenticated"), "{stderr}");
}
