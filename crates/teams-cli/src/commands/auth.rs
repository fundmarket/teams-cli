use crate::config::Config;
use crate::oauth;
use anyhow::Context;
use anyhow::Result;
use clap::Subcommand;
use clap::builder::NonEmptyStringValueParser;
use std::time::Duration;
use std::time::Instant;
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

    let tenant = config.tenant();
    let client_id = config.client_id()?;
    let scope = config.scope();

    let http = oauth::http_client()?;
    let device = oauth::request_device_code(&http, &tenant, &client_id, &scope)
        .await
        .map_err(|err| oauth::with_consent_hint(err, &scope))?;

    eprintln!("{}", device.message);

    let deadline = Instant::now() + Duration::from_secs(device.expires_in);
    let mut interval = Duration::from_secs(device.interval.max(1));
    let token = loop {
        tokio::time::sleep(interval).await;
        match oauth::poll_for_token(&http, &tenant, &client_id, &device.device_code).await {
            Ok(token) => break token,
            Err(err)
                if oauth::is_pending(&err)
                    || oauth::is_timeout(&err)
                    || oauth::is_transient(&err) =>
            {
                if Instant::now() >= deadline {
                    return Err(err.context("device code expired before login completed"));
                }
            }
            Err(err) if oauth::is_slow_down(&err) => {
                interval += Duration::from_secs(5);
            }
            Err(err) => return Err(oauth::with_consent_hint(err, &scope)),
        }
    };

    config.apply_login(&token);
    config.save()?;

    let client = TeamsClient::new(&token.access_token)?;
    let user = client.me().await.context("failed to verify credentials")?;
    eprintln!(
        "Authenticated as {} ({})",
        user.display_name.as_deref().unwrap_or("?"),
        user.user_principal_name.as_deref().unwrap_or("?")
    );
    Ok(())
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

    let http = oauth::http_client()?;
    let token = match config.resolve_access_token(&http).await {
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
    use crate::cli::Cli;
    use clap::Parser;
    use clap::error::ErrorKind;

    #[test]
    fn login_rejects_empty_client_id_and_tenant() {
        for flag in ["--client-id", "--tenant"] {
            let err = Cli::try_parse_from(["teams", "auth", "login", flag, ""]).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::InvalidValue, "{flag}");
            assert!(Cli::try_parse_from(["teams", "auth", "login", flag, "value"]).is_ok());
        }
    }
}
