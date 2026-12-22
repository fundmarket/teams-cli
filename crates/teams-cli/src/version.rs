use std::sync::LazyLock;

/// Release version, set from the tag name in tag builds; `dev` otherwise.
const VERSION: &str = match option_env!("BUILD_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => "dev",
};

/// Git commit hash this binary was built from, set by `build.rs`.
const GIT_HASH: &str = env!("BUILD_GIT_HASH");

static TEXT: LazyLock<String> = LazyLock::new(|| format!("{VERSION} ({GIT_HASH})"));

/// The release version and commit hash, as printed by `teams version` and `--version`.
pub fn text() -> &'static str {
    &TEXT
}
