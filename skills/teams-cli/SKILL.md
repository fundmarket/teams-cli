---
name: teams-cli
description: Use the `teams` CLI to interact with Microsoft Teams from the command line — list joined teams, browse channels, read and send chat or channel messages, create chats. Trigger this skill whenever the user wants to do something on Microsoft Teams via the terminal (DM someone, post to a channel, check chats, list teams) or references the `teams` binary by name. Even when the user doesn't say "teams CLI" explicitly — phrases like "DM Bob on Teams", "post this to the engineering channel", "what chats do I have open", or "send a message to that group chat" should trigger it.
---

# teams-cli

`teams` is a CLI for Microsoft Teams. Its help describes exactly the installed version, so read it before running other commands instead of guessing commands or flags:

- `teams help` — overview: getting started, output format, IDs, environment variables, config file and errors.
- `teams help <command> <subcommand>` (or `teams <command> help <subcommand>`), e.g. `teams help message send` — options, output fields, required scope and examples.

Use `help` or `--help`, not `-h`: `-h` prints only a summary.

Two things the help can't tell you:

- `teams auth login` is interactive: the user approves a code in a browser. Don't run it yourself; ask the user to run it (in Claude Code, by typing `! teams auth login`).
- If `TEAMS_READONLY=1` refuses a write the user asked for, tell them rather than working around it.
