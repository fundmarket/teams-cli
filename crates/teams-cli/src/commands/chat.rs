use crate::output::print_json;
use anyhow::Result;
use anyhow::bail;
use clap::Subcommand;
use clap::ValueEnum;
use std::collections::HashSet;
use teams_api::TeamsClient;

const CHAT_LIST_EXAMPLES: &str = r#"Examples:
# Find the 1:1 chat with someone by name
teams chat list --type oneOnOne --all \
  | jq -r '.[] | select(.members[].displayName == "Bob Smith") | .id' | head -1

# The 10 group chats with the most recent messages, with their topics
teams chat list --type group --top 10 | jq -r '.[] | "\(.id) \(.topic // "")"'"#;

const CHAT_CREATE_EXAMPLES: &str = r#"Examples:
# 1:1 chat with a user; returns the existing chat if there is one
teams chat create --type oneOnOne --with <user-id>

# Group chat with two other users
teams chat create --type group --with <user-id> --with <user-id>"#;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ChatType {
    #[value(name = "oneOnOne")]
    OneOnOne,
    #[value(name = "group")]
    Group,
    #[value(name = "meeting")]
    Meeting,
}

impl ChatType {
    fn as_graph(self) -> &'static str {
        match self {
            Self::OneOnOne => "oneOnOne",
            Self::Group => "group",
            Self::Meeting => "meeting",
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum NewChatType {
    #[value(name = "oneOnOne")]
    OneOnOne,
    #[value(name = "group")]
    Group,
}

impl NewChatType {
    fn as_graph(self) -> &'static str {
        match self {
            Self::OneOnOne => "oneOnOne",
            Self::Group => "group",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum ChatCommand {
    /// List chats the authenticated user is part of
    ///
    /// Prints a JSON array of chats with `id`, `topic`, `chatType`, `webUrl`,
    /// `createdDateTime`, `lastUpdatedDateTime` and `members`. Each member has `id`,
    /// `displayName`, `email`, `userId`, `tenantId` and `roles`. Without `--all`, only the
    /// first page is returned. Requires the `Chat.Read` scope.
    ///
    /// Chats are ordered by their last message, newest first. `lastUpdatedDateTime` is when
    /// the chat was renamed or its members last changed, not when the last message was sent.
    ///
    /// Graph returns at most 25 members when listing chats, so `members` can be incomplete.
    /// Nothing in the output marks this.
    #[command(after_long_help = CHAT_LIST_EXAMPLES)]
    List {
        /// Filter by chat type
        #[arg(long = "type", value_name = "TYPE")]
        chat_type: Option<ChatType>,
        /// Maximum number of chats per page (Graph $top)
        #[arg(long)]
        top: Option<u32>,
        /// Follow @odata.nextLink and return all pages concatenated
        #[arg(long, default_value_t = false)]
        all: bool,
    },
    /// Get a single chat by ID
    ///
    /// Prints a JSON object with the same fields as `chat list`, members included. Requires
    /// the `Chat.Read` scope.
    ///
    /// Graph documents the limit of 25 members only for `chat list`; it may apply here too.
    Get {
        /// Chat ID
        id: String,
    },
    /// Create a chat including the authenticated user
    ///
    /// Write command, refused when `TEAMS_READONLY=1`. The authenticated user is always added
    /// as an owner; repeated `--with` IDs and the user's own ID are dropped. `--type oneOnOne`
    /// needs exactly one `--with` user other than yourself; use `--type group` for more.
    /// Meeting chats can't be created this way; they come from online meetings. Prints the
    /// created chat as a JSON object. Requires the `Chat.Create` scope.
    #[command(after_long_help = CHAT_CREATE_EXAMPLES)]
    Create {
        /// Chat type to create (meeting chats are created by online meetings)
        #[arg(long = "type", value_name = "TYPE")]
        chat_type: NewChatType,
        /// Additional user IDs to include alongside the authenticated user
        #[arg(long = "with", value_name = "USER_ID")]
        with: Vec<String>,
    },
}

impl ChatCommand {
    pub fn is_write(&self) -> bool {
        match self {
            Self::List { .. } | Self::Get { .. } => false,
            Self::Create { .. } => true,
        }
    }
}

pub async fn run(command: &ChatCommand, client: &TeamsClient) -> Result<()> {
    match command {
        ChatCommand::List {
            chat_type,
            top,
            all,
        } => {
            let page = client
                .chats(chat_type.map(ChatType::as_graph), *top)
                .await?;
            if *all {
                print_json(&client.collect_pages(page).await?)?;
            } else {
                print_json(&page.value)?;
            }
        }
        ChatCommand::Get { id } => {
            let chat = client.chat(id).await?;
            print_json(&chat)?;
        }
        ChatCommand::Create { chat_type, with } => {
            let me = client.me().await?;
            let members = chat_members(*chat_type, &me.id, with)?;
            let chat = client.create_chat(chat_type.as_graph(), &members).await?;
            print_json(&chat)?;
        }
    }
    Ok(())
}

fn chat_members<'a>(
    chat_type: NewChatType,
    me: &'a str,
    with: &'a [String],
) -> Result<Vec<&'a str>> {
    let mut seen = HashSet::new();
    let members: Vec<&str> = std::iter::once(me)
        .chain(with.iter().map(String::as_str))
        .filter(|id| seen.insert(*id))
        .collect();
    if matches!(chat_type, NewChatType::OneOnOne) && members.len() != 2 {
        bail!(
            "--type oneOnOne requires exactly 2 distinct members (you and one other user); pass exactly one --with <user-id> other than your own"
        );
    }
    Ok(members)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn group_members_are_deduplicated_in_order() {
        let with = ids(&["b", "me", "c", "b"]);
        let members = chat_members(NewChatType::Group, "me", &with).unwrap();
        assert_eq!(members, vec!["me", "b", "c"]);
    }

    #[test]
    fn group_allows_only_the_authenticated_user() {
        let members = chat_members(NewChatType::Group, "me", &[]).unwrap();
        assert_eq!(members, vec!["me"]);
    }

    #[test]
    fn one_on_one_with_one_other_user() {
        let with = ids(&["b"]);
        let members = chat_members(NewChatType::OneOnOne, "me", &with).unwrap();
        assert_eq!(members, vec!["me", "b"]);
    }

    #[test]
    fn one_on_one_ignores_duplicates_of_the_other_user() {
        let with = ids(&["b", "b", "me"]);
        let members = chat_members(NewChatType::OneOnOne, "me", &with).unwrap();
        assert_eq!(members, vec!["me", "b"]);
    }

    #[test]
    fn one_on_one_rejects_no_other_user() {
        assert!(chat_members(NewChatType::OneOnOne, "me", &[]).is_err());
        let with = ids(&["me"]);
        assert!(chat_members(NewChatType::OneOnOne, "me", &with).is_err());
    }

    #[test]
    fn one_on_one_rejects_more_than_one_other_user() {
        let with = ids(&["b", "c"]);
        assert!(chat_members(NewChatType::OneOnOne, "me", &with).is_err());
    }
}
