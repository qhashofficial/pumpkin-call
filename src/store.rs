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
fn files_of(repo: &Path, scratch: &Path, commit: &str) -> Result<TempDir> {
    fs::create_dir_all(scratch)?;
    let dir = tempfile::tempdir_in(scratch)?;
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
    Ok(dir)
}

/// The graph for `spec`: `local` (the working tree of `repo`) or any git ref of `repo`.
pub fn open(repo: &Path, spec: &str) -> Result<Graph> {
    if spec == LOCAL {
        return extract::index(repo);
    }
    let Ok(commit) = git(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{spec}^{{commit}}"),
        ],
    ) else {
        bail!("`{spec}` is not a git ref here; use a tag, a branch, a commit or `{LOCAL}`");
    };
    let cache_dir = repo.join("target/pumpkin-codegraph");
    let cache = cache_dir.join(format!("{commit}.json.gz"));
    if let Some(graph) = Graph::load(&cache) {
        return Ok(graph);
    }
    let files = files_of(repo, &cache_dir, &commit)?;
    let mut graph = extract::index(files.path())?;
    let date = git(repo, &["log", "-1", "--format=%cI", &commit])?;
    graph.meta.insert("commit".into(), commit);
    graph.meta.insert("commit_date".into(), date);
    graph.save(&cache)?;
    Ok(graph)
}
