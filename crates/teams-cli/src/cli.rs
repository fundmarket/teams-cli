use crate::commands::auth::AuthCommand;
use crate::commands::channel::ChannelCommand;
use crate::commands::chat::ChatCommand;
use crate::commands::message::MessageCommand;
use crate::commands::team::TeamCommand;
use clap::Parser;
use clap::Subcommand;

#[derive(Debug, Parser)]
#[command(name = "teams", about = "CLI for the Microsoft Teams API")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the authenticated user
    Me,
    /// Manage authentication
    Auth {
        #[command(subcommand)]
        command: AuthCommand,
    },
    /// Manage teams
    Team {
        #[command(subcommand)]
        command: TeamCommand,
    },
    /// Manage channels
    Channel {
        #[command(subcommand)]
        command: ChannelCommand,
    },
    /// Manage chats
    Chat {
        #[command(subcommand)]
        command: ChatCommand,
    },
    /// Manage messages
    Message {
        #[command(subcommand)]
        command: MessageCommand,
    },
    /// Print the release version (or `dev`) and the git commit hash this binary was built from
    Version,
}
