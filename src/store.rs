//! Graphs by ref. The working tree is parsed on every call; a commit is parsed once and
//! cached under `target/pumpkin-codegraph`.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use tempfile::TempDir;

use crate::extract;
use crate::graph::Graph;

/// The ref that means the working tree.
pub const LOCAL: &str = "local";

pub fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .context("running git")?;
    if !out.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The files of `commit` in a temporary directory. The working tree and the repository
/// are left alone.
fn files_of(repo: &Path, commit: &str) -> Result<TempDir> {
    let dir = tempfile::tempdir()?;
    let mut archive = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["archive", commit])
        .stdout(Stdio::piped())
        .spawn()
        .context("running git")?;
    let unpacked = Command::new("tar")
        .arg("-x")
        .arg("-C")
        .arg(dir.path())
        .stdin(archive.stdout.take().context("no output from git")?)
        .status()
        .context("running tar")?;
    if !(archive.wait()?.success() && unpacked.success()) {
        bail!("could not read the files of {commit}");
    }
    remove_links(dir.path())?;
    Ok(dir)
}

/// Removes symbolic links, which could lead a reader out of `dir`.
fn remove_links(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            fs::remove_file(entry.path())?;
        } else if kind.is_dir() {
            remove_links(&entry.path())?;
        }
    }
    Ok(())
}

/// The commit a tag, a branch or any other git revision names in `repo`.
fn commit_of(repo: &Path, spec: &str) -> Result<String> {
    let commit = format!("{spec}^{{commit}}");
    let Ok(commit) = git(repo, &["rev-parse", "--verify", "--quiet", &commit]) else {
        bail!("`{spec}` is not a git ref here; use a tag, a branch, a commit or `{LOCAL}`");
    };
    Ok(commit)
}

/// Builds the graph of the commit `spec` names in `repo`.
pub fn index(repo: &Path, spec: &str) -> Result<Graph> {
    let commit = commit_of(repo, spec)?;
    let mut graph = extract::index(files_of(repo, &commit)?.path())?;
    // Git knows only the commit of a submodule, not its files.
    for entry in git(repo, &["ls-tree", "-r", &commit])?.lines() {
        if let Some((_, path)) = entry.split_once('\t')
            && entry.starts_with("160000")
        {
            let warning = format!("{path} is a git submodule and is not in this graph");
            graph.warnings.push(warning);
        }
    }
    let date = git(repo, &["log", "-1", "--format=%cI", &commit])?;
    graph.meta.insert("commit".into(), commit);
    graph.meta.insert("commit_date".into(), date);
    graph.seal()
}

/// The graph for `spec`: `local` (the working tree of `repo`) or any git ref of `repo`.
pub fn open(repo: &Path, spec: &str) -> Result<Graph> {
    if spec == LOCAL {
        return extract::index(repo)?.seal();
    }
    let commit = commit_of(repo, spec)?;
    let cache = repo.join(format!("target/pumpkin-codegraph/{commit}.json.gz"));
    if let Some(graph) = Graph::load(&cache) {
        return Ok(graph);
    }
    let graph = index(repo, &commit)?;
    graph.save(&cache)?;
    Ok(graph)
}
