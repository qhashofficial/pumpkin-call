# pumpkin-codegraph

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/way-dark.svg">
  <img src="docs/images/way-light.svg" alt="Pumpkin, build, checks, map, server, agents">
</picture>

Unofficial code map of [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), the Minecraft server in Rust, for your coding agent. It answers with files and lines:

- where an event fires
- which function handles a packet
- what implements a plugin API function
- who reads a config key
- what changed between two releases

## Connect

No account, nothing to install. In Claude Code:

```
claude mcp add --transport http pumpkin-codegraph https://pumpkin-codegraph.duckdns.org/v1
```

- Codex: `codex mcp add pumpkin-codegraph --url https://pumpkin-codegraph.duckdns.org/v1`
- Other clients: `https://pumpkin-codegraph.duckdns.org/v1` over HTTP

It knows `master` and every release, and stores no questions and no IP addresses.

[Status](https://qhashofficial.github.io/pumpkin-codegraph/status/) and [docs](https://qhashofficial.github.io/pumpkin-codegraph/docs/), live:

## Run it on your machine

Needs git and Rust 1.99.

```
cargo install --locked --git https://github.com/qhashofficial/pumpkin-codegraph
pumpkin-codegraph fetch
```

```
$ pumpkin-codegraph fires PlayerInteractEvent
event PlayerInteractEvent (cancellable)  crates/pumpkin-core/src/plugin/api/events/player/player_interact_event.rs:18
...
    crates/pumpkin-core/src/net/java/play/swing_arm.rs:40  JavaClient::handle_swing_arm  send_cancellable_blocking  InteractAction::LeftClickAir
    ...
```

- MCP: `claude mcp add pumpkin-codegraph -- pumpkin-codegraph mcp`, or `codex mcp add` with the same arguments
- Your own server: [deploy/](deploy/README.md)
- In a Pumpkin checkout it reads your working tree, uncommitted changes included.
- `--ref` picks a release, a branch or a commit, and `--help` lists all commands.

## What it can't do

- It parses the source and doesn't compile it, so most macro output is missing.
- It doesn't list the callers of any function, only the wiring: packets, events, config, commands, plugin API.
- Lines starting with `///` are comments from Pumpkin's code. `--no-docs` hides them.

## Check it yourself

- It never runs Pumpkin's code and has no HTTP client. `fetch` is a `git clone`.
- [GitHub Actions](.github/workflows/index.yml) builds the maps. The same commit gives the same SHA-256 on your machine: `pumpkin-codegraph index --commit <commit>`.

## License

[GPL-3.0-only](LICENSE), code and maps. Not affiliated with Pumpkin, Mojang or Microsoft.
