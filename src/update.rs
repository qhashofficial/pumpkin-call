//! Brings a directory of published data up to date: the graph of every release tag and of
//! `HEAD`, a report for each commit `HEAD` gained since the last run, and the reports between
//! releases.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

use crate::calls::{self, CallMap};
use crate::data::{
    DataError, GraphFile, Index, LogEntry, Master, Release, Tool, graph_path, plain,
};
use crate::graph::{Graph, SCHEMA_VERSION};
use crate::store::{self, Store, git};
use crate::{diff, gate, sanitize};

/// Merged pull requests are linked here.
const PULLS: &str = "https://github.com/Pumpkin-MC/Pumpkin/pull/";
/// Commits that get a report of their own in one run. Older ones share the first report.
const REPORTS: usize = 40;
/// Commits kept in the log and listed in the README.
const LOG: usize = 500;
const LISTED: usize = 30;

/// Updates `data` from the checkout `repo` and returns what it did. `mir` has a directory with the
/// MIR of a commit for each call map to build, of `HEAD` or of a release. Losing much of what the
/// last run published is an error unless it is accepted.
pub fn run(
    store: &Store,
    repo: &Path,
    data: &Path,
    mir: Option<&Path>,
    accept_loss: bool,
) -> Result<String> {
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

    let mut tags = Vec::new();
    for tag in store::release_tags(repo)?.into_iter().filter(|t| plain(t)) {
        let commit = git(repo, &["rev-parse", &format!("{tag}^{{commit}}")])?;
        tags.push((tag, commit));
    }

    let built = match mir {
        Some(mir) => map_calls(repo, mir, &head, &tags, &mut done)?,
        None => HashMap::new(),
    };
    // A call map stays with its commit, also when that becomes a release.
    let mapped = |commit: &str| -> Option<CallMap> {
        let file = previous.as_ref()?.find(commit)?;
        file.open_calls(data).ok().flatten()
    };
    let kept = mapped(&head);
    let calls = built.get(&head).or(kept.as_ref());

    let mut releases = Vec::new();
    for (tag, commit) in tags {
        let graph = if let Some(graph) = stored(&commit)? {
            graph
        } else {
            let graph = store.built(repo, &commit)?;
            graph.save(&graph_path(data, &commit))?;
            let _ = writeln!(done, "indexed {tag}");
            graph
        };
        let kept = mapped(&commit);
        let calls = built.get(&commit).or(kept.as_ref());
        let graph = GraphFile::new(&graph).with_calls(calls);
        releases.push(Release { tag, graph });
    }

    let last = previous.as_ref().map(|p| &p.master);
    let known = stored(&head)?;
    let new = known.is_none();
    if new && let Some(release) = current.and_then(|index| index.releases.last()) {
        same_extractor(repo, data, release)?;
    }
    let graph = known.map_or_else(|| store.built(repo, &head), Ok)?;
    let replaced = previous.as_ref().filter(|_| !accept_loss);
    gate::check(&graph, calls, &releases, replaced)?;
    if new {
        graph.save(&graph_path(data, &head))?;
    }
    for (commit, calls) in &built {
        calls.save(&calls::path(data, commit))?;
    }
    let master = GraphFile::new(&graph).with_calls(calls);
    let master = match last {
        Some(last) if last.graph == master => last.clone(),
        _ => Master {
            graph: master,
            indexed_at: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
            counts: gate::counts(&graph, calls),
            warnings: graph.warnings.len(),
        },
    };

    let mut log = previous.as_ref().map_or_else(Vec::new, |p| p.log.clone());
    let last = last.map(|last| &last.graph.commit);
    if let Some(last) = last.filter(|last| **last != head) {
        if git(repo, &["cat-file", "-e", last]).is_ok() {
            // The reports start from the graph of the last run. One from another schema is no
            // use, so its commit is indexed again.
            let before = stored(last)?.map_or_else(|| store.built(repo, last), Ok)?;
            let range = format!("{last}..{head}");
            report_commits(store, repo, data, &range, before, &mut log, &mut done)?;
        } else {
            // Somebody rewrote the history, or the clone is shallow.
            let _ = writeln!(done, "no reports: this checkout does not have {last}");
        }
    }
    log.drain(..log.len().saturating_sub(LOG));
    let index = Index {
        schema: SCHEMA_VERSION.into(),
        tool: Tool {
            version: env!("CARGO_PKG_VERSION").into(),
            commit: option_env!("PUMPKIN_CALL_COMMIT").map(str::to_string),
        },
        master,
        releases,
        log,
    };
    release_reports(data, &index, current)?;
    write(&data.join("README.md"), &readme(&index))?;
    index.write(data)?;
    remove_old_graphs(data, &index)?;
    Ok(done)
}

