use crate::output::print_json;
use anyhow::Result;
use clap::Subcommand;
use teams_api::TeamsClient;

const CHANNEL_LIST_EXAMPLES: &str = r#"Examples:
# Find a channel by name, then read its latest messages
channel_id=$(teams channel list <team-id> | jq -r '.[] | select(.displayName == "General") | .id')
teams message list --channel "<team-id>:$channel_id" --top 20"#;

#[derive(Debug, Subcommand)]
pub enum ChannelCommand {
    /// List channels in a team
    ///
    /// Prints a JSON array of channels with `id`, `displayName`, `description`,
    /// `membershipType`, `webUrl` and `email`. All pages are followed. Requires the
    /// `Channel.ReadBasic.All` scope.
    #[command(after_long_help = CHANNEL_LIST_EXAMPLES)]
    List {
        /// Team ID (GUID)
        team_id: String,
    },
    /// Get a single channel by ID
    ///
    /// Prints a JSON object with `id`, `displayName`, `description`, `membershipType`,
    /// `webUrl` and `email`. Requires the `Channel.ReadBasic.All` scope.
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
            print_json(&client.collect_pages(page).await?)?;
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
