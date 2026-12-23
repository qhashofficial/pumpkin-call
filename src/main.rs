//! Answers questions about how the Pumpkin Minecraft server is wired.

mod calls;
mod data;
mod defs;
mod diff;
mod endpoint;
mod extract;
mod fetch;
mod gate;
mod graph;
mod http;
mod listen;
mod live;
mod mcp;
mod query;
mod sanitize;
mod serve;
mod source;
mod store;
#[cfg(test)]
mod tests;
mod tools;
mod update;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Arg, ArgAction, ArgMatches, Command};

use serve::Server;
use store::Store;

fn cli() -> Command {
    let data = Arg::new("data").long("data").value_name("DIR");
    // For the commands that answer from a graph.
    let answering = |command: Command| {
        command
            .arg(
                data.clone()
                    .help("Answer from the published graphs in this directory."),
            )
            .arg(
                Arg::new("no-docs")
                    .long("no-docs")
                    .action(ArgAction::SetTrue)
                    .help("Leave out the comments and descriptions of Pumpkin's authors."),
            )
    };
    let tools = tools::TOOLS.iter().map(|tool| {
        let args = tool.args.iter().map(|arg| {
            let new = Arg::new(arg.name).help(arg.description);
            if arg.required {
                new.required(true)
            } else {
                new.long(arg.name)
            }
        });
        let command = Command::new(tool.name).about(tool.title);
        answering(command.long_about(tool.description).args(args))
    });
    Command::new("pumpkin-callmap")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Unofficial code map of the Pumpkin Minecraft server")
        .subcommand_required(true)
        .subcommands(tools)
        .subcommand(answering(
            Command::new("mcp").about("Offer these tools over MCP on stdin and stdout"),
        ))
        .subcommand(serve_command(data))
        .subcommand(
            Command::new("fetch")
                .about("Download the published graphs with git")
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
                .about("Check every graph in a directory of published graphs")
                .arg(Arg::new("dir").required(true)),
        )
        .subcommand(
            Command::new("index")
                .about("Build the graph of one commit and print its SHA-256")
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
                .about("Refresh a directory of published graphs and reports from a checkout")
                .arg(Arg::new("dir").required(true))
                .arg(
                    Arg::new("accept-loss")
                        .long("accept-loss")
                        .action(ArgAction::SetTrue)
                        .help("Publish even if much of what the last run published is gone."),
                )
                .arg(Arg::new("mir").long("mir").value_name("DIR").help(
                    "Build the call maps of HEAD and of releases from <commit>/<crate>.mir in this \
                     directory, where scripts/mir.sh writes them.",
                )),
        )
}

fn serve_command(data: Arg) -> Command {
    let upstream = "A file with the newest commit of Pumpkin's master. When the graph of master \
                    is more than a week old and of another commit, master gets no answers.";
    Command::new("serve")
        .about("Offer these tools over MCP on HTTP, from graphs held in memory")
        .arg(
            Arg::new("listen")
                .long("listen")
                .value_name("ADDRESS")
                .default_value("127.0.0.1:8787")
                .help("IP:PORT, unix:PATH, or stdin for a Unix socket from systemd."),
        )
        .arg(data.help(
            "The directory of published graphs, read again when it changes. \
             Without it: what `fetch` downloaded.",
        ))
        .arg(
            Arg::new("releases")
                .long("releases")
                .value_name("COUNT")
                .default_value("10")
                .value_parser(clap::value_parser!(usize))
                .help("How many of the newest releases to serve besides master."),
        )
        .arg(
            Arg::new("upstream")
                .long("upstream")
                .value_name("FILE")
                .help(upstream),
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

/// `pumpkin-callmap` in `$XDG_CACHE_HOME` or `~/.cache`.
fn cache() -> Result<PathBuf> {
    let xdg = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let base = xdg
        .filter(|dir| dir.is_absolute())
        .or_else(|| Some(std::env::home_dir()?.join(".cache")))
        .context("there is no home directory for the cache")?;
    Ok(base.join("pumpkin-callmap"))
}

/// Runs one command in `dir` and returns what it prints.
fn run(dir: &Path, cache: &Path, matches: &ArgMatches) -> Result<String> {
    let Some((name, sub)) = matches.subcommand() else {
        return Ok(String::new());
    };
    // Not every command has every option.
    let option = |id: &str| sub.try_get_one::<String>(id).ok().flatten();
    let flag = |id: &str| matches!(sub.try_get_one::<bool>(id), Ok(Some(true)));
    let given = |id: &str| option(id).map_or("", String::as_str);
    let data = option("data").map(String::as_str);
    let store = Store::new(dir, cache, data, !flag("no-docs"));
    match name {
        "mcp" => {
            mcp::serve(&store, io::stdin().lock(), io::stdout().lock())?;
            Ok(String::new())
        }
        "serve" => {
            let data = data.map_or_else(|| cache.join("data"), |data| dir.join(data));
            let upstream = option("upstream").map(|file| dir.join(file));
            let releases = sub.get_one("releases").copied().unwrap_or_default();
            serve::run(&Server::new(data, releases, upstream)?, given("listen"))
        }
        "fetch" => fetch::run(dir, cache, given("from")),
        "verify-data" => Ok(data::verify(&dir.join(given("dir")))?.list()),
        "index" => {
            let graph = store::index(&store::checkout(dir)?, given("commit"))?;
            if let Some(out) = option("out") {
                graph.save(&dir.join(out))?;
            }
            Ok(format!("{}  {}\n", graph.sha256, graph.meta["commit"]))
        }
        "update" => {
            let (repo, data) = (store::checkout(dir)?, dir.join(given("dir")));
            let mir = option("mir").map(|mir| dir.join(mir));
            update::run(&store, &repo, &data, mir.as_deref(), flag("accept-loss"))
        }
        _ => {
            let tool = tools::find(name).context("no such tool")?;
            let args = tool.args.iter().filter_map(|arg| {
                let value = option(arg.name)?.as_str();
                Some((arg.name.to_string(), value.into()))
            });
            query::run(&store, name, &tool.arguments(&args.collect())?)
        }
    }
}