/// The call maps of `head` and of the releases `tags` that have a directory in `mir`. That an old
/// release has none is no reason to keep back a new `master`.
fn map_calls(
    repo: &Path,
    mir: &Path,
    head: &str,
    tags: &[(String, String)],
    done: &mut String,
) -> Result<HashMap<String, CallMap>> {
    let mut built = HashMap::new();
    if mir.join(head).is_dir() {
        built.insert(head.to_string(), calls::build(repo, head, mir)?);
    }
    for (tag, commit) in tags.iter().filter(|(_, c)| c != head) {
        if mir.join(commit).is_dir() {
            match calls::build(repo, commit, mir) {
                Ok(map) => {
                    let _ = writeln!(done, "mapped the calls of {tag}");
                    built.insert(commit.clone(), map);
                }
                Err(error) => {
                    let _ = writeln!(done, "no call map of {tag}: {error:#}");
                }
            }
        }
    }
    if built.is_empty() {
        bail!(
            "{} has no MIR to use of HEAD or of a release\n{done}",
            mir.display()
        );
    }
    Ok(built)
}

/// Checks that this version still builds the graph published for `release`. Published graphs are
/// kept, so with an extractor that changed and a schema that did not, `master` would differ from
/// them in more than what Pumpkin changed.
fn same_extractor(repo: &Path, data: &Path, release: &Release) -> Result<()> {
    let published = release.graph.open(data)?;
    let built = store::index(repo, &release.graph.commit)?;
    let content = |g: Graph| (g.nodes, g.edges, g.warnings);
    if content(published) == content(built) {
        return Ok(());
    }
    let tag = &release.tag;
    let reason = format!("this version builds another graph of release {tag} with the same schema");
    Err(gate::Refused(vec![reason]).into())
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
        let sections = diff::diff(&before, &new, true);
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

/// Writes the reports between releases, unless they are there from the last run on the same
/// graphs, and the one on what `master` has since the last release.
fn release_reports(data: &Path, index: &Index, last: Option<&Index>) -> Result<()> {
    let same = |release: &Release| {
        let before = last.and_then(|index| index.find(&release.tag));
        before.is_some_and(|graph| graph.sha256 == release.graph.sha256)
    };
    let report = |path: PathBuf, title: &str, from: &GraphFile, to: &GraphFile| {
        let (a, b) = (from.open(data)?, to.open(data)?);
        write(
            &path,
            &diff::markdown(title, &a, &b, &diff::diff(&a, &b, true)),
        )
    };
    for pair in index.releases.windows(2) {
        let (from, to) = (&pair[0], &pair[1]);
        let path = data.join(format!("diffs/{}..{}.md", from.tag, to.tag));
        if !(same(from) && same(to) && path.exists()) {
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

/// Removes the graphs and call maps `index` does not name.
fn remove_old_graphs(data: &Path, index: &Index) -> Result<()> {
    let mut kept = HashSet::new();
    for (_, graph) in index.versions() {
        kept.insert(graph_path(data, &graph.commit));
        if graph.calls.is_some() {
            kept.insert(calls::path(data, &graph.commit));
        }
    }
    for directory in ["graphs", "calls"].map(|name| data.join(name)) {
        if !directory.exists() {
            continue;
        }
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            if !kept.contains(&path) {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

fn readme(index: &Index) -> String {
    let mut out = String::from(
        "# Pumpkin code graphs\n\n\
         Written by `pumpkin-call update`. Do not edit by hand.\n\n\
         An index of the source of [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), \
         licensed GPL-3.0-only like the source it quotes.\n\n\
         `graphs/` holds one graph per commit below, and `calls/` the function calls of the \
         compiled server. `index.json` has the SHA-256 of the JSON inside each file.\n\n\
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
    out.push_str("\n## Latest commits on master with a report\n\n");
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
        for odd in ["0/odd", "0,odd"] {
            sandbox.git(&["tag", odd])?;
        }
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
    fn releases_are_found_with_any_settings_of_git() -> Result<()> {
        let sandbox = Sandbox::new()?;
        for tag in ["1.0.0", "1.9.0", "1.10.0"] {
            sandbox.git(&["tag", tag])?;
        }
        // `git tag` prints several names on a line then.
        sandbox.git(&["config", "column.ui", "always"])?;
        let list = sandbox.run("pumpkin", &["refs"])?;
        let names = |list: &str| -> Vec<String> {
            let names = list.lines().filter_map(|line| line.split_once("  "));
            names.map(|(name, _)| name.to_string()).collect()
        };
        assert_eq!(
            names(&list),
            ["local", "master", "1.10.0", "1.9.0", "1.0.0"],
            "{list}"
        );
        sandbox.run("pumpkin", &["update", "../data"])?;
        let list = sandbox.run("elsewhere", &["refs", "--data", "../data"])?;
        assert_eq!(names(&list), ["master", "1.10.0", "1.9.0", "1.0.0"]);
        Ok(())
    }

    #[test]
    fn a_release_from_a_branch_is_indexed() -> Result<()> {
        let sandbox = Sandbox::new()?;
        sandbox.git(&["tag", "1.0.0"])?;
        sandbox.git(&["checkout", "--quiet", "-b", "patch"])?;
        fs::write(sandbox.path("pumpkin/README.md"), "# Pumpkin\n")?;
        let patch = sandbox.commit("fix: patch (#2)")?;
        sandbox.git(&["tag", "1.0.1"])?;
        sandbox.git(&["checkout", "--quiet", "master"])?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        let index = Index::read(&sandbox.path("data"))?;
        let last = index.releases.last().context("a release")?;
        assert_eq!((last.tag.as_str(), &last.graph.commit), ("1.0.1", &patch));
        Ok(())
    }

    #[test]
    fn a_release_that_moved_gets_a_new_report() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let update = ["update", "../data"];
        sandbox.git(&["tag", "1.0.0"])?;
        fs::write(sandbox.path("pumpkin/README.md"), "# Pumpkin\n")?;
        sandbox.commit("docs: say hello (#2)")?;
        sandbox.git(&["tag", "1.0.1"])?;
        sandbox.run("pumpkin", &update)?;
        let report = sandbox.path("data/diffs/1.0.0..1.0.1.md");
        let event = "event `PlayerInteractEvent`";
        assert!(!fs::read_to_string(&report)?.contains(event));

        let fire = "pumpkin/crates/pumpkin-core/src/net/bedrock/play/interact.rs";
        fs::write(
            sandbox.path(fire),
            "impl BedrockClient { pub fn handle_interaction(&self) { PlayerInteractEvent::new(1); } }",
        )?;
        sandbox.commit("fix: add a fire site (#3)")?;
        sandbox.git(&["tag", "--force", "1.0.1"])?;
        let error = sandbox.fail("pumpkin", &update)?;
        assert!(error.contains("release 1.0.1 is now "), "{error}");
        sandbox.run("pumpkin", &["update", "../data", "--accept-loss"])?;
        let report = fs::read_to_string(&report)?;
        assert!(report.contains(event), "{report}");
        Ok(())
    }

    #[test]
    fn a_rewritten_master_is_published() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let update = ["update", "../data"];
        sandbox.run("pumpkin", &update)?;
        let gone = sandbox.git(&["rev-parse", "HEAD"])?;
        sandbox.git(&[
            "commit",
            "--quiet",
            "--amend",
            "--message",
            "feat: begin again",
        ])?;
        sandbox.git(&["reflog", "expire", "--expire=now", "--all"])?;
        sandbox.git(&["prune", "--expire=now"])?;
        assert!(sandbox.git(&["cat-file", "-e", &gone]).is_err());
        let commit = sandbox.git(&["rev-parse", "HEAD"])?;

        // No report can start from a commit that is gone.
        let done = sandbox.run("pumpkin", &update)?;
        assert_eq!(
            done,
            format!("no reports: this checkout does not have {gone}\n")
        );
        let index = Index::read(&sandbox.path("data"))?;
        assert_eq!(index.master.graph.commit, commit);
        assert_eq!(index.log.len(), 0);
        Ok(())
    }

    /// Asserts that `data` holds `published` and maybe graphs no index names yet.
    fn untouched(data: &Path, published: &[(PathBuf, Vec<u8>)]) -> Result<()> {
        let mut now = files(data)?;
        now.retain(|file| published.contains(file) || !file.0.starts_with(data.join("graphs")));
        assert!(now == published, "a published file changed");
        Ok(())
    }

    #[test]
    fn a_lost_layer_is_not_published() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let (data, update) = (sandbox.path("data"), ["update", "../data"]);
        sandbox.run("pumpkin", &update)?;
        let published = files(&data)?;
        // The rows become calls of a macro that no extractor knows.
        let table = sandbox.path("pumpkin/crates/pumpkin-core/src/block/entities/mod.rs");
        let rows = fs::read_to_string(&table)?;
        fs::write(
            &table,
            rows.replace("const FACTORIES", "table! { const FACTORIES") + "}",
        )?;
        sandbox.commit("refactor: move the table (#8)")?;
        let error = sandbox.fail("pumpkin", &update)?;
        assert!(
            error.contains("\n- `block_entity` went from 4 to 0"),
            "{error}"
        );
        assert!(
            error.contains("\n- block_entity:ChestBlockEntity "),
            "{error}"
        );
        untouched(&data, &published)?;
        // The facts have to hold in any case.
        let error = sandbox.fail("pumpkin", &["update", "../data", "--accept-loss"])?;
        assert!(!error.contains(" went from "), "{error}");
        assert!(
            error.contains("\n- block_entity:ChestBlockEntity "),
            "{error}"
        );
        untouched(&data, &published)
    }

    #[test]
    fn a_loss_can_be_accepted() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let (data, update) = (sandbox.path("data"), ["update", "../data"]);
        sandbox.run("pumpkin", &update)?;
        let published = files(&data)?;
        let registry = sandbox.path("pumpkin/crates/pumpkin-core/src/block/registry.rs");
        let code = fs::read_to_string(&registry)?;
        fs::write(
            &registry,
            code.replace("manager.register_override(TrappedChestBlock);", ""),
        )?;
        let commit = sandbox.commit("refactor: drop a block (#9)")?;
        let error = sandbox.fail("pumpkin", &update)?;
        assert_eq!(error, "nothing is published:\n- `block` went from 2 to 1");
        untouched(&data, &published)?;
        sandbox.run("pumpkin", &["update", "../data", "--accept-loss"])?;
        assert_eq!(Index::read(&data)?.master.graph.commit, commit);
        assert_eq!(sandbox.run("pumpkin", &update)?, "");
        Ok(())
    }

    #[test]
    fn a_graph_does_not_name_the_program() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let commit = sandbox.git(&["rev-parse", "HEAD"])?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        let graph = Graph::load(&graph_path(&sandbox.path("data"), &commit))?;
        // Another version of the program gives the same SHA-256 for the same commit.
        assert!(!graph.meta.keys().any(|key| key.starts_with("pumpkin")));
        Ok(())
    }

    #[test]
    fn a_changed_extractor_needs_a_new_schema() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let commit = sandbox.git(&["rev-parse", "HEAD"])?;
        sandbox.git(&["tag", "1.0.0"])?;
        let (data, update) = (sandbox.path("data"), ["update", "../data", "--accept-loss"]);
        sandbox.run("pumpkin", &update)?;
        // The release as an extractor would have seen it that knew one thing less.
        let mut index = Index::read(&data)?;
        let path = graph_path(&data, &commit);
        let mut graph = Graph::load(&path)?;
        graph.nodes.pop().context("a node")?;
        let graph = graph.seal()?;
        graph.save(&path)?;
        index.releases[0].graph = GraphFile::new(&graph);
        index.master.graph = GraphFile::new(&graph);
        index.write(&data)?;
        let published = files(&data)?;
        fs::write(sandbox.path("pumpkin/README.md"), "# Pumpkin\n")?;
        sandbox.commit("docs: say hello (#2)")?;
        let error = sandbox.fail("pumpkin", &update)?;
        assert_eq!(
            error,
            "nothing is published:\n- this version builds another graph of release 1.0.0 with \
             the same schema"
        );
        untouched(&data, &published)
    }

    #[test]
    fn a_new_commit_gets_a_report_and_replaces_the_master_graph() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let update = ["update", "../data"];
        sandbox.run("pumpkin", &update)?;
        let fire = "crates/pumpkin-core/src/net/bedrock/play/interact.rs";
        fs::write(
            sandbox.path("pumpkin").join(fire),
            "impl BedrockClient { pub fn handle_interaction(&self) { PlayerInteractEvent::new(1); } }",
        )?;
        let subject = "fix: add [a](http://b.c) \u{1b}[31m`Vec<u8>` ![x] fire\u{202e} site (#7)";
        let commit = sandbox.commit(subject)?;
        let done = sandbox.run("pumpkin", &update)?;
        let clean = "fix: add [a](http://b.c) `Vec<u8>` ![x] fire site (#7)";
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
        let shown = r"fix: add \[a\](http://b.c) \`Vec\<u8\>\` !\[x\] fire site";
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
