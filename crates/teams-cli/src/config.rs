use crate::oauth;
use anyhow::Context;
use anyhow::Result;
use serde::Deserialize;
use serde::Serialize;
use std::fs;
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
}

impl Config {
    fn path() -> Result<PathBuf> {
        let dir = dirs::config_dir()
            .context("could not determine config directory")?
            .join(CONFIG_DIR);
        Ok(dir.join(CONFIG_FILE))
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if !path.exists() {
            return Ok(Self::default());
        }
        let content = fs::read_to_string(&path)
            .with_context(|| format!("failed to read config at {}", path.display()))?;
        let config: Self = toml::from_str(&content).context("failed to parse config file")?;
        Ok(config)
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create config directory {}", parent.display())
            })?;
        }
        let content = toml::to_string_pretty(self).context("failed to serialize config")?;
        fs::write(&path, content)
            .with_context(|| format!("failed to write config to {}", path.display()))?;
        Ok(())
    }

    pub fn tenant(&self) -> String {
        std::env::var("TEAMS_TENANT_ID")
            .ok()
            .or_else(|| self.tenant.clone())
            .unwrap_or_else(|| oauth::DEFAULT_TENANT.to_owned())
    }

    pub fn client_id(&self) -> Result<String> {
        std::env::var("TEAMS_CLIENT_ID")
            .ok()
            .or_else(|| self.client_id.clone())
            .context("client_id not set — run `teams auth login` or set TEAMS_CLIENT_ID")
    }

    pub fn scope(&self) -> String {
        self.scope
            .clone()
            .unwrap_or_else(|| oauth::DEFAULT_SCOPES.to_owned())
    }

    fn is_expiring(&self) -> bool {
        match self.expires_at {
            Some(at) => now_secs().saturating_add(REFRESH_LEEWAY_SECS) >= at,
            None => true,
        }
    }

    pub async fn resolve_access_token(&mut self, http: &reqwest::Client) -> Result<String> {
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

        let token = oauth::refresh_token(http, &tenant, &client_id, &refresh, &scope).await?;
        self.apply_token(&token);
        self.save()?;
        Ok(self
            .access_token
            .clone()
            .expect("access token set after refresh"))
    }

    pub fn apply_token(&mut self, token: &oauth::TokenResponse) {
        self.access_token = Some(token.access_token.clone());
        if let Some(rt) = &token.refresh_token {
            self.refresh_token = Some(rt.clone());
        }
        self.expires_at = Some(now_secs().saturating_add(token.expires_in));
        if let Some(scope) = &token.scope {
            self.scope = Some(scope.clone());
        }
    }

    pub fn clear_tokens(&mut self) {
        self.access_token = None;
        self.refresh_token = None;
        self.expires_at = None;
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
