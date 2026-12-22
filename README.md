# pumpkin-codegraph

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/way-dark.svg">
  <img src="docs/images/way-light.svg" alt="Pumpkin, build, checks, map, server, agents">
</picture>

Unofficial code map of [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), the Minecraft server in Rust, for your coding agent. It answers with files and lines:

- who calls a function, and what it calls
- where an event fires
- which function handles a packet
- what implements a plugin API function
- who reads a config key
- what changed between two releases

For example, `calls` about `BoneMealItem::grow_crop`, shortened:

```
`BoneMealItem::grow_crop`  crates/pumpkin-core/src/item/items/bone_meal.rs:73-84

Called from 3 places: 3 certain, 0 possible
- crates/pumpkin-core/src/entity/ai/brain/behavior/work/use_bonemeal.rs:150 in `UseBonemeal::tick` · holds mutex of Vec
  `&& BoneMealItem::grow_crop(&mut inventory[index], tick.world, &target_pos)`
...
Calls in 4 places: 4 certain, 0 possible
- line 74: `World::get_block_and_state` crates/pumpkin-core/src/world/mod.rs:8992
...
```

## Connect

No account, nothing to install. In Claude Code:

```
claude mcp add --transport http pumpkin-codegraph https://pumpkin-codegraph.duckdns.org/v1
```

- Codex: `codex mcp add pumpkin-codegraph --url https://pumpkin-codegraph.duckdns.org/v1`
- Other clients: `https://pumpkin-codegraph.duckdns.org/v1` over HTTP

It knows `master` and every release, and stores no questions and no IP addresses. When your agent connects, the server tells it to ask `calls` before it edits a function and to check its `git diff` against the answer.

[Status](https://qhashofficial.github.io/pumpkin-codegraph/status/) and [docs](https://qhashofficial.github.io/pumpkin-codegraph/docs/), live:

## Run it on your machine

Needs git and Rust 1.99.

```
cargo install --locked --git https://github.com/qhashofficial/pumpkin-codegraph
pumpkin-codegraph fetch
pumpkin-codegraph calls BoneMealItem::grow_crop
```

- MCP: `claude mcp add pumpkin-codegraph -- pumpkin-codegraph mcp`, or `codex mcp add` with the same arguments
- Your own server: [deploy/](deploy/README.md)
- In a Pumpkin checkout it reads your working tree, uncommitted changes included. Only `calls` answers about `master` there. With `--base` and your commit it says if the code can differ.
- `--ref` picks a release, a branch or a commit, and `--help` lists all commands.

## What it can't do

- `calls` covers all crates of the compiled server. It leaves out plugins, macros, tests, derived code, function pointers and releases without a call map.
- `calls` shows no guess as a fact. If a call is only possible, your commit is another one or the map doesn't cover something, the answer says so.
- The other tools parse the source, so most macro output is missing.
- It shows what is connected. For the reason, read the code it names and test in the game.
- Lines starting with `///` are comments from Pumpkin's code. `--no-docs` hides them, and the lines of code in `calls`.

Every call, event, config key and command comes with its file and line, so you can check it. Something missing? [Open an issue](https://github.com/qhashofficial/pumpkin-codegraph/issues).

## Check it yourself

- The program and the server run nothing from Pumpkin and have no HTTP client. `fetch` is a `git clone`.
- [GitHub Actions](.github/workflows/index.yml) builds the maps. The same commit gives the same SHA-256 on your machine: `pumpkin-codegraph index --commit <commit>`.
- The call map behind `calls` needs a compile of Pumpkin, which runs its build scripts and macros and downloads Minecraft's server from Mojang. GitHub Actions does that in a job of its own without permissions.

To build the call map yourself, with a Pumpkin checkout without changes in `../Pumpkin`:

```
scripts/mir.sh ../Pumpkin ../mir
cd ../Pumpkin
pumpkin-codegraph update ../map --mir ../mir/$(git rev-parse HEAD)
pumpkin-codegraph calls BoneMealItem::grow_crop --data ../map
```

The script runs `cargo check` and leaves about 4 GB in `../mir`. The map of the same commit had the same SHA-256 on Linux and on macOS, and the first line of the answer shows how it begins.

## License

[GPL-3.0-only](LICENSE), code and maps. Not affiliated with Pumpkin, Mojang or Microsoft.
