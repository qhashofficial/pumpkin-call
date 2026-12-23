# Working on pumpkin-callmap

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
| `src/calls/mir.rs` | reads the compiler's MIR as text: the calls of each function and the locks held at each |
| `src/calls/names.rs`, `src/calls/link.rs` | the names in MIR, and which function in the source each call reaches |
| `src/calls/lines.rs` | the lines of a function and of a call in the source |
| `src/calls/mod.rs`, `src/calls/answer.rs` | the call map with its file format, and the text of its answers |
| `src/calls/tests.rs`, `src/calls/tests/small.rs` | small cores with their MIR and the tests of the call map |
| `src/graph.rs` | nodes, edges and the file format with its SHA-256 |
| `src/sanitize.rs` | cleans text from Pumpkin before it enters a graph |
| `src/data.rs`, `src/fetch.rs` | the directory of published graphs and call maps, its checks and its download |
| `src/update.rs`, `src/gate.rs` | one index run and the checks that can stop it |
| `src/tests.rs` | a small tree in the shape of Pumpkin and the tests of the layers |
| `canaries.toml` | facts about Pumpkin that have to hold before a graph is published |
| `deploy/` | systemd units, the download of new graphs, the nginx site and how to install them |
| `scripts/verify.sh` | compares the answers of a server with those of the local program |
| `site/` | the website, published as it is |
| `site/feeds.js`, `site/status.js` | what the site asks for and how often, and what it says about the answers |
| `site/live.js`, `site/home.js`, `site/details.js` | what Home and Status show of that |
| `site/drawings.svg` | every drawing and sign on the site |
| `site/config.json` | the address of the hosted endpoint, for the site and for the probe |
| `scripts/probe.sh` | the checks behind the status page |
| `scripts/*.test.mjs` | tests of the probe, the site and `mir.sh` |

## Before a commit

```
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo deny --locked check
node --test scripts/*.mjs
```

Write the test first and watch it fail. Then try the change on a real clone of Pumpkin and add the result to `docs/test-results.md`.

After a change to `src/serve.rs`, `src/endpoint.rs` or a tool, start `pumpkin-callmap serve --data <dir>` and run `DATA=<dir> scripts/verify.sh http://127.0.0.1:8787/v1`.

## Rules

- Raise `SCHEMA_VERSION` in `src/graph.rs` when the same source gives another graph. Without that, `pumpkin-callmap update` refuses to publish. Raise `SCHEMA` in `src/calls/mod.rs` when the same MIR gives another call map. Nothing checks that one. Keep reading the maps of the last `SCHEMA`: the releases get new ones run by run. Update every server before the push, because an older version refuses the new maps and keeps serving its old data.
- Clean every text from Pumpkin with `src/sanitize.rs` before it enters a graph or a call map. Check every path and version name from a caller before git or the file system gets it.
- Add no HTTP client and no TLS library. pumpkin-callmap runs `git` for its one download, and nginx does the TLS of the server.
- The server writes no query and no address of a client anywhere, not to its log either.
- Fields of `/status.json` and names of tools and arguments don't change. Others read them.
- pumpkin-callmap runs no code from Pumpkin: it reads the sources and the MIR as text. Compiling the MIR runs Pumpkin's build scripts and macros, so on GitHub Actions that happens only in a job of its own without permissions.
- Never write to Pumpkin's repository: no issues, comments or pull requests.
- Give each file one job and keep it under 800 lines.
- Name commits `type(scope): short lowercase description` and add one sentence on what changed.

## Site and status

`.github/workflows/pages.yml` publishes `site/` after a push to `main`. The pages have no build step. They ask four sources and no other host: `index.json` on the `data` branch, `status.json` on the `status` branch, GitHub's API and the server. A new address goes into `site/config.json` and into the `connect-src` of Home and Status.

GitHub's API answers 60 requests an hour for each visitor, so a page asks it for commits and runs every five minutes, and every minute only while a build runs. Nothing is asked for in a hidden tab. Every value says when it was seen.

`.github/workflows/probe.yml` runs `scripts/probe.sh` every 15 minutes and replaces the `status` branch. GitHub starts scheduled runs hours late, so `deploy/wake.sh` starts this workflow and Index from the server. A failed check makes the run fail after the status is published. Until the endpoint passes for the first time, the site calls it "not online yet" and its checks don't make a run fail.

## Publishing graphs

`index.json` on the `data` branch names the commit of each version and the SHA-256 of its files: `graphs/<commit>.json.gz`, and `calls/<commit>.json.gz` in the optional field `calls`, with its `SCHEMA` in `calls_schema`. A call map comes from the MIR of the server's crates. `scripts/mir.sh` writes it to `<dir>/<commit>`, and `pumpkin-callmap update --mir <dir>` reads it.

`.github/workflows/index.yml` compares Pumpkin's `master`, its release tags and the newest commit here with `index.json` on the `data` branch. If one of them is new, one job compiles `master` and a release without a call map of the same `SCHEMA`, the next runs `pumpkin-callmap update` with the MIR, and the last replaces the branch with one new commit. The schedule works in a public repository only. You can start a run by hand at any time.

A release gets its call map once for each `SCHEMA`, and one release at most in a run. If an old one does not compile, the rest is published without it. The graph of `master` and its call map are published together: an update without a call map is refused if the last one had it, and so is one that lost more than a fifth of its functions or calls.

A run that ends with "nothing is published" lists its reasons. Look at the last commits and tags of Pumpkin first:

- Pumpkin moved or rewrote code and an extractor lost sight of it: fix the extractor.
- Pumpkin removed the thing: replace the canary, and start the run by hand with `accept-loss` if a count fell by more than a fifth.
- Pumpkin moved or deleted a release tag: start the run by hand with `accept-loss`.
