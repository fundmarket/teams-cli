use crate::output::print_json;
use anyhow::Result;
use clap::Subcommand;
use teams_api::TeamsClient;

#[derive(Debug, Subcommand)]
pub enum ChannelCommand {
    /// List channels in a team
    List {
        /// Team ID (GUID)
        team_id: String,
    },
    /// Get a single channel by ID
    Get {
        /// Team ID (GUID)
        team_id: String,
        /// Channel ID
        channel_id: String,
    },
}

impl ChannelCommand {
    pub fn is_write(&self) -> bool {
        match self {
            Self::List { .. } | Self::Get { .. } => false,
        }
    }
}

pub async fn run(command: &ChannelCommand, client: &TeamsClient) -> Result<()> {
    match command {
        ChannelCommand::List { team_id } => {
            let page = client.channels(team_id).await?;
            print_json(&page.value)?;
        }
        ChannelCommand::Get {
            team_id,
            channel_id,
        } => {
            let channel = client.channel(team_id, channel_id).await?;
            print_json(&channel)?;
        }
    }
    Ok(())
}
