//! Brings a directory of published data up to date: the graph of every release tag and of
//! `HEAD`, a report for each commit `HEAD` gained since the last run, and the reports between
//! releases.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::data::{
    DataError, GraphFile, Index, LogEntry, Master, Release, Tool, graph_path, plain,
};
use crate::graph::{Graph, SCHEMA_VERSION};
use crate::store::{RELEASES, Store, git};
use crate::{diff, sanitize};

/// Merged pull requests are linked here.
const PULLS: &str = "https://github.com/Pumpkin-MC/Pumpkin/pull/";
/// Commits that get a report of their own in one run. Older ones share the first report.
const REPORTS: usize = 40;
/// Commits kept in the log and listed in the README.
const LOG: usize = 500;
const LISTED: usize = 30;

/// Updates `data` from the checkout `repo` and returns what it did.
pub fn run(store: &Store, repo: &Path, data: &Path) -> Result<String> {
    let mut done = String::new();
    let head = git(repo, &["rev-parse", "HEAD"])?;
    let previous = match Index::read(data) {
        Err(DataError::Missing(_)) => None,
        index => Some(index?),
    };
    // Graphs written for another schema are built again.
    let current = previous.as_ref().filter(|p| p.schema == SCHEMA_VERSION);
    let stored = |commit: &str| -> Result<Option<Graph>, DataError> {
        let file = current.and_then(|index| index.find(commit));
        file.map(|file| file.open(data)).transpose()
    };

    let mut releases = Vec::new();
    for (tag, commit) in release_tags(repo)? {
        let graph = if let Some(graph) = stored(&commit)? {
            graph
        } else {
            let graph = store.built(repo, &commit)?;
            graph.save(&graph_path(data, &commit))?;
            let _ = writeln!(done, "indexed {tag}");
            graph
        };
        let graph = GraphFile::new(&graph);
        releases.push(Release { tag, graph });
    }

    let mut log = Vec::new();
    let mut master = None;
    if let Some(previous) = &previous {
        log.clone_from(&previous.log);
        let last = &previous.master;
        if last.graph.commit != head {
            // The reports start from the graph of the last run. One from another schema is no
            // use, so its commit is indexed again; after a rewritten history it is gone.
            let before = stored(&last.graph.commit)?;
            if let Some(before) = before.or_else(|| store.built(repo, &last.graph.commit).ok()) {
                let range = format!("{}..{head}", last.graph.commit);
                report_commits(store, repo, data, &range, before, &mut log, &mut done)?;
            }
        } else if previous.schema == SCHEMA_VERSION {
            master = Some(last.clone());
        }
    }
    let master = if let Some(master) = master {
        master
    } else {
        let graph = store.built(repo, &head)?;
        graph.save(&graph_path(data, &head))?;
        Master {
            graph: GraphFile::new(&graph),
            indexed_at: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        }
    };

    log.drain(..log.len().saturating_sub(LOG));
    let index = Index {
        schema: SCHEMA_VERSION.into(),
        tool: Tool {
            version: env!("CARGO_PKG_VERSION").into(),
            commit: option_env!("PUMPKIN_CODEGRAPH_COMMIT").map(str::to_string),
        },
        master,
        releases,
        log,
    };
    release_reports(data, &index, current.is_some())?;
    write(&data.join("README.md"), &readme(&index))?;
    index.write(data)?;
    remove_old_graphs(data, &index)?;
    Ok(done)
}

/// The release tags `HEAD` contains and their commits, oldest first.
fn release_tags(repo: &Path) -> Result<Vec<(String, String)>> {
    let sort = "--sort=version:refname";
    let tags = git(repo, &["tag", "--list", RELEASES, "--merged", "HEAD", sort])?;
    let tags = tags.lines().filter(|tag| plain(tag));
    tags.map(|tag| {
        let commit = git(repo, &["rev-parse", &format!("{tag}^{{commit}}")])?;
        Ok((tag.to_string(), commit))
    })
    .collect()
}

