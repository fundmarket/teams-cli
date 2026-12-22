use crate::output::print_json;
use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use clap::Args;
use clap::Subcommand;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::html;
use teams_api::TeamsClient;

const MESSAGE_LIST_EXAMPLES: &str = r#"Examples:
# Latest 20 messages in a channel
teams message list --channel <team-id>:<channel-id> --top 20

# Whole chat history as "sender: text"
teams message list --chat <chat-id> --all \
  | jq -r '.[] | "\(.from.user.displayName // "?"): \(.body.content)"'"#;

const MESSAGE_SEND_EXAMPLES: &str = r#"Examples:
# Short plain-text message
teams message send --chat <chat-id> --text "On my way"

# Formatted multi-line message; a quoted heredoc keeps the body intact
teams message send --channel <team-id>:<channel-id> --markdown --stdin <<'EOF'
## Status
- thing one shipped
- thing two **blocked** on review
EOF"#;

#[derive(Debug, Subcommand)]
pub enum MessageCommand {
    /// List messages in a channel or chat
    ///
    /// Prints a JSON array of messages with `id`, `messageType`, `createdDateTime`,
    /// `lastModifiedDateTime`, `deletedDateTime`, `chatId` (chat messages),
    /// `channelIdentity` (channel messages, with `teamId` and `channelId`), `replyToId`,
    /// `subject`, `from` (`user` or `application`, each with `id` and `displayName`), `body`
    /// (`content` and `contentType`), `attachments` and `mentions`. Without `--all`, only the
    /// first page is returned.
    ///
    /// With `--channel`, only the messages that start a thread are returned. Replies to them
    /// are not included, even with `--all`.
    ///
    /// `--chat` requires the `Chat.Read` scope. `--channel` requires
    /// `ChannelMessage.Read.All`, which needs tenant admin consent; without it the request
    /// fails with 403.
    #[command(after_long_help = MESSAGE_LIST_EXAMPLES)]
    List(ListArgs),
    /// Send a message to a channel or chat
    ///
    /// Write command, refused when `TEAMS_READONLY=1`. The body comes from `--text` or, for
    /// multi-line content, `--stdin`. It is sent as plain text unless `--markdown` (rendered
    /// to HTML first) or `--html` is given. Prints the sent message as a JSON object.
    ///
    /// `--chat` requires the `ChatMessage.Send` scope, `--channel` requires
    /// `ChannelMessage.Send`.
    #[command(after_long_help = MESSAGE_SEND_EXAMPLES)]
    Send(SendArgs),
}

#[derive(Debug, Args)]
#[group(id = "target", required = true, multiple = false)]
pub struct TargetArgs {
    /// Channel target as `<team-id>:<channel-id>`
    #[arg(long, value_name = "TEAM_ID:CHANNEL_ID", value_parser = parse_channel_target)]
    pub channel: Option<ChannelTarget>,
    /// Chat target as `<chat-id>`
    #[arg(long, value_name = "CHAT_ID")]
    pub chat: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelTarget {
    pub team_id: String,
    pub channel_id: String,
}

#[derive(Debug, Args)]
pub struct ListArgs {
    #[command(flatten)]
    pub target: TargetArgs,
    /// Maximum number of messages per page (Graph $top)
    #[arg(long)]
    pub top: Option<u32>,
    /// Follow @odata.nextLink and return all pages concatenated
    #[arg(long, default_value_t = false)]
    pub all: bool,
}

#[derive(Debug, Args)]
#[command(group = clap::ArgGroup::new("source").required(true).args(["text", "stdin"]))]
#[command(group = clap::ArgGroup::new("format").args(["html", "markdown"]))]
pub struct SendArgs {
    #[command(flatten)]
    pub target: TargetArgs,
    /// Message body as a literal string
    #[arg(long)]
    pub text: Option<String>,
    /// Read message body from stdin
    #[arg(long, default_value_t = false)]
    pub stdin: bool,
    /// Treat the body as HTML instead of plain text
    #[arg(long, default_value_t = false)]
    pub html: bool,
    /// Render the body as Markdown and send as HTML
    #[arg(long, default_value_t = false)]
    pub markdown: bool,
}

impl MessageCommand {
    pub fn is_write(&self) -> bool {
        match self {
            Self::List(_) => false,
            Self::Send(_) => true,
        }
    }
}

pub async fn run(command: &MessageCommand, client: &TeamsClient) -> Result<()> {
    match command {
        MessageCommand::List(args) => list(args, client).await,
        MessageCommand::Send(args) => send(args, client).await,
    }
}

async fn send(args: &SendArgs, client: &TeamsClient) -> Result<()> {
    let raw = match (&args.text, args.stdin) {
        (Some(t), false) => t.clone(),
        (None, true) => {
            let mut buf = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf)
                .context("failed to read message body from stdin")?;
            buf
        }
        _ => bail!("internal: clap should have required exactly one of --text/--stdin"),
    };
    let (content, content_type) = if args.markdown {
        (markdown_to_html(&raw), "html")
    } else if args.html {
        (raw, "html")
    } else {
        (raw, "text")
    };

