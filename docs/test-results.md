# Test results

Pumpkin `master` at `486247a9d10f`, macOS on arm64, Rust 1.99.0.

| Run | Time | Memory |
| --- | --- | --- |
| all releases and `master`, empty cache | 22.8 s | 1.96 GB |
| again, nothing new | 0.6 s | 0.36 GB |

| Version | SHA-256 of the graph |
| --- | --- |
| master 486247a9d10f | `7c6ac937cb5662984705afafd98190e68042f1b995521aca58c32426b6338be3` |
| 0.3.0+26.4-26.70 | `1104719056bf5f64888b9d7f7da5b0230191165228c3d4c2d98a2ce2306481e9` |
| 0.2.2+26.3-26.60 | `5a01411107b0855c89f9d6e7b13c55aeb856102c39ee58a5827cc549618063de` |
| 0.2.1+26.3-26.51 | `623bc9eba7aeee934303786d3aad1b2892c96697bfed6180af379813cb1f8819` |
| 0.2.0+26.3-26.51 | `167a3e6d0c04739423132927d35d69f0e1da1399ba0caf110592709697280426` |
| 0.1.0-dev+26.2-26.45 | `9a7b6fc177c0cee94042efb3c0adc77bb76fe8a39f6141208fe55ebcd0b0cfc6` |

- Two runs with empty caches gave the same sums.
- On an ExFAT disk on macOS the plugin API layer doesn't load. Answers carry a warning.
- The largest of 130,773 answers had 12.7 KB. The limit is 32 KB.
- An MCP answer takes about 0.1 s from downloaded maps and 2.5 s in a checkout.

### The plugin API declared with `#[api]`

Since 25 December 2026 Pumpkin declares most of its plugin API in `pumpkin-plugin-host` and generates the WIT from it.

| Version | Functions in the WIT | Linked to their code |
| --- | --- | --- |
| master cfe644483a03 | 1,930 | 1,924 |
| 0.3.1+26.4.1-26.70 | 1,930 | 1,924 |
| 0.3.0+26.4-26.70, declared the old way | 1,920 | 1,914 |

- The other six are functions a plugin has and the server calls.
- The graph of 0.3.0 has the same SHA-256 as the published one.

## The call map

Pumpkin `master` at `782b55bc5813`, macOS on arm64, Rust 1.99.0.

| Run | Time | Memory |
| --- | --- | --- |
| `scripts/mir.sh`, nothing compiled before | 474 s | 6.8 GB in the largest process |
| `update --mir` | 31 s | 1.4 GB |

- The MIR of the 17 crates has 3.8 GB. Compiled twice here and once on Linux on arm64 with 4 cores and Rust 1.100.1, in 433 s, it gave the same calls.
- The call map has 52,607 functions, 196,467 calls and 1,615 places that pass a function on as a value, in 4.0 MB, SHA-256 `5809122dc91ac30f7953563d851b16ed228de624f6007484f93e4416c0f714a2`.
- 1,880 calls and passed functions have no known target: function pointers, closures, derived code, generic types and code of the standard library. The answer lists them.

Compared with an answer key, read from the source of the core at places drawn with a fixed seed, without the map:

| What | Right | Too careful | Wrong or missing |
| --- | --- | --- | --- |
| 148 callers of 40 functions | 147 | 1 | 0 |
| 81 calls in 25 functions | 80 | 1 | 0 |
| 40 calls after a line that takes a lock: is it still held? | 40 | | 0 |
| 15 calls of trait methods with a default or a blanket `impl` | 15 | | 0 |

Compared with the compiler: 298 functions drawn with a fixed seed got `#[deprecated]`, and the places with that warning are the ones that use them. Imports, tools and calls of a function by itself don't count.

| What | Functions |
| --- | --- |
| the same places, 5,385 in all | 291 |
| in crates that the server doesn't have | 5 |
| used by macros: the map has the line in the macro, the compiler the line that uses the macro | 2 |

- The code of the 1,615 places has the name of the function in 1,601. The other 14 are `into`, which the map resolves to its `from`.

Compared with a search in the text of all crates, for the 10,789 functions whose name exists only once:

| Calls | Number |
| --- | --- |
| in both, inside of a crate | 27,098 |
| in both, from one crate to another | 11,225 |
| only in the text | 120 |
| only in the map | 90 |

- The 120 are local closures and parameters with the same name (54), tests and fuzz targets (41), functions that a macro writes (16) and code of macros (9). None of them is missing in the map.
- The 90 are calls that a macro writes, or that start on another line.

Compared with the index of rust-analyzer for the same commit, which finds the target of each name without the compiler:

- 182,352 references to a function have the same target in the map.
- In 36 places the two name different functions. In all of them the MIR names the one of the map.
- One call of the server is missing in the map: in generated code, on a type that is declared inside of a method (`biome.rs:78`). The rest that only rust-analyzer has is in tests, in tools and in derived code, or the map lists it as a call with no known target.