/// Writes a report for each commit of `range` that changed something since `before`, the
/// graph of the commit the range starts after.
fn report_commits(
    store: &Store,
    repo: &Path,
    data: &Path,
    range: &str,
    mut before: Graph,
    entries: &mut Vec<LogEntry>,
    done: &mut String,
) -> Result<()> {
    let commits = git(repo, &["rev-list", "--first-parent", "--reverse", range])?;
    let commits: Vec<&str> = commits.lines().collect();
    let shared = commits.len().saturating_sub(REPORTS);
    for (i, commit) in commits.iter().enumerate().skip(shared) {
        let new = store.built(repo, commit)?;
        let subject = sanitize::line(&git(repo, &["log", "-1", "--format=%s", commit])?);
        let date = git(repo, &["log", "-1", "--format=%cs", commit])?;
        let pr = pr_number(&subject);
        let title = match pr {
            _ if i == shared && shared > 0 => {
                format!(
                    "{} commits on master up to {}",
                    shared + 1,
                    escape(&subject)
                )
            }
            Some(n) => {
                let plain = subject.trim_end_matches(&format!("(#{n})")).trim_end();
                format!("[#{n}]({PULLS}{n}) {}", escape(plain))
            }
            None => escape(&subject),
        };
        let sections = diff::diff(&before, &new);
        let report = sections.iter().any(|s| !s.is_empty()).then(|| {
            let number = pr.map(|n| format!("-pr{n}")).unwrap_or_default();
            format!("diffs/master/{date}-{}{number}.md", &commit[..9])
        });
        if let Some(report) = &report {
            let text = diff::markdown(&title, &before, &new, &sections);
            write(&data.join(report), &text)?;
        }
        let _ = writeln!(done, "{} {subject}", &commit[..9]);
        entries.push(LogEntry {
            commit: (*commit).to_string(),
            date,
            subject,
            report,
        });
        before = new;
    }
    Ok(())
}

/// Text that is shown as it is in Markdown.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if r"\`*[]<>".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `feat(x): thing (#5056)` -> 5056.
fn pr_number(subject: &str) -> Option<u64> {
    let (_, number) = subject.trim_end().strip_suffix(')')?.rsplit_once("(#")?;
    number.parse().ok()
}

fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

/// Writes the reports between releases, unless `keep` and they are there already, and the one
/// on what `master` has since the last release.
fn release_reports(data: &Path, index: &Index, keep: bool) -> Result<()> {
    let report = |path: PathBuf, title: &str, from: &GraphFile, to: &GraphFile| {
        let (a, b) = (from.open(data)?, to.open(data)?);
        write(&path, &diff::markdown(title, &a, &b, &diff::diff(&a, &b)))
    };
    for pair in index.releases.windows(2) {
        let (from, to) = (&pair[0], &pair[1]);
        let path = data.join(format!("diffs/{}..{}.md", from.tag, to.tag));
        if !(keep && path.exists()) {
            let title = format!("Changes from {} to {}", from.tag, to.tag);
            report(path, &title, &from.graph, &to.graph)?;
        }
    }
    if let Some(last) = index.releases.last() {
        let title = format!("What the next release brings (since {})", last.tag);
        let path = data.join("diffs/next-release.md");
        report(path, &title, &last.graph, &index.master.graph)?;
    }
    Ok(())
}

