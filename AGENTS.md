# Working on pumpkin-codegraph

## Layout

| Path | What it holds |
| --- | --- |
| `src/main.rs` | the command line |
| `src/tools.rs` | the one table of tools, for the command line and for MCP |
| `src/mcp.rs` | MCP messages, and MCP over stdin and stdout |
| `src/serve.rs`, `src/live.rs` | the public server and the graphs it holds in memory |
| `src/endpoint.rs`, `src/http.rs`, `src/listen.rs` | MCP over HTTP, the HTTP it needs, TCP and Unix sockets |
| `src/query.rs`, `src/diff.rs` | the text of the answers |
| `src/store.rs` | finds or builds the graph a question is about |
| `src/source.rs`, `src/defs.rs` | parse Pumpkin's sources and resolve names |
| `src/extract/` | one file per layer: events, packets, WIT, SDK, config, commands, registries, data |
| `src/graph.rs` | nodes, edges and the file format with its SHA-256 |
| `src/sanitize.rs` | cleans text from Pumpkin before it enters a graph |
| `src/data.rs`, `src/fetch.rs` | the directory of published graphs, its checks and its download |
| `src/update.rs`, `src/gate.rs` | one index run and the checks that can stop it |
| `src/tests.rs` | a small tree in the shape of Pumpkin and the tests of the layers |
| `canaries.toml` | facts about Pumpkin that have to hold before a graph is published |
| `deploy/` | systemd units, the download of new graphs, the nginx site and how to install them |
| `scripts/verify.sh` | compares the answers of a server with those of the local program |

## Before a commit

```
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo deny --locked check
```

Write the test first and watch it fail. Then try the change on a real clone of Pumpkin and add the result to `docs/test-results.md`.

After a change to `src/serve.rs`, `src/endpoint.rs` or a tool, start `pumpkin-codegraph serve --data <dir>` and run `DATA=<dir> scripts/verify.sh http://127.0.0.1:8787/v1`.

## Rules

- Raise `SCHEMA_VERSION` in `src/graph.rs` when the same source gives another graph. Without that, `pumpkin-codegraph update` refuses to publish.
- Clean every text from Pumpkin with `src/sanitize.rs` before it enters a graph. Check every path and version name from a caller before git or the file system gets it.
- Add no HTTP client and no TLS library. pumpkin-codegraph runs `git` for its one download, and nginx does the TLS of the server.
- The server writes no query and no address of a client anywhere, not to its log either.
- Fields of `/status.json` and names of tools and arguments don't change. Others read them.
- Run no code from Pumpkin. Never write to its repository: no issues, comments or pull requests.
- Give each file one job and keep it under 800 lines.
- Name commits `type(scope): short lowercase description` and add one sentence on what changed.

## Publishing graphs

`.github/workflows/index.yml` compares Pumpkin's `master`, its release tags and the newest commit here with `index.json` on the `data` branch. If one of them is new, it runs `pumpkin-codegraph update` and replaces the branch with one new commit. The schedule works in a public repository only. You can start a run by hand at any time.

A run that ends with "nothing is published" lists its reasons. Look at the last commits and tags of Pumpkin first:

- Pumpkin moved or rewrote code and an extractor lost sight of it: fix the extractor.
- Pumpkin removed the thing: replace the canary, and start the run by hand with `accept-loss` if a count fell by more than a fifth.
- Pumpkin moved or deleted a release tag: start the run by hand with `accept-loss`.
