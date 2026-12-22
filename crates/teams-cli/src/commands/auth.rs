use crate::config::Config;
use crate::oauth;
use crate::oauth::Clock;
use crate::oauth::OAuthClient;
use crate::oauth::SystemClock;
use crate::oauth::TokenResponse;
use anyhow::Context;
use anyhow::Result;
use clap::Subcommand;
use clap::builder::NonEmptyStringValueParser;
use teams_api::TeamsClient;

#[derive(Debug, Subcommand)]
pub enum AuthCommand {
    /// Authenticate via OAuth 2.0 device authorization flow
    ///
    /// Interactive: prints a code and a URL on stderr, then waits until the user enters the
    /// code in a browser and approves, or the code expires. Saves the client ID, tenant,
    /// scopes and tokens to the config file; later commands refresh the access token
    /// automatically.
    ///
    /// An empty `TEAMS_CLIENT_ID` or `TEAMS_TENANT_ID` counts as unset.
    ///
    /// The default scopes include `ChannelMessage.Read.All`, which requires tenant admin
    /// consent. On tenants where it has not been granted, login fails with a hint showing the
    /// `--scope` value without it; `message list --channel` is then unavailable. If there is
    /// no smaller set to suggest, the hint asks for a tenant admin's approval instead.
    #[command(after_long_help = format!("Default scopes:\n  {}", oauth::DEFAULT_SCOPES))]
    Login {
        /// Client ID of the Azure AD app registration (overrides config / `TEAMS_CLIENT_ID`)
        #[arg(long, value_parser = NonEmptyStringValueParser::new())]
        client_id: Option<String>,
        /// Tenant ID or domain (default: "common"; overrides config / `TEAMS_TENANT_ID`)
        #[arg(long, value_parser = NonEmptyStringValueParser::new())]
        tenant: Option<String>,
        /// Scopes to request instead of the defaults (space-separated); reused on token refresh until the next login
        #[arg(long)]
        scope: Option<String>,
    },
    /// Remove stored credentials
    ///
    /// Clears the tokens and granted scopes from the config file; the client ID, tenant and
    /// requested scopes are kept for the next `auth login`.
    Logout,
    /// Show current authentication status
    ///
    /// Refreshes the access token if needed, then prints the authenticated user and the
    /// granted scopes as plain text on stderr. Exits successfully even when not
    /// authenticated, so read the message rather than the exit code.
    Status,
}

impl AuthCommand {
    /// Auth commands only change local credentials, never Teams data.
    pub fn is_write(&self) -> bool {
        match self {
            Self::Login { .. } | Self::Logout | Self::Status => false,
        }
    }
}

pub async fn run(command: &AuthCommand) -> Result<()> {
    match command {
        AuthCommand::Login {
            client_id,
            tenant,
            scope,
        } => login(client_id.as_deref(), tenant.as_deref(), scope.as_deref()).await,
        AuthCommand::Logout => logout(),
        AuthCommand::Status => status().await,
    }
}

async fn login(
    cli_client_id: Option<&str>,
    cli_tenant: Option<&str>,
    cli_scope: Option<&str>,
) -> Result<()> {
    let mut config = Config::load()?;

    config.resolve_login(cli_client_id, cli_tenant, |name| std::env::var(name).ok())?;
    config.scope = cli_scope.map(str::to_owned);

    let oauth = OAuthClient::new()?;
    let token = authenticate(&mut config, &oauth, &SystemClock).await?;

    let client = TeamsClient::new(&token.access_token)?;
    let user = client.me().await.context("failed to verify credentials")?;
    eprintln!(
        "Authenticated as {} ({})",
        user.display_name.as_deref().unwrap_or("?"),
        user.user_principal_name.as_deref().unwrap_or("?")
    );
    Ok(())
}

/// Runs the device code flow with the settings in `config` and saves the new tokens to it.
async fn authenticate(
    config: &mut Config,
    oauth: &OAuthClient,
    clock: &impl Clock,
) -> Result<TokenResponse> {
    let tenant = config.tenant();
    let client_id = config.client_id()?;
    let scope = config.scope();

    let device = oauth
        .request_device_code(&tenant, &client_id, &scope)
        .await
        .map_err(|err| oauth::with_consent_hint(err, &scope))?;

    eprintln!("{}", device.message);

    let token = oauth
        .wait_for_token(&tenant, &client_id, &device, clock)
        .await
        .map_err(|err| oauth::with_consent_hint(err, &scope))?;

    config.apply_login(&token);
    config.save()?;
    Ok(token)
}