/// Removes the graphs `index` does not name.
fn remove_old_graphs(data: &Path, index: &Index) -> Result<()> {
    let kept: HashSet<PathBuf> = index
        .versions()
        .map(|(_, graph)| graph_path(data, &graph.commit))
        .collect();
    for entry in fs::read_dir(data.join("graphs"))? {
        let path = entry?.path();
        if !kept.contains(&path) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn readme(index: &Index) -> String {
    let mut out = String::from(
        "# Pumpkin code graphs\n\n\
         Written by `pumpkin-codegraph update`. Do not edit by hand.\n\n\
         An unofficial index of the source of [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), \
         licensed GPL-3.0-only like the source it quotes.\n\n\
         `graphs/` holds one graph per commit below. `index.json` has the SHA-256 of the JSON \
         inside each file.\n\n\
         | version | commit | date |\n| --- | --- | --- |\n",
    );
    for (name, graph) in index.versions() {
        let date = graph.commit_date.get(..10).unwrap_or("");
        let _ = writeln!(out, "| {name} | `{}` | {date} |", graph.commit);
    }
    out.push_str("\n## Reports\n\n");
    if !index.releases.is_empty() {
        out.push_str("- [What the next release brings](diffs/next-release.md)\n");
    }
    for pair in index.releases.windows(2).rev() {
        let (a, b) = (&pair[0].tag, &pair[1].tag);
        let _ = writeln!(out, "- [{a} to {b}](diffs/{a}..{b}.md)");
    }
    out.push_str("\n## Latest commits on master that changed something\n\n");
    let reported = index.log.iter().rev().filter_map(|entry| {
        let report = entry.report.as_ref()?;
        let subject = escape(&entry.subject);
        Some(format!("- {} [{subject}]({report})", entry.date))
    });
    for line in reported.take(LISTED) {
        let _ = writeln!(out, "{line}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Sandbox;

    /// Every file under `dir` with its content.
    fn files(dir: &Path) -> Result<Vec<(PathBuf, Vec<u8>)>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                out.extend(files(&path)?);
            } else {
                let content = fs::read(&path)?;
                out.push((path, content));
            }
        }
        out.sort();
        Ok(out)
    }

    #[test]
    fn a_run_without_new_commits_changes_nothing() -> Result<()> {
        let sandbox = Sandbox::new()?;
        sandbox.git(&["tag", "1.0.0"])?;
        sandbox
            .git(&["tag", "0/not a release"])
            .err()
            .context("git takes no spaces")?;
        sandbox.git(&["tag", "0/odd"])?;
        let update = ["update", "../data"];
        assert_eq!(sandbox.run("pumpkin", &update)?, "indexed 1.0.0\n");
        let first = files(&sandbox.path("data"))?;
        let names: Vec<&Path> = first
            .iter()
            .filter_map(|(path, _)| path.strip_prefix(sandbox.path("data")).ok())
            .collect();
        let commit = sandbox.git(&["rev-parse", "HEAD"])?;
        assert_eq!(
            names,
            [
                Path::new("README.md"),
                Path::new("diffs/next-release.md"),
                Path::new(&format!("graphs/{commit}.json.gz")),
                Path::new("index.json"),
            ]
        );
        assert_eq!(sandbox.run("pumpkin", &update)?, "");
        assert!(files(&sandbox.path("data"))? == first, "a file changed");
        Ok(())
    }

    #[test]
    fn a_new_commit_gets_a_report_and_replaces_the_master_graph() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let update = ["update", "../data"];
        sandbox.run("pumpkin", &update)?;
        let fire = "crates/pumpkin-core/src/net/bedrock/play/inventory_action.rs";
        fs::write(sandbox.path("pumpkin").join(fire), "")?;
        let subject = "fix: stop [a](http://b.c) \u{1b}[31m`Vec<u8>` ![x] fire\u{202e} site (#7)";
        let commit = sandbox.commit(subject)?;
        let done = sandbox.run("pumpkin", &update)?;
        let clean = "fix: stop [a](http://b.c) `Vec<u8>` ![x] fire site (#7)";
        assert_eq!(done, format!("{} {clean}\n", &commit[..9]));

        let data = sandbox.path("data");
        let index = Index::read(&data)?;
        assert_eq!(index.master.graph.commit, commit);
        let entry = index.log.last().context("a log entry")?;
        assert_eq!(entry.subject, clean);
        let report = entry.report.as_ref().context("a report")?;
        assert_eq!(
            *report,
            format!("diffs/master/{}-{}-pr7.md", entry.date, &commit[..9])
        );
        let report = fs::read_to_string(data.join(report))?;
        assert!(report.contains("event `PlayerInteractEvent`"), "{report}");
        // Nothing in a subject is markup where it is shown.
        let shown = r"fix: stop \[a\](http://b.c) \`Vec\<u8\>\` !\[x\] fire site";
        let title = format!("# [#7]({PULLS}7) {shown}\n");
        assert!(report.starts_with(&title), "{report}");
        let readme = fs::read_to_string(data.join("README.md"))?;
        assert!(
            readme.contains(&format!("[{shown} (#7)](diffs/master/")),
            "{readme}"
        );
        assert_eq!(fs::read_dir(data.join("graphs"))?.count(), 1);
        Ok(())
    }
}
