# pumpkin-codegraph

Unofficial code map of [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), the Minecraft server in Rust. Runs on your machine, as a command or an MCP server.

It answers with files and lines:

- where an event fires
- which function handles a packet
- what implements a plugin API function
- who reads a config key
- what changed between two releases

```
$ pumpkin-codegraph fires PlayerInteractEvent
event PlayerInteractEvent (cancellable)  crates/pumpkin-core/src/plugin/api/events/player/player_interact_event.rs:18
...
    crates/pumpkin-core/src/net/java/play/swing_arm.rs:40  JavaClient::handle_swing_arm  send_cancellable_blocking  InteractAction::LeftClickAir
    ...
```

## Install

Needs git and Rust 1.99.

```
git clone https://github.com/qhashofficial/pumpkin-codegraph
cd pumpkin-codegraph
cargo install --locked --path .
```

## Use

```
pumpkin-codegraph fetch
pumpkin-codegraph packet use_item
pumpkin-codegraph config view_distance
pumpkin-codegraph diff 0.2.2+26.3-26.60 0.3.0+26.4-26.70 --section events
```

- `fetch` downloads the maps of `master` and every release from the `data` branch.
- In a Pumpkin checkout it reads your working tree, uncommitted changes included.
- `--ref` picks a release, a branch or a commit.
- `--help` lists all commands.

## MCP

- Claude Code: `claude mcp add pumpkin-codegraph -- pumpkin-codegraph mcp`
- Codex: `codex mcp add pumpkin-codegraph -- pumpkin-codegraph mcp`
- Other clients: command `pumpkin-codegraph`, argument `mcp`
- Over HTTP: `pumpkin-codegraph serve`, then `http://127.0.0.1:8787/v1`. [deploy/](deploy/README.md) runs it as a public server.

## Limits

- It parses the source and doesn't compile it, so most macro output is missing.
- It doesn't list the callers of any function, only the wiring: packets, events, config, commands, plugin API.
- Lines starting with `///` are comments from Pumpkin's code. `--no-docs` hides them.

## Check it yourself

- It never runs Pumpkin's code and has no HTTP client. `fetch` is a `git clone`.
- [GitHub Actions](.github/workflows/index.yml) builds the maps. The same commit gives the same SHA-256 on your machine: `pumpkin-codegraph index --commit <commit>`.

## License

[GPL-3.0-only](LICENSE), code and maps. Not affiliated with Pumpkin, Mojang or Microsoft.
