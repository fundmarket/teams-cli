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

The repository is private, so mise needs a `GITHUB_TOKEN` with read access to it.

## Releasing

Run `mise release` on an up-to-date, clean `main` to tag `HEAD` with the next version (`v1`, `v2`, …) and push the tag. The tag push builds the binaries and publishes them as a GitHub release. Pass `--dry-run` to print the tag and commit without creating or pushing anything.

## Usage

Run `teams --help` to see the available commands.
