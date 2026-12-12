//! Answers questions about how the Pumpkin Minecraft server is wired.

mod defs;
mod diff;
mod extract;
mod graph;
mod mcp;
mod query;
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
use clap::{Arg, Command};

fn cli() -> Command {
    let mut cli = Command::new("pumpkin-codegraph")
        .about("Unofficial code map of the Pumpkin Minecraft server.")
        .subcommand_required(true)
        .arg(Arg::new("ref").long("ref").global(true).help(
            "Graph to ask: `local` (the working tree, default), a release tag or any git ref.",
        ));
    for (name, about, args) in query::QUERIES {
        cli = cli.subcommand(
            Command::new(name)
                .about(about)
                .args(args.iter().map(|arg| Arg::new(arg).required(true))),
        );
    }
    cli.subcommand(Command::new("mcp").about("Serve the queries over MCP on stdin and stdout."))
        .subcommand(
            Command::new("update")
                .about("Refresh the graphs and reports published from a directory (run by CI).")
                .arg(Arg::new("dir").required(true)),
        )
}

#[expect(clippy::print_stderr, reason = "the CLI reports errors on stderr")]
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let matches = cli().get_matches();
    let root = store::git(&std::env::current_dir()?, &["rev-parse", "--show-toplevel"])
        .context("run this inside a Pumpkin checkout")?;
    let repo = PathBuf::from(root);
    let Some((name, sub)) = matches.subcommand() else {
        return Ok(());
    };
    // `diff` names its two graphs itself, and the server takes a ref with every call.
    if matches!(name, "diff" | "mcp" | "update") && sub.contains_id("ref") {
        bail!("--ref does not apply to `{name}`");
    }
    if name == "mcp" {
        return mcp::serve(&repo, io::stdin().lock(), io::stdout().lock());
    }
    let args: HashMap<String, String> = sub
        .ids()
        .filter_map(|id| Some((id.to_string(), sub.get_one::<String>(id.as_str())?.clone())))
        .collect();
    let answer = match args.get("dir") {
        Some(dir) if name == "update" => update::run(&repo, Path::new(dir))?,
        _ => query::run(&repo, name, &args)?,
    };
    // A closed pipe (`| head`) is not an error.
    let _ = io::stdout().write_all(answer.as_bytes());
    Ok(())
}
