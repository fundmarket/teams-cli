use crate::commands::auth::AuthCommand;
use crate::commands::channel::ChannelCommand;
use crate::commands::chat::ChatCommand;
use crate::commands::message::MessageCommand;
use crate::commands::team::TeamCommand;
use crate::version;
use clap::Parser;
use clap::Subcommand;

const AFTER_LONG_HELP: &str = r"Getting started:
  teams auth login        Sign in; interactive, the user approves a code in a browser
  teams me                Check that the session works
  teams help <command>    Show a command's options, output fields and required scope

Output:
  Teams commands print JSON to stdout: an array for `list`, an object otherwise. Fields
  the API leaves unset are omitted rather than printed as null. `auth` commands report
  in plain text on stderr; `version` prints plain text.

IDs:
  Teams, channels and chats are addressed by Microsoft Graph IDs, which come from
  `team list`, `channel list <team-id>` and `chat list`. `message` commands address a
  channel as `<team-id>:<channel-id>`. User IDs come from `teams me` and the `userId`
  of chat members.

Environment:
  TEAMS_CLIENT_ID    Client ID of the Entra app registration, for `auth login`
  TEAMS_TENANT_ID    Tenant ID or domain, for `auth login` (default: common)
  TEAMS_READONLY     Set to 1 to refuse write commands (`message send`, `chat create`)

Config file (client ID, tenant, scopes, tokens):
  macOS      ~/Library/Application Support/teams-cli/config.toml
  Linux      $XDG_CONFIG_HOME/teams-cli/config.toml, or ~/.config/teams-cli/config.toml
  Windows    %APPDATA%\teams-cli\config.toml

Errors:
  A 401 or 403 from a command while `teams me` works means the session lacks the scope
  that command needs. Each command's help names its scope, and `teams auth status`
  lists the granted scopes.";

#[derive(Debug, Parser)]
#[command(
    name = "teams",
    about = "CLI for the Microsoft Teams API",
    version = version::text(),
    after_long_help = AFTER_LONG_HELP
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the authenticated user
    ///
    /// Prints a JSON object with `id`, `displayName`, `userPrincipalName`, `mail`,
    /// `givenName`, `surname` and `jobTitle`. Requires the `User.Read` scope.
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
    use crate::version;
    use clap::CommandFactory;
    use clap::Parser;
    use clap::error::ErrorKind;

    fn is_write(args: &[&str]) -> bool {
        let cli =
            Cli::try_parse_from(std::iter::once("teams").chain(args.iter().copied())).unwrap();
        cli.command.is_write()
    }

    #[test]
    fn command_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn version_flags_print_the_version_text() {
        for flag in ["--version", "-V"] {
            let output = Cli::try_parse_from(["teams", flag]).unwrap_err();
            assert_eq!(output.kind(), ErrorKind::DisplayVersion);
            assert_eq!(output.to_string(), format!("teams {}\n", version::text()));
        }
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
    fn message_commands_reject_a_malformed_channel() {
        for channel in ["", "team", "team:", ":19:abc@thread.tacv2"] {
            for command in [
                &["teams", "message", "list"][..],
                &["teams", "message", "send", "--stdin"][..],
            ] {
                let args = command.iter().copied().chain(["--channel", channel]);
                let error = Cli::try_parse_from(args).unwrap_err();
                assert_eq!(
                    error.kind(),
                    ErrorKind::ValueValidation,
                    "{command:?} {channel:?}"
                );
            }
        }
    }

    #[test]
    fn message_commands_require_exactly_one_target() {
        for command in [
            &["teams", "message", "list"][..],
            &["teams", "message", "send", "--stdin"][..],
        ] {
            let parse =
                |target: &[&str]| Cli::try_parse_from(command.iter().chain(target).copied());
            let missing = parse(&[]).unwrap_err();
            assert_eq!(missing.kind(), ErrorKind::MissingRequiredArgument);
            let both = parse(&["--channel", "t:c", "--chat", "c"]).unwrap_err();
            assert_eq!(both.kind(), ErrorKind::ArgumentConflict);
            assert!(parse(&["--channel", "t:c"]).is_ok());
            assert!(parse(&["--chat", "c"]).is_ok());
        }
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
