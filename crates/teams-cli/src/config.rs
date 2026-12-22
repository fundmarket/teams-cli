use crate::oauth;
use crate::oauth::OAuthClient;
use anyhow::Context;
use anyhow::Result;
use serde::Deserialize;
use serde::Serialize;
use std::fs;
use std::fs::OpenOptions;
use std::io;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

const CONFIG_DIR: &str = "teams-cli";
const CONFIG_FILE: &str = "config.toml";
const REFRESH_LEEWAY_SECS: u64 = 60;

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Config {
    pub tenant: Option<String>,
    pub client_id: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub expires_at: Option<u64>,
    pub scope: Option<String>,
    pub granted_scope: Option<String>,
    /// The file this was loaded from, which `save` writes back to.
    #[serde(skip)]
    path: PathBuf,
}

impl Config {
    fn default_path() -> Result<PathBuf> {
        let dir = dirs::config_dir()
            .context("could not determine config directory")?
            .join(CONFIG_DIR);
        Ok(dir.join(CONFIG_FILE))
    }

    pub fn load() -> Result<Self> {
        Self::load_from(Self::default_path()?)
    }

    pub fn load_from(path: PathBuf) -> Result<Self> {
        let content = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Self {
                    path,
                    ..Self::default()
                });
            }
            Err(e) => {
                return Err(e)
                    .with_context(|| format!("failed to read config at {}", path.display()));
            }
        };
        let config: Self = toml::from_str(&content).context("failed to parse config file")?;
        Ok(Self { path, ..config })
    }

    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create config directory {}", parent.display())
            })?;
        }
        let content = toml::to_string_pretty(self).context("failed to serialize config")?;
        let target = fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
        write_private(&target, &content)
            .with_context(|| format!("failed to write config to {}", target.display()))?;
        Ok(())
    }

    /// Sets the client ID and tenant to use for a login: flag, then environment, then the
    /// saved value. `env` looks up an environment variable; an empty one counts as unset.
    pub fn resolve_login(
        &mut self,
        client_id: Option<&str>,
        tenant: Option<&str>,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<()> {
        let client_id = resolve(client_id, env("TEAMS_CLIENT_ID"), self.client_id.as_deref())
            .context(
                "client_id not set — pass --client-id, set TEAMS_CLIENT_ID, or put it in the config file",
            )?;
        let tenant = resolve(tenant, env("TEAMS_TENANT_ID"), self.tenant.as_deref())
            .unwrap_or_else(|| oauth::DEFAULT_TENANT.to_owned());
        self.client_id = Some(client_id);
        self.tenant = Some(tenant);
        Ok(())
    }

    pub fn tenant(&self) -> String {
        self.tenant
            .clone()
            .unwrap_or_else(|| oauth::DEFAULT_TENANT.to_owned())
    }

    /// The saved client ID. A refresh token only works with the client it was issued to, so
    /// the environment is not consulted.
    pub fn client_id(&self) -> Result<String> {
        self.client_id.clone().context(
            "no client ID saved in the config file — run `teams auth login` with --client-id or TEAMS_CLIENT_ID set",
        )
    }

    pub fn scope(&self) -> String {
        self.scope
            .clone()
            .unwrap_or_else(|| oauth::DEFAULT_SCOPES.to_owned())
    }

    fn is_expiring(&self) -> bool {
        self.is_expiring_at(now_secs())
    }

    fn is_expiring_at(&self, now: u64) -> bool {
        match self.expires_at {
            Some(at) => now.saturating_add(REFRESH_LEEWAY_SECS) >= at,
            None => true,
        }
    }

    pub async fn resolve_access_token(&mut self, oauth: &OAuthClient) -> Result<String> {
        let access = self
            .access_token
            .as_deref()
            .context("not authenticated — run `teams auth login`")?;

        if !self.is_expiring() {
            return Ok(access.to_owned());
        }

        let refresh = self.refresh_token.clone().context(
            "access token expired and no refresh token available — run `teams auth login`",
        )?;
        let tenant = self.tenant();
        let client_id = self.client_id()?;
        let scope = self.scope();

        let token = oauth
            .refresh_token(&tenant, &client_id, &refresh, &scope)
            .await?;
        self.apply_token(&token);
        self.save()?;
        Ok(self
            .access_token
            .clone()
            .expect("access token set after refresh"))
    }

    /// Replaces all stored tokens. A login without `offline_access` returns no refresh token,
    /// and one from an earlier login may belong to a different client.
    pub fn apply_login(&mut self, token: &oauth::TokenResponse) {
        self.clear_tokens();
        self.apply_token(token);
    }

    fn apply_token(&mut self, token: &oauth::TokenResponse) {
        self.access_token = Some(token.access_token.clone());
        if let Some(rt) = &token.refresh_token {
            self.refresh_token = Some(rt.clone());
        }
        self.expires_at = Some(now_secs().saturating_add(token.expires_in));
        self.granted_scope.clone_from(&token.scope);
    }

    pub fn clear_tokens(&mut self) {
        self.access_token = None;
        self.refresh_token = None;
        self.expires_at = None;
        self.granted_scope = None;
    }
}

