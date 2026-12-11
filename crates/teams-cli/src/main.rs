mod cli;
mod commands;
mod config;
mod oauth;
mod output;
mod readonly;

use crate::cli::Cli;
use crate::cli::Command;
use crate::commands::chat::ChatCommand;
use crate::commands::message::MessageCommand;
use crate::config::Config;
use anyhow::Result;
use anyhow::bail;
use clap::Parser;
use teams_api::TeamsClient;

/// Release version, set from the tag name in tag builds; `dev` otherwise.
const VERSION: &str = match option_env!("BUILD_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => "dev",
};

/// Git commit hash this binary was built from, set by `build.rs`.
const GIT_HASH: &str = env!("BUILD_GIT_HASH");

#[tokio::main]
async fn main() -> Result<()> {
    let read_only = readonly::read_only_mode()?;

    let cli = Cli::parse();

    if let Command::Auth { command } = &cli.command {
        return commands::auth::run(command).await;
    }

    if let Command::Version = &cli.command {
        println!("{VERSION} ({GIT_HASH})");
        return Ok(());
    }

    if read_only {
        let is_write = match &cli.command {
            Command::Chat { command } => matches!(command, ChatCommand::Create { .. }),
            Command::Message { command } => matches!(command, MessageCommand::Send(_)),
            _ => false,
        };
        if is_write {
            bail!("this command is not available in read-only mode (TEAMS_READONLY=1)");
        }
    }

    let mut config = Config::load()?;
    let http = reqwest::Client::new();
    let access_token = config.resolve_access_token(&http).await?;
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
