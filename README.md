# teams-cli

A CLI for the Microsoft Teams API.

## Installation

Install with cargo:

```sh
cargo install --git https://github.com/fundmarket/teams-cli
```

This installs the `teams` binary into `~/.cargo/bin`. To upgrade, run the same command again with `--force`.

Prebuilt binaries for Linux (x86_64, musl), macOS (aarch64) and Windows (x86_64) are attached to each [GitHub release](https://github.com/fundmarket/teams-cli/releases). With mise, pin a version in `mise.toml`:

```toml
[tools]
"github:fundmarket/teams-cli" = "1"
```

## Setup

`teams` signs in through an app registration in your Microsoft Entra ID (Azure AD) tenant. Register one once per tenant; everyone can share it.

### Register an app

1. In the [Microsoft Entra admin center](https://entra.microsoft.com), go to **App registrations** and choose **New registration**.
2. Give it a name and pick the supported account types. **Accounts in this organizational directory only** (single tenant) is usually right; **Accounts in any organizational directory** (multitenant) also works. No redirect URI is needed.
3. Under **Authentication**, set **Allow public client flows** to **Yes** and save.
4. Under **API permissions**, choose **Add a permission** → **Microsoft Graph** → **Delegated permissions** and add:
   `offline_access`, `User.Read`, `Team.ReadBasic.All`, `Channel.ReadBasic.All`, `ChannelMessage.Read.All`, `ChannelMessage.Send`, `Chat.Read`, `Chat.Create`, `ChatMessage.Send`.
5. `ChannelMessage.Read.All` requires admin consent. If you are a tenant admin, choose **Grant admin consent**; otherwise ask one to, or see [Without admin consent](#without-admin-consent).
6. Copy the **Application (client) ID** and, for a single-tenant app, the **Directory (tenant) ID** from the app's **Overview** page.

### Log in

```sh
teams auth login --client-id <client-id> --tenant <tenant-id>
```

This prints a code and a URL; open the URL, enter the code and approve. `--tenant` defaults to `common`, which only works for multitenant apps, so pass it for a single-tenant app. The client ID and tenant can also come from `TEAMS_CLIENT_ID` and `TEAMS_TENANT_ID`; flags override environment variables, which override the config file. Empty environment variables are ignored.

Login stores the client ID, tenant and tokens in the config file, so later commands need no flags. The access token is refreshed automatically. Run `teams auth status` to check the session and `teams auth logout` to clear the stored tokens.

The config file is `teams-cli/config.toml` in the platform config directory:

| Platform | Path |
|---|---|
| macOS | `~/Library/Application Support/teams-cli/config.toml` |
| Linux | `$XDG_CONFIG_HOME/teams-cli/config.toml`, or `~/.config/teams-cli/config.toml` |
| Windows | `%APPDATA%\teams-cli\config.toml` |

### Without admin consent

Without admin consent for `ChannelMessage.Read.All`, login fails with a hint. Log in with the remaining scopes instead; everything except reading channel messages (`message list --channel`) still works:

```sh
teams auth login --scope "offline_access User.Read Team.ReadBasic.All Channel.ReadBasic.All ChannelMessage.Send Chat.Read Chat.Create ChatMessage.Send"
```

## Usage

Run `teams help` for an overview and `teams help <command> <subcommand>` (e.g. `teams help message send`) for a command's options, output fields, required scope and examples. Teams commands print JSON, so pipe them through `jq`:

```sh
teams me
teams team list | jq -r '.[] | "\(.id) \(.displayName)"'
teams channel list <team-id>
teams message list --chat <chat-id> --top 10
teams message send --chat <chat-id> --text "Hello from the terminal"
```

Set `TEAMS_READONLY=1` to block write commands such as `message send` and `chat create`.

## Agent skill

The repository ships an agent skill that teaches coding agents to use `teams`. Install it with:

```sh
npx skills add fundmarket/teams-cli
```

The skill points agents at `teams help`, so the commands they learn always match the installed `teams`, including a version pinned per project with mise.

The skill used to live at the root of the repository. If you installed it from there, `npx skills update` won't follow the move. Remove it and install it again:

```sh
npx skills remove teams-cli
npx skills add fundmarket/teams-cli
```

## Releasing

Run `mise release` on an up-to-date, clean `main` to tag `HEAD` with the next version (`v1`, `v2`, …) and push the tag. The tag push builds the binaries and publishes them as a GitHub release. Pass `--dry-run` to print the tag and commit without creating or pushing anything.