fn resolve(flag: Option<&str>, env: Option<String>, config: Option<&str>) -> Option<String> {
    flag.map(str::to_owned)
        .or(env.filter(|value| !value.is_empty()))
        .or_else(|| config.map(str::to_owned))
}

/// Replaces `path` atomically with an owner-only file so concurrent writers
/// never leave a truncated config and tokens are not readable by other users.
fn write_private(path: &Path, content: &str) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "config path has no file name"))?
        .to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let result = write_new(&tmp, content).and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn write_new(path: &Path, content: &str) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use serde_json::json;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use wiremock::Mock;
    use wiremock::MockServer;
    use wiremock::ResponseTemplate;
    use wiremock::matchers::body_string_contains;
    use wiremock::matchers::method;
    use wiremock::matchers::path;

    const NOW: u64 = 1_700_000_000;

    fn expiring_at(expires_at: Option<u64>, now: u64) -> bool {
        Config {
            expires_at,
            ..Config::default()
        }
        .is_expiring_at(now)
    }

    #[test]
    fn missing_expiry_counts_as_expiring() {
        assert!(expiring_at(None, NOW));
    }

    #[test]
    fn past_expiry_counts_as_expiring() {
        assert!(expiring_at(Some(NOW - 1), NOW));
    }

    #[test]
    fn expiry_within_leeway_counts_as_expiring() {
        assert!(expiring_at(Some(NOW + 1), NOW));
        assert!(expiring_at(Some(NOW + REFRESH_LEEWAY_SECS), NOW));
    }

    #[test]
    fn expiry_beyond_leeway_is_not_expiring() {
        assert!(!expiring_at(Some(NOW + REFRESH_LEEWAY_SECS + 1), NOW));
        assert!(!expiring_at(Some(NOW + 3600), NOW));
    }

    #[test]
    fn leeway_saturates_near_u64_max() {
        assert!(expiring_at(Some(u64::MAX), u64::MAX - 1));
    }

    #[test]
    fn apply_token_keeps_requested_scope_and_records_granted_scope() {
        let mut config = Config {
            scope: Some("User.Read offline_access".to_owned()),
            ..Config::default()
        };
        config.apply_token(&oauth::TokenResponse {
            access_token: "access".to_owned(),
            refresh_token: None,
            expires_in: 3600,
            scope: Some("User.Read".to_owned()),
        });
        assert_eq!(config.scope.as_deref(), Some("User.Read offline_access"));
        assert_eq!(config.granted_scope.as_deref(), Some("User.Read"));
    }

    #[test]
    fn only_a_login_drops_the_previous_refresh_token() {
        let token = oauth::TokenResponse {
            access_token: "new".to_owned(),
            refresh_token: None,
            expires_in: 3600,
            scope: None,
        };
        let mut config = Config {
            refresh_token: Some("old".to_owned()),
            ..Config::default()
        };
        config.apply_token(&token);
        assert_eq!(config.refresh_token.as_deref(), Some("old"));
        config.apply_login(&token);
        assert_eq!(config.refresh_token, None);
        assert_eq!(config.access_token.as_deref(), Some("new"));
    }

    /// Refreshes an expired token against a server returning `response`, and returns the
    /// config as saved on disk.
    async fn refresh(name: &str, response: Value) -> Config {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/tenant/oauth2/v2.0/token"))
            .and(body_string_contains("grant_type=refresh_token"))
            .and(body_string_contains("client_id=client"))
            .and(body_string_contains("refresh_token=old-refresh"))
            .and(body_string_contains("scope=User.Read"))
            .respond_with(ResponseTemplate::new(200).set_body_json(response))
            .expect(1)
            .mount(&server)
            .await;

        let dir = std::env::temp_dir().join(format!("teams-cli-{name}-{}", std::process::id()));
        let file = dir.join("config.toml");
        let mut config = Config {
            tenant: Some("tenant".to_owned()),
            client_id: Some("client".to_owned()),
            access_token: Some("old-access".to_owned()),
            refresh_token: Some("old-refresh".to_owned()),
            expires_at: Some(1),
            scope: Some("User.Read".to_owned()),
            ..Config::load_from(file.clone()).unwrap()
        };
        let oauth = OAuthClient::with_base_url(&server.uri()).unwrap();
        for _ in 0..2 {
            let access = config.resolve_access_token(&oauth).await.unwrap();
            assert_eq!(access, "new-access");
        }

        let saved = Config::load_from(file).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        saved
    }

    #[tokio::test]
    async fn refresh_saves_the_new_tokens() {
        let before = now_secs();
        let saved = refresh(
            "refresh-rotated",
            json!({
                "access_token": "new-access",
                "refresh_token": "new-refresh",
                "expires_in": 3600,
                "scope": "User.Read",
            }),
        )
        .await;
        assert_eq!(saved.access_token.as_deref(), Some("new-access"));
        assert_eq!(saved.refresh_token.as_deref(), Some("new-refresh"));
        assert_eq!(saved.granted_scope.as_deref(), Some("User.Read"));
        assert!(saved.expires_at.unwrap() >= before + 3600);
    }

    #[tokio::test]
    async fn refresh_without_a_new_refresh_token_keeps_the_old_one() {
        let saved = refresh(
            "refresh-kept",
            json!({"access_token": "new-access", "expires_in": 3600}),
        )
        .await;
        assert_eq!(saved.access_token.as_deref(), Some("new-access"));
        assert_eq!(saved.refresh_token.as_deref(), Some("old-refresh"));
    }

    #[test]
    fn flag_overrides_env_and_config() {
        assert_eq!(
            resolve(Some("flag"), Some("env".to_owned()), Some("config")).as_deref(),
            Some("flag")
        );
    }

    #[test]
    fn env_overrides_config() {
        assert_eq!(
            resolve(None, Some("env".to_owned()), Some("config")).as_deref(),
            Some("env")
        );
    }

    #[test]
    fn config_is_used_without_flag_or_env() {
        assert_eq!(
            resolve(None, None, Some("config")).as_deref(),
            Some("config")
        );
        assert_eq!(resolve(None, None, None), None);
    }

    #[test]
    fn login_saves_client_id_and_tenant_from_the_environment() {
        let mut config = Config {
            client_id: Some("old-client".to_owned()),
            tenant: Some("old-tenant".to_owned()),
            ..Config::default()
        };
        config
            .resolve_login(None, None, |name| Some(format!("env:{name}")))
            .unwrap();
        assert_eq!(config.client_id.as_deref(), Some("env:TEAMS_CLIENT_ID"));
        assert_eq!(config.tenant.as_deref(), Some("env:TEAMS_TENANT_ID"));
    }

    #[test]
    fn login_saves_flags_over_the_environment() {
        let mut config = Config::default();
        config
            .resolve_login(Some("client"), Some("tenant"), |_| Some("env".to_owned()))
            .unwrap();
        assert_eq!(config.client_id.as_deref(), Some("client"));
        assert_eq!(config.tenant.as_deref(), Some("tenant"));
    }

    #[test]
    fn login_requires_a_client_id_and_defaults_the_tenant() {
        let mut config = Config::default();
        assert!(config.resolve_login(None, None, |_| None).is_err());
        config
            .resolve_login(Some("client"), None, |_| None)
            .unwrap();
        assert_eq!(config.tenant.as_deref(), Some("common"));
    }

    #[test]
    fn login_ignores_empty_environment_variables() {
        let empty = |_: &str| Some(String::new());

        let mut saved = Config {
            client_id: Some("saved-client".to_owned()),
            tenant: Some("saved-tenant".to_owned()),
            ..Config::default()
        };
        saved.resolve_login(None, None, empty).unwrap();
        assert_eq!(saved.client_id.as_deref(), Some("saved-client"));
        assert_eq!(saved.tenant.as_deref(), Some("saved-tenant"));

        let mut unsaved = Config::default();
        let err = unsaved.resolve_login(None, None, empty).unwrap_err();
        assert!(err.to_string().contains("client_id not set"), "{err}");
        unsaved.resolve_login(Some("client"), None, empty).unwrap();
        assert_eq!(unsaved.tenant.as_deref(), Some("common"));
    }

    #[cfg(unix)]
    #[test]
    fn write_private_replaces_file_with_owner_only_permissions() {
        let dir = std::env::temp_dir().join(format!("teams-cli-config-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

        write_private(&path, "new").unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