More about these runs:

- Too careful is "possible" for a call that always reaches the function. Next to the 148 callers the map lists 61 more as possible, almost all through a trait and from other crates.
- Known errors: 3 places show a lock of an `Option` that is `None` there.
- The server with `master` and two releases takes 364 MB at most with the call map and 250 MB without it.
- 20,797 questions about files, lines and names: no error, half of the answers in 0.2 ms, the largest has 12.8 KB.
- Without a call map `calls` says that there is none, and `refs` and `verify-data` work as before.
- A version without `calls` reads the new data and gives the same answers to `fires` and `diff` as without the call map.

The releases, each compiled from fresh sources:

| Version | Crates | Functions | Calls | File | `scripts/mir.sh` |
| --- | --- | --- | --- | --- | --- |
| 0.3.0+26.4-26.70 | 16 | 50,368 | 184,273 | 3.6 MB | 456 s |
| 0.2.2+26.3-26.60 | 17 | 37,052 | 140,903 | 2.9 MB | 315 s |
| 0.2.1+26.3-26.51 | 17 | 32,552 | 129,629 | 2.6 MB | 290 s |
| 0.2.0+26.3-26.51 | 14 | 29,832 | 120,226 | 2.3 MB | 576 s |
| 0.1.0-dev+26.2-26.45 | 11 | 27,757 | 112,480 | 2.2 MB | 734 s |

- These maps don't have the places that pass a function on as a value yet. The answer says so.
- 0.2.0 and 0.1.0-dev, compiled on Linux too, gave the same call maps.
- The search in the text finds 20,781 to 33,722 of these calls too, and 56 to 99 that the map doesn't have: local closures with the name of a function, tests, and code that this build leaves out.
- The server with `master` and all five releases takes 829 MB on Linux, 934 MB at most while it reads them.

## The server

Ubuntu 24.04 on arm64 in a virtual machine with 2 cores and 2 GB, everything from `deploy/`. Three graphs of Pumpkin: `master` at `782b55bc5813` and two releases.

| Load | Time per answer, half / 99% | Memory |
| --- | --- | --- |
| none | | 265 MB |
| 50 requests/s for 190 s, new `master` in between | 0.5 / 19 ms | 368 MB at most |
| 16 clients without a pause, 366 requests/s | 2.1 / 269 ms | 300 MB |

- `scripts/verify.sh` through nginx: 100 of 100 answers are the same.
- 60 requests at once from one address: 41 answers, 19 times 429. `/status.json` has its own limit.
- `systemd-analyze security`: 0.4 for the server, 1.5 for the download. `curl` in the same sandbox reaches nothing.
- The timer took over new graphs within 2.5 minutes. A damaged graph was refused and the old ones stayed.
- `systemctl restart` and `kill -9` at 20 requests/s: 240 of 240 answered, the slowest in 2.5 s.
- Claude Code 2.1.356 uses MCP 2026-07-28 and Codex 0.162.1 uses 2025-06-18. Both saw 12 tools and quoted an answer.
- Cursor CLI 2025.09.18 listed the 12 tools. VS Code and the Cursor editor are not tested.

## Site and probe

Chrome on macOS, sample data and a local server with the published graphs.

| Page | Accessibility | Performance | Layout shift |
| --- | --- | --- | --- |
| Home | 100 | 98 | 0.094 |
| Status | 100 | 99 | 0.003 |
| Docs | 100 | 100 | 0.032 |

- The lowest contrast of text is 5.1:1.
- In 65 seconds with a build running, Home asked GitHub's API five times and the server four times. In a hidden tab it asked for nothing.
- With GitHub's limit used up it stops asking until the limit ends, also after a reload.
- The probe passed against a local server, with 20 of 20 answers the same. It failed on a refused address, on a name that doesn't resolve and on another list of tools.

### Map

The published maps from GitHub, read by the page on a local server, in Edge 159 on macOS.

| Compared with `pumpkin-call calls` by `scripts/map-verify.js` | Functions | Listed calls | Different |
| --- | --- | --- | --- |
| `master` at `a8c53eb2b919` | 425 | 2,376 | 0 |
| five releases | 421 | 2,157 | 0 |
| `master` at `782b55bc5813` in schema 4, with fields | 248 | 1,657 | 0 |

- `master` is 4.0 MB. It shows a function 0.9 s after the click on the link, and 0.3 s once the browser has the map.
- Without a network, with a wrong hash, an unknown schema or no list of versions the page says so, shows no data and offers another try.
- A map that the browser kept is downloaded again if the index names another hash for the same commit.
- A search, a trail with its locks, back and forward, a version in the address and the way from the search to a caller work, also with the keyboard only.
- At 390 px nothing is wider than the screen, in light and dark.
- WebKit of macOS 27 loads, searches, follows calls, goes back and changes the version. Safari itself, Firefox and phones are not tested.
