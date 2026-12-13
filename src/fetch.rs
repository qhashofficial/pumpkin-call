//! Downloads the published graphs: the `data` branch of the pumpkin-codegraph repository, with git.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use crate::data;
use crate::store::{git, unpack};

/// The repository the graphs are published in.
pub const PUBLISHED: &str = "https://github.com/qhashofficial/pumpkin-codegraph";

/// Replaces the graphs in `cache` with those of the repository `from`, a URL or a path seen
/// from `dir`, and returns their list.
pub fn run(dir: &Path, cache: &Path, from: &str) -> Result<String> {
    let path = dir.join(from);
    let from = if path.exists() {
        path.to_str()
    } else {
        Some(from)
    };
    let from = from.context("the path of the repository is not UTF-8")?;

    // Everything happens next to the graphs in use, so the last step is only a rename.
    fs::create_dir_all(cache)?;
    let work = tempfile::tempdir_in(cache)?;
    let clone = "-c transfer.fsckObjects=true clone --quiet --bare --no-local --no-tags \
                 --depth=1 --single-branch --branch=data --";
    let clone: Vec<&str> = clone.split_whitespace().collect();
    git(work.path(), &[&clone[..], &[from, "download.git"]].concat())?;
    let new = work.path().join("new");
    fs::create_dir(&new)?;
    unpack(&work.path().join("download.git"), "HEAD", &new)?;
    let index = data::verify(&new).context("the download is not used")?;

    let current = cache.join("data");
    if current.exists() {
        fs::rename(&current, work.path().join("old"))?;
    }
    fs::rename(&new, &current)?;

    let mut out = String::new();
    for (name, graph) in index.versions() {
        let _ = writeln!(
            out,
            "{name}  {:.12}  {:.10}",
            graph.commit, graph.commit_date
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::graph_path;
    use crate::store::git;
    use crate::tests::Sandbox;

    const FETCH: [&str; 3] = ["fetch", "--from", "../published.git"];
    const ASK: [&str; 2] = ["fires", "PlayerInteractEvent"];

    /// Commits `data` of the sandbox as the only commit of the `data` branch in `published.git`.
    fn publish(sandbox: &Sandbox) -> Result<()> {
        let data = sandbox.path("data");
        if !data.join(".git").exists() {
            let remote = sandbox.path("published.git");
            let remote = remote.to_string_lossy();
            git(&sandbox.path(""), &["init", "--quiet", "--bare", &remote])?;
            git(&data, &["init", "--quiet", "--initial-branch=data"])?;
            git(&data, &["remote", "add", "origin", &remote])?;
        }
        git(&data, &["add", "--all"])?;
        let tree = git(&data, &["write-tree"])?;
        let user = ["-c", "user.name=test", "-c", "user.email=test@example.com"];
        let commit = [&user[..], &["commit-tree", "-m", "data", &tree]].concat();
        let commit = git(&data, &commit)?;
        let target = format!("{commit}:refs/heads/data");
        git(&data, &["push", "--quiet", "--force", "origin", &target])?;
        Ok(())
    }

    fn published() -> Result<Sandbox> {
        let sandbox = Sandbox::new()?;
        sandbox.git(&["tag", "1.0.0"])?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        publish(&sandbox)?;
        Ok(sandbox)
    }

    /// The names in the cache.
    fn cached(sandbox: &Sandbox) -> Result<Vec<String>> {
        let entries = fs::read_dir(sandbox.path("cache"))?;
        let mut names: Vec<String> = entries
            .filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()))
            .collect();
        names.sort();
        Ok(names)
    }

    #[test]
    fn fetched_graphs_answer_outside_a_checkout() -> Result<()> {
        let sandbox = published()?;
        assert!(
            sandbox
                .fail("elsewhere", &ASK)?
                .contains("no published graphs")
        );
        let list = sandbox.run("elsewhere", &FETCH)?;
        assert_eq!(list, sandbox.run("elsewhere", &["refs"])?);
        let answer = sandbox.run("elsewhere", &ASK)?;
        assert!(answer.contains("fires on: java and bedrock"), "{answer}");

        // A second run gets what was published since.
        fs::write(sandbox.path("pumpkin/crates/pumpkin-core/src/lib.rs"), "")?;
        let commit = sandbox.commit("feat: second (#2)")?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        publish(&sandbox)?;
        let list = sandbox.run("elsewhere", &FETCH)?;
        assert!(
            list.starts_with(&format!("master  {}  ", &commit[..12])),
            "{list}"
        );
        assert_eq!(cached(&sandbox)?, ["data", "graphs"]);
        Ok(())
    }

    #[test]
    fn a_bad_download_leaves_the_graphs_alone() -> Result<()> {
        let sandbox = published()?;
        sandbox.run("elsewhere", &FETCH)?;
        let commit = sandbox.git(&["rev-parse", "HEAD"])?;
        let graph = graph_path(&sandbox.path("data"), &commit);
        fs::write(&graph, "not a graph")?;
        publish(&sandbox)?;
        let error = sandbox.fail("elsewhere", &FETCH)?;
        assert!(error.contains("is refused"), "{error}");

        fs::remove_file(sandbox.path("data/index.json"))?;
        publish(&sandbox)?;
        let error = sandbox.fail("elsewhere", &FETCH)?;
        assert!(error.contains("no published graphs in"), "{error}");

        let error = sandbox.fail("elsewhere", &["fetch", "--from", "../nothing.git"])?;
        assert!(error.contains("nothing.git"), "{error}");

        assert!(sandbox.run("elsewhere", &ASK)?.contains("java and bedrock"));
        assert_eq!(cached(&sandbox)?, ["data", "graphs"]);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_download_is_not_followed() -> Result<()> {
        let sandbox = published()?;
        let commit = sandbox.git(&["rev-parse", "HEAD"])?;
        let graph = graph_path(&sandbox.path("data"), &commit);
        let outside = sandbox.path("elsewhere/graph.json.gz");
        fs::rename(&graph, &outside)?;
        std::os::unix::fs::symlink(&outside, &graph)?;
        publish(&sandbox)?;
        let error = sandbox.fail("elsewhere", &FETCH)?;
        assert!(error.contains("is refused"), "{error}");
        Ok(())
    }
}