fn logout() -> Result<()> {
    let mut config = Config::load()?;
    config.clear_tokens();
    config.save()?;
    eprintln!("Logged out.");
    Ok(())
}

async fn status() -> Result<()> {
    let mut config = Config::load()?;
    if config.access_token.is_none() {
        eprintln!("Not authenticated. Run `teams auth login`.");
        return Ok(());
    }

    let oauth = OAuthClient::new()?;
    let token = match config.resolve_access_token(&oauth).await {
        Ok(t) => t,
        Err(err) => {
            eprintln!("Token present but unusable: {err:#}");
            return Ok(());
        }
    };

    let client = match TeamsClient::new(&token) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Token present but unusable: {err}");
            return Ok(());
        }
    };
    match client.me().await {
        Ok(user) => {
            eprintln!(
                "Authenticated as {} ({})",
                user.display_name.as_deref().unwrap_or("?"),
                user.user_principal_name.as_deref().unwrap_or("?")
            );
            if let Some(granted) = &config.granted_scope {
                eprintln!("Granted scopes: {granted}");
            }
        }
        Err(err) => eprintln!(
            "Token is set but failed to authenticate: {:#}",
            anyhow::Error::from(err)
        ),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Cli;
    use crate::oauth::tests::FakeClock;
    use clap::Parser;
    use clap::error::ErrorKind;
    use serde_json::json;
    use std::fs;
    use wiremock::Mock;
    use wiremock::MockServer;
    use wiremock::ResponseTemplate;
    use wiremock::matchers::body_string_contains;
    use wiremock::matchers::method;
    use wiremock::matchers::path;

    async fn mount(server: &MockServer, endpoint: &str, body: &str, response: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path(format!("/tenant/oauth2/v2.0/{endpoint}")))
            .and(body_string_contains("client_id=client"))
            .and(body_string_contains(body))
            .respond_with(response)
            .up_to_n_times(1)
            .expect(1)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn login_waits_for_approval_and_saves_the_tokens() {
        let server = MockServer::start().await;
        let device = json!({
            "device_code": "device",
            "expires_in": 900,
            "interval": 5,
            "message": "enter the code",
        });
        let pending = json!({"error": "authorization_pending"});
        let token = json!({
            "access_token": "new-access",
            "refresh_token": "new-refresh",
            "expires_in": 3600,
            "scope": "User.Read",
        });
        let ok = ResponseTemplate::new(200);
        let bad_request = ResponseTemplate::new(400);
        mount(
            &server,
            "devicecode",
            "scope=User.Read",
            ok.clone().set_body_json(device),
        )
        .await;
        mount(
            &server,
            "token",
            "device_code=device",
            bad_request.set_body_json(pending),
        )
        .await;
        mount(
            &server,
            "token",
            "device_code=device",
            ok.set_body_json(token),
        )
        .await;

        let dir = std::env::temp_dir().join(format!("teams-cli-login-{}", std::process::id()));
        let file = dir.join("config.toml");
        let mut config = Config::load_from(file.clone()).unwrap();
        config.tenant = Some("tenant".to_owned());
        config.client_id = Some("client".to_owned());
        config.scope = Some("User.Read".to_owned());
        config.refresh_token = Some("old-refresh".to_owned());

        let oauth = OAuthClient::with_base_url(&server.uri()).unwrap();
        let clock = FakeClock::new();
        authenticate(&mut config, &oauth, &clock).await.unwrap();

        let saved = Config::load_from(file).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(*clock.sleeps.borrow(), [5, 5]);
        assert_eq!(saved.client_id.as_deref(), Some("client"));
        assert_eq!(saved.access_token.as_deref(), Some("new-access"));
        assert_eq!(saved.refresh_token.as_deref(), Some("new-refresh"));
        assert_eq!(saved.granted_scope.as_deref(), Some("User.Read"));
    }

    #[test]
    fn login_rejects_empty_client_id_and_tenant() {
        for flag in ["--client-id", "--tenant"] {
            let err = Cli::try_parse_from(["teams", "auth", "login", flag, ""]).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::InvalidValue, "{flag}");
            assert!(Cli::try_parse_from(["teams", "auth", "login", flag, "value"]).is_ok());
        }
    }
}
