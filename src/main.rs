//! Answers questions about how the Pumpkin Minecraft server is wired.

mod data;
mod defs;
mod diff;
mod extract;
mod fetch;
mod gate;
mod graph;
mod mcp;
mod query;
mod sanitize;
mod source;
mod store;
#[cfg(test)]
mod tests;
mod update;

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Arg, ArgAction, ArgMatches, Command};

use store::Store;

fn cli() -> Command {
    let mut cli = Command::new("pumpkin-codegraph")
        .about("Unofficial code map of the Pumpkin Minecraft server.")
        .subcommand_required(true)
        .arg(Arg::new("ref").long("ref").global(true).help(
            "Version to ask, as listed by `refs`. Default: the working tree of the Pumpkin checkout you are in, or `master` elsewhere.",
        ))
        .arg(
            Arg::new("no-docs")
                .long("no-docs")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Answer without the comments and descriptions of Pumpkin's authors."),
        )
        .arg(
            Arg::new("data")
                .long("data")
                .value_name("DIR")
                .global(true)
                .help("Answer from the published graphs in this directory."),
        );
    for (name, about, required, optional) in query::QUERIES {
        cli = cli.subcommand(
            Command::new(name)
                .about(about)
                .args(required.iter().map(|arg| Arg::new(arg).required(true)))
                .args(optional.iter().map(|arg| Arg::new(arg).long(arg))),
        );
    }
    cli.subcommand(Command::new("mcp").about("Serve the queries over MCP on stdin and stdout."))
        .subcommand(
            Command::new("fetch")
                .about("Download the published graphs with git.")
                .arg(
                    Arg::new("from")
                        .long("from")
                        .value_name("REPOSITORY")
                        .default_value(fetch::PUBLISHED)
                        .help("URL or path of a git repository with a `data` branch."),
                ),
        )
        .subcommand(
            Command::new("verify-data")
                .about("Check every graph in a directory of published graphs.")
                .arg(Arg::new("dir").required(true)),
        )
        .subcommand(
            Command::new("index")
                .about("Build the graph of one commit and print its SHA-256.")
                .arg(
                    Arg::new("commit")
                        .long("commit")
                        .required(true)
                        .help("A commit, a tag or any other git ref."),
                )
                .arg(
                    Arg::new("out")
                        .long("out")
                        .value_name("FILE")
                        .help("Write the graph to this file as gzipped JSON."),
                ),
        )
        .subcommand(
            Command::new("update")
                .about("Refresh the graphs and reports published from a directory (run by CI).")
                .arg(Arg::new("dir").required(true))
                .arg(
                    Arg::new("accept-loss")
                        .long("accept-loss")
                        .action(ArgAction::SetTrue)
                        .help("Publish even if much of what the last run published is gone."),
                ),
        )
}

#[expect(clippy::print_stderr, reason = "the CLI reports errors on stderr")]
fn main() -> ExitCode {
    let matches = cli().get_matches();
    let answer = || run(&std::env::current_dir()?, &cache()?, &matches);
    match answer() {
        Ok(text) => {
            // A closed pipe (`| head`) is not an error.
            let _ = io::stdout().write_all(text.as_bytes());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// `pumpkin-codegraph` in `$XDG_CACHE_HOME` or `~/.cache`.
fn cache() -> Result<PathBuf> {
    let xdg = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let base = xdg
        .filter(|dir| dir.is_absolute())
        .or_else(|| Some(std::env::home_dir()?.join(".cache")))
        .context("there is no home directory for the cache")?;
    Ok(base.join("pumpkin-codegraph"))
}

/// Runs one command in `dir` and returns what it prints.
fn run(dir: &Path, cache: &Path, matches: &ArgMatches) -> Result<String> {
    let Some((name, sub)) = matches.subcommand() else {
        return Ok(String::new());
    };
    // `diff` names its two graphs itself, and the server takes a ref with every call.
    let asks = !matches!(
        name,
        "refs" | "diff" | "fetch" | "index" | "mcp" | "update" | "verify-data"
    );
    if sub.contains_id("ref") && !asks {
        bail!("--ref does not apply to `{name}`");
    }
    let data = sub.get_one::<String>("data").map(String::as_str);
    let store = Store::new(dir, cache, data, !sub.get_flag("no-docs"));
    let args: HashMap<String, String> = sub
        .ids()
        .filter_map(|id| {
            let value = sub.try_get_one::<String>(id.as_str()).ok()??;
            Some((id.to_string(), value.clone()))
        })
        .collect();
    match name {
        "mcp" => {
            mcp::serve(&store, io::stdin().lock(), io::stdout().lock())?;
            Ok(String::new())
        }
        "fetch" => fetch::run(dir, cache, &args["from"]),
        "verify-data" => Ok(data::verify(&dir.join(&args["dir"]))?.list()),
        "index" => {
            let graph = store::index(&store::checkout(dir)?, &args["commit"])?;
            if let Some(out) = args.get("out") {
                graph.save(&dir.join(out))?;
            }
            Ok(format!("{}  {}\n", graph.sha256, graph.meta["commit"]))
        }
        "update" => {
            let (repo, data) = (store::checkout(dir)?, dir.join(&args["dir"]));
            update::run(&store, &repo, &data, sub.get_flag("accept-loss"))
        }
        _ => query::run(&store, name, &args),
    }
}