    let message = if let Some(channel) = &args.target.channel {
        client
            .send_channel_message(
                &channel.team_id,
                &channel.channel_id,
                &content,
                content_type,
            )
            .await?
    } else if let Some(chat_id) = &args.target.chat {
        client
            .send_chat_message(chat_id, &content, content_type)
            .await?
    } else {
        bail!("internal: clap should have required --channel or --chat");
    };

    print_json(&message)?;
    Ok(())
}

async fn list(args: &ListArgs, client: &TeamsClient) -> Result<()> {
    let page = if let Some(channel) = &args.target.channel {
        client
            .channel_messages(&channel.team_id, &channel.channel_id, args.top)
            .await?
    } else if let Some(chat_id) = &args.target.chat {
        client.chat_messages(chat_id, args.top).await?
    } else {
        bail!("internal: clap should have required --channel or --chat");
    };

    if !args.all {
        print_json(&page.value)?;
        return Ok(());
    }

    print_json(&client.collect_pages(page).await?)?;
    Ok(())
}

fn markdown_to_html(input: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(input, options);
    let mut buf = String::new();
    html::push_html(&mut buf, parser);
    buf
}

fn parse_channel_target(value: &str) -> Result<ChannelTarget> {
    let (team_id, channel_id) = value
        .split_once(':')
        .context("must be `<team-id>:<channel-id>`")?;
    if team_id.is_empty() || channel_id.is_empty() {
        bail!("must be `<team-id>:<channel-id>` with non-empty IDs");
    }
    Ok(ChannelTarget {
        team_id: team_id.to_owned(),
        channel_id: channel_id.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_renders_table() {
        assert_eq!(
            markdown_to_html("| Name | State |\n|---|---|\n| api | done |"),
            "<table><thead><tr><th>Name</th><th>State</th></tr></thead><tbody>\n\
             <tr><td>api</td><td>done</td></tr>\n\
             </tbody></table>\n"
        );
    }

    #[test]
    fn markdown_renders_strikethrough() {
        assert_eq!(
            markdown_to_html("~~old~~ new"),
            "<p><del>old</del> new</p>\n"
        );
    }

    #[test]
    fn markdown_renders_task_list() {
        assert_eq!(
            markdown_to_html("- [x] shipped\n- [ ] blocked"),
            "<ul>\n\
             <li><input disabled=\"\" type=\"checkbox\" checked=\"\"/>\nshipped</li>\n\
             <li><input disabled=\"\" type=\"checkbox\"/>\nblocked</li>\n\
             </ul>\n"
        );
    }

    #[test]
    fn markdown_renders_multi_line_message() {
        assert_eq!(
            markdown_to_html(
                "## Status\n- thing one shipped\n- thing two **blocked** on review\n\nfirst line\nsecond line\n\nlast paragraph\n"
            ),
            "<h2>Status</h2>\n\
             <ul>\n\
             <li>thing one shipped</li>\n\
             <li>thing two <strong>blocked</strong> on review</li>\n\
             </ul>\n\
             <p>first line\nsecond line</p>\n\
             <p>last paragraph</p>\n"
        );
    }

    #[test]
    fn parse_channel_target_splits_at_first_colon() {
        let spec = "4d1f9b2e-6c3a-4e8f-9a7b-1c2d3e4f5a6b:19:abc123@thread.tacv2";
        assert_eq!(
            parse_channel_target(spec).unwrap(),
            ChannelTarget {
                team_id: "4d1f9b2e-6c3a-4e8f-9a7b-1c2d3e4f5a6b".to_owned(),
                channel_id: "19:abc123@thread.tacv2".to_owned(),
            }
        );
    }

    #[test]
    fn parse_channel_target_requires_colon() {
        assert!(parse_channel_target("4d1f9b2e-6c3a-4e8f-9a7b-1c2d3e4f5a6b").is_err());
    }

    #[test]
    fn parse_channel_target_rejects_empty_ids() {
        for spec in [":19:abc@thread.tacv2", "team:", ":"] {
            assert!(parse_channel_target(spec).is_err(), "{spec:?}");
        }
    }
}
