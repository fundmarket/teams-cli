mod cli;
mod commands;
mod config;
mod oauth;
mod output;
mod readonly;
mod version;

use crate::cli::Cli;
use crate::cli::Command;
use crate::config::Config;
use crate::oauth::OAuthClient;
use anyhow::Result;
use anyhow::bail;
use clap::Parser;
use teams_api::TeamsClient;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    if cli.command.is_write() && readonly::read_only_mode()? {
        bail!("this command is not available in read-only mode (TEAMS_READONLY=1)");
    }

    if let Command::Auth { command } = &cli.command {
        return commands::auth::run(command).await;
    }

    if let Command::Version = &cli.command {
        return output::print_line(version::text());
    }

    let mut config = Config::load()?;
    let oauth = OAuthClient::new()?;
    let access_token = config.resolve_access_token(&oauth).await?;
    let client = TeamsClient::new(&access_token)?;

    match &cli.command {
        Command::Me => commands::me::run(&client).await,
        Command::Team { command } => commands::team::run(command, &client).await,
        Command::Channel { command } => commands::channel::run(command, &client).await,
        Command::Chat { command } => commands::chat::run(command, &client).await,
        Command::Message { command } => commands::message::run(command, &client).await,
        Command::Auth { .. } | Command::Version => unreachable!(),
    }
}
