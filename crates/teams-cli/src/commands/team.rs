use crate::output::print_json;
use anyhow::Result;
use clap::Subcommand;
use teams_api::TeamsClient;

#[derive(Debug, Subcommand)]
pub enum TeamCommand {
    /// List teams the authenticated user is a member of
    List,
    /// Get a single team by ID
    Get {
        /// Team ID (GUID)
        id: String,
    },
}

impl TeamCommand {
    pub fn is_write(&self) -> bool {
        match self {
            Self::List | Self::Get { .. } => false,
        }
    }
}

pub async fn run(command: &TeamCommand, client: &TeamsClient) -> Result<()> {
    match command {
        TeamCommand::List => {
            let page = client.joined_teams().await?;
            print_json(&page.value)?;
        }
        TeamCommand::Get { id } => {
            let team = client.team(id).await?;
            print_json(&team)?;
        }
    }
    Ok(())
}
