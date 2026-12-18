---
name: teams-cli
description: Use the `teams` CLI (this repo's binary) to interact with Microsoft Teams from the command line — list joined teams, browse channels, read and send chat or channel messages, create chats. Trigger this skill whenever the user wants to do something on Microsoft Teams via the terminal (DM someone, post to a channel, check chats, list teams), references the `teams` binary by name, or works in this repository. Even when the user doesn't say "teams CLI" explicitly — phrases like "DM Bob on Teams", "post this to the engineering channel", "what chats do I have open", or "send a message to that group chat" should trigger it.
---

# teams-cli

`teams` is a Rust CLI in this repo that wraps the Microsoft Graph endpoints needed to use Microsoft Teams from the terminal. Every command writes JSON to stdout — pipe through `jq` for filtering, never hand-parse it in shell.

If the user is editing the CLI source itself (adding a command, changing types, refactoring), follow `CLAUDE.md` — it documents the workspace layout, the 7-step recipe for adding a command, and style rules. This file is about *using* the binary, not maintaining it.

## Auth: do this first

Run `teams me` to confirm auth is healthy. If it errors with a 401 or token problem, the user has to log in:

```bash
teams auth login
```

That is an interactive OAuth 2.0 device-code flow — the user copies a code, opens a URL in a browser, and approves. Don't try to run it for them in a non-interactive shell. Suggest they type `! teams auth login` so the prompt and output land in the conversation.

The access token refreshes automatically when it has under 60 seconds left, so an existing session usually just works. Config lives at `dirs::config_dir()/teams-cli/config.toml` (on macOS: `~/Library/Application Support/teams-cli/config.toml`).

For first-time setup the user also needs a registered Azure AD app (public client). The `client_id` goes in the config, on `auth login --client-id`, or in `TEAMS_CLIENT_ID`. `tenant` defaults to `common`.

## The TEAMS_READONLY gate

Setting `TEAMS_READONLY=1` blocks every write command. The current write ops are `message send` and `chat create`. Before sending anything, especially in a scripted context, check whether `TEAMS_READONLY` is set in the environment. If it is and the user wants you to send something, surface that to them — don't try to bypass it.

## Command surface

### Identity
- `teams me` — the authenticated user

### Teams
- `teams team list` — joined teams
- `teams team get <team-id>`

### Channels
- `teams channel list <team-id>`
- `teams channel get <team-id> <channel-id>`

### Chats
- `teams chat list [--type oneOnOne|group|meeting] [--top N] [--all]` — recent chats with members expanded inline
- `teams chat get <chat-id>` — single chat with members
- `teams chat create --type <oneOnOne|group> [--with <user-id>...]` — write op; the authenticated user is always added as owner. Duplicate `--with` IDs and your own ID are dropped. `--type oneOnOne` requires exactly one other user via `--with`. Meeting chats can't be created this way; they come from online meetings.

### Messages
- `teams message list --chat <chat-id> [--top N] [--all]`
- `teams message list --channel <team-id>:<channel-id> [--top N] [--all]`
- `teams message send --chat <chat-id> ( --text "..." | --stdin ) [--html|--markdown]`
- `teams message send --channel <team-id>:<channel-id> ( --text "..." | --stdin ) [--html|--markdown]`

`--top N` forwards to Graph `$top`. `--all` follows `@odata.nextLink` and concatenates pages — use it when the user wants the full set, otherwise leave the default page size.

For message bodies: `--text` for short inline strings, `--stdin` for anything multi-line or that comes from another command. `--markdown` renders Markdown to HTML before sending (the right choice for any formatted message); `--html` sends a literal HTML body.

## Channel addressing

Channels are addressed as a single argument: `<team-id>:<channel-id>`, joined by a colon. Both IDs come from Graph. The shape:

```
teams channel list <team-id>      # → channel id
teams message list --channel <team-id>:<channel-id>
```

## Common workflows

**Find a 1:1 chat with someone by name and send a message.** `chat list` returns members inline, so filter on `members[].displayName` or `email`:

```bash
chat_id=$(teams chat list --type oneOnOne --all \
  | jq -r '.[] | select(.members[].displayName == "Bob Smith") | .id' \
  | head -1)
teams message send --chat "$chat_id" --text "hey"
```

**Send a Markdown-formatted message.** Use `--stdin` + `--markdown` so heredocs and multi-line content survive intact:

```bash
teams message send --chat <chat-id> --markdown --stdin <<'EOF'
## Status
- thing one shipped
- thing two **blocked** on review
EOF
```

**Read recent messages in a channel:**

```bash
teams message list --channel <team-id>:<channel-id> --top 20
```

**Read everything in a chat (paginated):**

```bash
teams message list --chat <chat-id> --all
```

## Useful jq paths

The output is Graph JSON limited to the fields the CLI models, with camelCase Graph keys. Unset fields are omitted rather than printed as `null`, so use `// empty` or `select(.field)` for optional ones. Frequently useful selectors:

- `chat list` / `chat get` — `.[].id`, `.[].topic`, `.[].chatType`, `.[].members[].displayName`, `.[].lastUpdatedDateTime`
- `message list` — `.[].id`, `.[].body.content`, `.[].body.contentType`, `.[].from.user.displayName`, `.[].createdDateTime`
- `team list` — `.[].id`, `.[].displayName`, `.[].description`
- `channel list` — `.[].id`, `.[].displayName`, `.[].membershipType`

## Failure modes worth recognizing

- **401 / auth errors** — token expired or a scope is missing. Re-run `teams auth login`. If a *specific* command 401s but `teams me` works, the issue is scope, not session.
- **`auth login` fails with a consent error** — the default scopes include `ChannelMessage.Read.All`, which needs tenant admin consent. The error prints a `teams auth login --scope "…"` command without it; suggest that, or ask an admin to grant consent.
- **403 on `message list --channel ...`** — that endpoint requires `ChannelMessage.Read.All`, which needs admin consent. The user's tenant may not grant it. Don't fight it; tell the user.
- **`--type oneOnOne` rejected** — passed without `--with`, with only your own ID, or with more than one other user. oneOnOne needs exactly two distinct members; use `--type group` for more.
- **A write command exits without sending** — check `TEAMS_READONLY` first.

## Scope reference

If a command fails with an auth error, the missing scope is usually the cause. The required delegated scopes per command:

| Command | Scope |
|---|---|
| `me` | `User.Read` |
| `team list`, `team get` | `Team.ReadBasic.All` (or `User.Read` for `/me/joinedTeams`) |
| `channel list`, `channel get` | `Channel.ReadBasic.All` |
| `chat list`, `chat get` | `Chat.Read` |
| `chat create` | `Chat.Create` |
| `message list --chat` | `Chat.Read` |
| `message list --channel` | `ChannelMessage.Read.All` (admin consent) |
| `message send --chat` | `ChatMessage.Send` |
| `message send --channel` | `ChannelMessage.Send` |

Default scopes are baked into `oauth::DEFAULT_SCOPES`; override with `--scope` on `auth login` (saved for token refreshes; a later `auth login` without `--scope` goes back to the defaults). `teams auth status` prints the scopes actually granted.
