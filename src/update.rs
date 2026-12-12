//! Brings a directory of published data up to date: the graph of every release tag and of
//! `HEAD`, a report for each commit `HEAD` gained since the last run, and the reports between
//! releases.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::diff;
use crate::graph::{Graph, SCHEMA_VERSION};
use crate::store::{self, git};

/// Merged pull requests are linked here.
const PULLS: &str = "https://github.com/Pumpkin-MC/Pumpkin/pull/";
/// Commits that get a report of their own in one run. Older ones share the first report.
const REPORTS: usize = 40;
/// Commits kept in the log and listed in the README.
const LOG: usize = 500;
const LISTED: usize = 30;

pub fn run(repo: &Path, data: &Path) -> Result<String> {
    let mut log = String::new();
    let head = git(repo, &["rev-parse", "HEAD"])?;
    let index: Value = fs::read_to_string(data.join("index.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}));
    // Graphs written under another schema are built again.
    let current = index["schema"] == json!(SCHEMA_VERSION);
    let stored = |commit: &str| data.join("graphs").join(format!("{commit}.json.gz"));
    let open = |commit: &str| store::open(repo, commit);

    let mut tags = Vec::new();
    let listed = git(
        repo,
        &[
            "tag",
            "--list",
            "[0-9]*",
            "--merged",
            "HEAD",
            "--sort=version:refname",
        ],
    )?;
    for tag in listed.lines() {
        let commit = git(repo, &["rev-parse", &format!("{tag}^{{commit}}")])?;
        if !(current && stored(&commit).exists()) {
            open(&commit)?.save(&stored(&commit))?;
            let _ = writeln!(log, "indexed {tag}");
        }
        tags.push((tag.to_string(), commit));
    }

    let previous = index["master"]["commit"].as_str();
    let mut entries = index["log"].as_array().cloned().unwrap_or_default();
    let unchanged = previous == Some(head.as_str()) && current && stored(&head).exists();
    if !unchanged {
        // The reports start from the stored graph of the last run. After a schema change
        // that graph is no use, so its commit is indexed again.
        let before = previous
            .filter(|p| *p != head)
            .and_then(|p| Some((p, Graph::load(&stored(p)).or_else(|| open(p).ok())?)));
        let reported = match before {
            Some((p, before)) => {
                let range = format!("{p}..{head}");
                report_commits(repo, data, &range, before, &open, &mut entries, &mut log)?
            }
            None => None,
        };
        let master = reported.map_or_else(|| open(&head), Ok)?;
        master.save(&stored(&head))?;
    }
    // Graphs of commits that are no longer `master` or a release.
    let kept: HashSet<PathBuf> = tags.iter().map(|(_, c)| stored(c)).collect();
    for entry in fs::read_dir(data.join("graphs"))? {
        let path = entry?.path();
        if path != stored(&head) && !kept.contains(&path) {
            fs::remove_file(path)?;
        }
    }

    for pair in tags.windows(2) {
        let ((a, from), (b, to)) = (&pair[0], &pair[1]);
        let report = data.join(format!("diffs/{a}..{b}.md"));
        if !(current && report.exists()) {
            let title = format!("Changes from {a} to {b}");
            release_report(&report, &title, &stored(from), &stored(to))?;
        }
    }
    if let Some((last, commit)) = tags.last() {
        let title = format!("What the next release brings (since {last})");
        let report = data.join("diffs/next-release.md");
        release_report(&report, &title, &stored(commit), &stored(&head))?;
    }

    let kept = entries.len().saturating_sub(LOG);
    let tags: Vec<Value> = tags
        .iter()
        .map(|(tag, commit)| json!({ "tag": tag, "commit": commit }))
        .collect();
    let index = json!({
        "schema": SCHEMA_VERSION,
        "master": { "commit": head },
        "tags": tags,
        "log": entries.split_off(kept),
    });
    let text = serde_json::to_string_pretty(&index)? + "\n";
    write(&data.join("index.json"), &text)?;
    write(&data.join("README.md"), &readme(&index))?;
    Ok(log)
}

/// Writes a report for each commit of `range` that changed something since `before`, the
/// graph of the commit the range starts after. Returns the graph of the last commit.
fn report_commits(
    repo: &Path,
    data: &Path,
    range: &str,
    mut before: Graph,
    open: &impl Fn(&str) -> Result<Graph>,
    entries: &mut Vec<Value>,
    log: &mut String,
) -> Result<Option<Graph>> {
    // After a rewritten history the old commit is gone: no reports, start over from `HEAD`.
    let commits =
        git(repo, &["rev-list", "--first-parent", "--reverse", range]).unwrap_or_default();
    let commits: Vec<&str> = commits.lines().collect();
    let shared = commits.len().saturating_sub(REPORTS);
    for (i, commit) in commits.iter().enumerate().skip(shared) {
        let new = open(commit)?;
        // Square brackets in a subject would end the link it is shown in.
        let subject = git(repo, &["log", "-1", "--format=%s", commit])?
            .replace('[', "(")
            .replace(']', ")");
        let date = git(repo, &["log", "-1", "--format=%cs", commit])?;
        let pr = pr_number(&subject);
        let title = match pr {
            _ if i == shared && shared > 0 => {
                format!("{} commits on master up to {subject}", shared + 1)
            }
            Some(n) => {
                let plain = subject.trim_end_matches(&format!("(#{n})")).trim_end();
                format!("[#{n}]({PULLS}{n}) {plain}")
            }
            None => subject.clone(),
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
        let _ = writeln!(log, "{} {subject}", &commit[..9]);
        entries
            .push(json!({ "commit": commit, "date": date, "subject": subject, "report": report }));
        before = new;
    }
    Ok((!commits.is_empty()).then_some(before))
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

fn release_report(report: &Path, title: &str, from: &Path, to: &Path) -> Result<()> {
    let (a, b) = (
        Graph::load(from).context("no stored graph")?,
        Graph::load(to).context("no stored graph")?,
    );
    write(report, &diff::markdown(title, &a, &b, &diff::diff(&a, &b)))
}

fn readme(index: &Value) -> String {
    let mut out = String::from(
        "# Pumpkin code graph data\n\nWritten by `pumpkin-codegraph update`. Do not edit by hand.\n\n\
         `graphs/` holds one graph per commit below.\n\n\
         | ref | commit |\n| --- | --- |\n",
    );
    let master = &index["master"];
    let _ = writeln!(
        out,
        "| master | `{}` |",
        master["commit"].as_str().unwrap_or("")
    );
    let tags = index["tags"].as_array().map_or(&[][..], Vec::as_slice);
    for tag in tags.iter().rev() {
        let _ = writeln!(
            out,
            "| {} | `{}` |",
            tag["tag"].as_str().unwrap_or(""),
            tag["commit"].as_str().unwrap_or("")
        );
    }
    out.push_str("\n## Reports\n\n- [What the next release brings](diffs/next-release.md)\n");
    for pair in tags.windows(2).rev() {
        let (a, b) = (
            pair[0]["tag"].as_str().unwrap_or(""),
            pair[1]["tag"].as_str().unwrap_or(""),
        );
        let _ = writeln!(out, "- [{a} to {b}](diffs/{a}..{b}.md)");
    }
    out.push_str("\n## Latest commits on master that changed something\n\n");
    let log = index["log"].as_array().map_or(&[][..], Vec::as_slice);
    for entry in log
        .iter()
        .rev()
        .filter(|e| e["report"].is_string())
        .take(LISTED)
    {
        let _ = writeln!(
            out,
            "- {} [{}]({})",
            entry["date"].as_str().unwrap_or(""),
            entry["subject"].as_str().unwrap_or(""),
            entry["report"].as_str().unwrap_or("")
        );
    }
    out
}
