# AGENTS.md

This file provides guidance to AI agents working with code in this repository.

# Workspace

The following is an overview of the contents of this workspace. Make sure to update it if you change anything.

- `Cargo.toml` — workspace manifest; declare dependencies here and reference them in crates
- `mise.toml` — task runner config (`build`, `test`, `check`, `fmt`, `clippy`, `deny`, `ci`, `fix`); loads `.env`
- `rust-toolchain.toml`, `rustfmt.toml`, `taplo.toml`, `deny.toml` — toolchain, formatting, and `cargo-deny` config
- `.cargo/config.toml` — cargo build config
- `crates/teams-api/` — typed wrapper around Microsoft Graph endpoints used by the CLI
  - `src/client.rs` — `TeamsClient` with `get<R>` / `post<B, R>` helpers; base = `https://graph.microsoft.com/v1.0`
  - `src/error.rs`, `src/pagination.rs` — `Error` enum, `Page<T>` (`value` + `@odata.nextLink`)
  - `src/types/` — one module per resource: `user`, `team`, `channel`, `chat`, `message`
- `crates/teams-cli/` — the `teams` binary (Clap-derived)
  - `src/main.rs` — dispatch + `TEAMS_READONLY` write gate
  - `src/cli.rs` — top-level `Cli` / `Command` enum
  - `src/config.rs` — TOML config in `dirs::config_dir()/teams-cli/config.toml`; refreshes the access token on demand when <60 s remain
  - `src/oauth.rs` — device-code request + token poll + refresh against `login.microsoftonline.com`
  - `src/output.rs`, `src/readonly.rs` — `print_json`, `TEAMS_READONLY` env parser
  - `src/commands/` — one module per subcommand: `auth`, `me`, `team`, `channel`, `chat`, `message`

# Auth

`teams auth login` runs the OAuth 2.0 device authorization flow against `login.microsoftonline.com`, prints a code + URL, polls for completion, and stores `access_token` + `refresh_token` + `expires_at` in the config file. The access token is refreshed on demand when it has fewer than 60 seconds left.

You must register an Azure AD app (public client, "Allow public client flows" = Yes) and put its `client_id` in the config, pass `--client-id` to `auth login`, or set `TEAMS_CLIENT_ID`. `tenant` defaults to `common`; override via config, `--tenant`, or `TEAMS_TENANT_ID` for single-tenant orgs. Default scopes are stored in `oauth::DEFAULT_SCOPES` and can be overridden with `--scope` on `auth login` or by setting `scope` in the config.

# Commands

Run `mise fix` after a round of changes.

| Command | HTTP | Graph endpoint | Required delegated scope |
|---|---|---|---|
| `me` | GET | `/me` | `User.Read` |
| `team list` | GET | `/me/joinedTeams` | `Team.ReadBasic.All` (or `User.Read` for `/me/joinedTeams` on most tenants) |
| `team get <id>` | GET | `/teams/{id}` | `Team.ReadBasic.All` |
| `channel list <team-id>` | GET | `/teams/{team-id}/channels` | `Channel.ReadBasic.All` |
| `channel get <team-id> <channel-id>` | GET | `/teams/{team-id}/channels/{channel-id}` | `Channel.ReadBasic.All` |
| `chat list [--type <type>] [--top N] [--all]` | GET | `/me/chats?$expand=members` | `Chat.Read` (members expansion) |
| `chat get <id>` | GET | `/chats/{id}?$expand=members` | `Chat.Read` (members expansion) |
| `chat create --type <type> [--with <user-id>...]` | POST | `/chats` | `Chat.Create` |
| `message list --channel <team-id>:<channel-id>` | GET | `/teams/{team-id}/channels/{channel-id}/messages` | `ChannelMessage.Read.All` (admin consent) |
| `message list --chat <chat-id>` | GET | `/chats/{chat-id}/messages` | `Chat.Read` |
| `message send --channel <team-id>:<channel-id>` | POST | `/teams/{team-id}/channels/{channel-id}/messages` | `ChannelMessage.Send` |
| `message send --chat <chat-id>` | POST | `/chats/{chat-id}/messages` | `ChatMessage.Send` |

`message list` accepts `--top N` (forwards to Graph `$top`) and `--all` (follows `@odata.nextLink` and concatenates pages). `message send` accepts `--text "…"` or `--stdin`, with optional `--html` to send `contentType: html` or `--markdown` to render Markdown to HTML before sending. `chat list` accepts `--type <oneOnOne|group|meeting>` to filter via Graph `$filter=chatType eq '…'`, plus `--top N` (forwards to Graph `$top`) and `--all` (follows `@odata.nextLink` and concatenates pages). `chat create` requires `--type <oneOnOne|group|meeting>` and accepts zero or more `--with <user-id>` arguments; the authenticated user is always included as an `owner`. `--type oneOnOne` requires at least 2 distinct members (Graph rejects single-member oneOnOne chats), so pass at least one `--with <user-id>`.

`TEAMS_READONLY=1` blocks write commands. The current write ops are `message send` and `chat create`.

# Adding a new command

Each subcommand follows the same shape — see `commands/team.rs` and `types/team.rs` for the simplest example, or `commands/message.rs` for one with `ArgGroup` and pagination.

1. Add the type in `crates/teams-api/src/types/{name}.rs` with field-level `#[serde(rename = "...")]` for camelCase Graph keys (do not use struct-level `rename_all`).
2. Re-export it from `types/mod.rs` and `lib.rs`, alphabetically.
3. Add the client method(s) in `crates/teams-api/src/client.rs` after the related existing methods.
4. Add the CLI module in `crates/teams-cli/src/commands/{name}.rs` mirroring `team.rs`.
5. Wire it into `commands/mod.rs`, `cli.rs` (import + `Command` arm), and `main.rs` (dispatch arm).
6. If the command is a write op, list it in the `is_write` match in `main.rs`.
7. Update the table above with the endpoint and required scope.

Style: one `use` per line (`imports_granularity = "Item"`), grouped at the top with no blank lines between, alphabetical re-exports, no comments unless the WHY is non-obvious. `cargo clippy --all-targets -- -D warnings` must be clean.
