<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <img src="docs/images/logo-light.svg" alt="A pumpkin with a map and a magnifier" width="280">
  </picture>
</p>

<h1 align="center">pumpkin-call</h1>

<p align="center">A code map of <a href="https://github.com/Pumpkin-MC/Pumpkin">Pumpkin</a>, the Minecraft server in Rust.</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-14794c" alt="License: GPL-3.0-only"></a>
  <img src="https://img.shields.io/badge/built%20with-Rust-14794c?logo=rust" alt="Built with Rust">
  <a href="https://pumpkin-call.duckdns.org/docs/#connect"><img src="https://img.shields.io/badge/works%20over-MCP-14794c" alt="Works over MCP"></a>
</p>

> [!NOTE]
> The map stops at 25 December 2026. Pumpkin changed how its plugin API is built, and the map has to learn to read it. The fix comes by 31 December.

Calls, locks, dependencies, events, packets, commands, config, game data, the plugin API and what changed between versions.

```
claude mcp add --transport http pumpkin-call https://pumpkin-call.duckdns.org/v1
```

No account, nothing to install. [Codex, Cursor, VS Code and others](https://pumpkin-call.duckdns.org/docs/#connect)


## Project Pages

- [Website](https://pumpkin-call.duckdns.org/)
- [Map](https://pumpkin-call.duckdns.org/map/)
- [Status](https://pumpkin-call.duckdns.org/status/)
- [Run it on your machine](https://pumpkin-call.duckdns.org/docs/#install)
- [Tools](https://pumpkin-call.duckdns.org/docs/#tools)
- [What it covers](https://pumpkin-call.duckdns.org/docs/#limits)
- [Agent benefits](https://pumpkin-call.duckdns.org/docs/#agents)
- [Safety](https://pumpkin-call.duckdns.org/docs/#safety)

## Development

- [Check the map yourself](docs/check-it-yourself.md)
- [Test results](docs/test-results.md)
- [Run your own server](deploy/README.md)
- [For contributors and their agents](AGENTS.md)
- [Report a problem](https://github.com/qhashofficial/pumpkin-call/issues)

## Compared with other tools
Read from compiler:
A map made from the text of the code has to guess which function a name means. `calls` gets its answers from the Rust compiler while it builds Pumpkin.

| | pumpkin-call | [CodeGraph](https://github.com/colbymchenry/codegraph) | [rust-analyzer](https://github.com/rust-lang/rust-analyzer) | [lockbud](https://github.com/BurtonQin/lockbud) |
|---|:---:|:---:|:---:|:---:|
| Who calls a function | ✓ | ✓ | ✓ | – |
| What it calls | ✓ | ✓ | ✓ | – |
| How it reads the code | compiled | as text | with types | compiled |
| Marks calls it isn't sure of | ✓ | some | – | – |
| Locks held during a call | ✓ | – | – | in its reports |
| Finds possible deadlocks | planned | – | – | ✓ |
| Pumpkin's events, packets, commands, config and plugin API | ✓ | – | – | – |
| What changed between Pumpkin versions | ✓ | – | – | – |
| Works without a checkout | ✓ | – | – | – |
| Works over MCP | ✓ | ✓ | with an add-on | – |

## License

[GPL-3.0-only](LICENSE), code and maps. Not affiliated with Pumpkin, Mojang or Microsoft.
