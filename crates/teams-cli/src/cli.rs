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

impl Command {
    /// Whether the command modifies Teams data and must be refused when `TEAMS_READONLY=1`.
    pub fn is_write(&self) -> bool {
        match self {
            Self::Me | Self::Version => false,
            Self::Auth { command } => command.is_write(),
            Self::Team { command } => command.is_write(),
            Self::Channel { command } => command.is_write(),
            Self::Chat { command } => command.is_write(),
            Self::Message { command } => command.is_write(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::Parser;

    fn is_write(args: &[&str]) -> bool {
        let cli =
            Cli::try_parse_from(std::iter::once("teams").chain(args.iter().copied())).unwrap();
        cli.command.is_write()
    }

    #[test]
    fn classifies_write_commands() {
        assert!(is_write(&[
            "message", "send", "--chat", "c", "--text", "hi"
        ]));
        assert!(is_write(&["chat", "create", "--type", "group"]));
    }

    #[test]
    fn classifies_read_commands() {
        assert!(!is_write(&["me"]));
        assert!(!is_write(&["version"]));
        assert!(!is_write(&["auth", "status"]));
        assert!(!is_write(&["team", "list"]));
        assert!(!is_write(&["channel", "list", "t"]));
        assert!(!is_write(&["chat", "list"]));
        assert!(!is_write(&["message", "list", "--chat", "c"]));
    }

    #[test]
    fn chat_create_rejects_meeting_type() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(std::iter::once("teams").chain(args.iter().copied()))
        };
        assert!(parse(&["chat", "create", "--type", "meeting"]).is_err());
        assert!(parse(&["chat", "list", "--type", "meeting"]).is_ok());
    }
}
