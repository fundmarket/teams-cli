use crate::output::print_json;
use anyhow::Result;
use anyhow::bail;
use clap::Subcommand;
use clap::ValueEnum;
use std::collections::HashSet;
use teams_api::Chat;
use teams_api::TeamsClient;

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

#[derive(Debug, Subcommand)]
pub enum ChatCommand {
    /// List chats the authenticated user is part of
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
    Get {
        /// Chat ID
        id: String,
    },
    /// Create a chat including the authenticated user
    Create {
        /// Chat type to create
        #[arg(long = "type", value_name = "TYPE")]
        chat_type: ChatType,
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
            let mut page = client
                .chats(chat_type.map(ChatType::as_graph), *top)
                .await?;
            if *all {
                let mut acc: Vec<Chat> = Vec::new();
                acc.append(&mut page.value);
                while let Some(next) = page.next_link {
                    page = client.next_page(&next).await?;
                    acc.append(&mut page.value);
                }
                print_json(&acc)?;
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
            let mut members: Vec<&str> = vec![&me.id];
            members.extend(with.iter().map(String::as_str));
            let distinct: HashSet<&&str> = members.iter().collect();
            if matches!(chat_type, ChatType::OneOnOne) && distinct.len() < 2 {
                bail!(
                    "--type oneOnOne requires at least 2 distinct members; pass another user via --with <user-id>"
                );
            }
            let chat = client.create_chat(chat_type.as_graph(), &members).await?;
            print_json(&chat)?;
        }
    }
    Ok(())
}
