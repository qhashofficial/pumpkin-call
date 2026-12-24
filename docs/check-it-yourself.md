# Check it yourself

- The program and the server run nothing from Pumpkin and have no HTTP client. `fetch` is a `git clone`.
- [GitHub Actions](../.github/workflows/index.yml) builds the maps. The published commit of `master` gives the same SHA-256 on your machine: `pumpkin-call index --commit <commit>`. The SHA-256 of a release can differ, because its map names the version of the program that built it.
- The call maps behind `calls` need a compile of Pumpkin, which runs its build scripts and macros and downloads Minecraft's server from Mojang. GitHub Actions does that in a job of its own without permissions.

## Build the call map

You need git, Rust 1.99, the installed program and a checkout of this repository. Start there, with a Pumpkin checkout without changes in `../Pumpkin`:

```
scripts/mir.sh ../Pumpkin ../mir
cd ../Pumpkin
pumpkin-call update ../map --mir ../mir
pumpkin-call calls BoneMealItem::grow_crop --data ../map
```

The script runs `cargo check` and leaves about 4 GB in `../mir`. The map of the same commit had the same SHA-256 on Linux and on macOS, and the first line of the answer shows how it begins.
