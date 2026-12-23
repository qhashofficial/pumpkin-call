//! Decides whether new graphs may replace the published ones. A refactoring in Pumpkin can hide
//! a whole layer from an extractor without an error, and this is where that shows.

use std::collections::BTreeMap;
use std::{error, fmt};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::calls::CallMap;
use crate::data::{Index, Release};
use crate::graph::{Edge, Graph, s};

/// Percent of the nodes or edges of a kind that `master` may lose between two runs.
const LOSS: usize = 20;
/// Warnings that may come between two runs.
const WARNINGS: usize = 5;

/// Why nothing is published.
#[derive(Debug)]
pub struct Refused(pub Vec<String>);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "nothing is published:")?;
        self.0
            .iter()
            .try_for_each(|reason| write!(f, "\n- {reason}"))
    }
}

impl error::Error for Refused {}

/// Something `canaries.toml` says about a node.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fact {
    node: String,
    r#in: Option<String>,
    out: Option<String>,
    platform: Option<String>,
}

impl Fact {
    fn holds(&self, graph: &Graph) -> bool {
        let on = |e: &Edge| {
            let platform = self.platform.as_deref();
            platform.is_none_or(|p| s(&e.data, "platform") == p)
        };
        let node = &self.node;
        graph.node(node).is_some()
            && self
                .r#in
                .iter()
                .all(|kind| graph.in_edges(node).any(|e| e.kind == *kind && on(e)))
            && self
                .out
                .iter()
                .all(|kind| graph.out_edges(node).any(|e| e.kind == *kind && on(e)))
    }
}

impl fmt::Display for Fact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.node)?;
        self.r#in
            .iter()
            .try_for_each(|kind| write!(f, " <- {kind}"))?;
        self.out
            .iter()
            .try_for_each(|kind| write!(f, " -> {kind}"))?;
        self.platform
            .iter()
            .try_for_each(|platform| write!(f, " ({platform})"))
    }
}

fn facts() -> Result<Vec<Fact>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Canaries {
        facts: Vec<Fact>,
    }
    let canaries: Canaries =
        toml::from_str(include_str!("../canaries.toml")).context("canaries.toml")?;
    Ok(canaries.facts)
}

/// Nodes and edges of each kind, and what the call map has.
pub fn counts(graph: &Graph, calls: Option<&CallMap>) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    if let Some(calls) = calls {
        counts.insert("compiled function".into(), calls.definitions.len());
        let passed = calls.sites.iter().filter(|site| site.passed).count();
        counts.insert("compiled call".into(), calls.sites.len() - passed);
        counts.insert("function passed on".into(), passed);
    }
    let nodes = graph.nodes.iter().map(|n| &n.kind);
    for kind in nodes.chain(graph.edges.iter().map(|e| &e.kind)) {
        *counts.entry(kind.clone()).or_default() += 1;
    }
    counts
}

/// Checks the graph and the call map of `master` and the releases that come with it, on their
/// own and against the `previous` ones they replace.
pub fn check(
    master: &Graph,
    calls: Option<&CallMap>,
    releases: &[Release],
    previous: Option<&Index>,
) -> Result<()> {
    let mut reasons = Vec::new();
    if let Some(previous) = previous {
        let now = counts(master, calls);
        for (kind, before) in &previous.master.counts {
            let now = now.get(kind).copied().unwrap_or(0);
            if now * 100 < before * (100 - LOSS) {
                reasons.push(format!("`{kind}` went from {before} to {now}"));
            }
        }
        let (before, now) = (previous.master.warnings, master.warnings.len());
        if now > before + WARNINGS {
            reasons.push(format!("the warnings went from {before} to {now}"));
        }
        for old in &previous.releases {
            let (tag, old) = (&old.tag, &old.graph.commit);
            match releases.iter().find(|r| r.tag == *tag) {
                None => reasons.push(format!("release {tag} is gone")),
                Some(new) if new.graph.commit != *old => {
                    let new = &new.graph.commit;
                    reasons.push(format!(
                        "release {tag} is now {new:.12} instead of {old:.12}"
                    ));
                }
                Some(_) => {}
            }
        }
    }
    let facts = facts()?;
    let missing = facts.iter().filter(|fact| !fact.holds(master));
    reasons.extend(missing.map(|fact| format!("{fact} is missing")));
    if !reasons.is_empty() {
        return Err(Refused(reasons).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::data::{GraphFile, Master, Tool};
    use crate::extract;
    use crate::graph::Node;
    use crate::tests::fixture;

    fn graph() -> Result<Graph> {
        let dir = tempfile::tempdir()?;
        fixture(dir.path())?;
        extract::index(dir.path())
    }

    #[test]
    fn a_graph_without_one_of_the_facts_is_refused() -> Result<()> {
        check(&graph()?, None, &[], None)?;
        for fact in facts()? {
            let mut lost = graph()?;
            if fact.r#in.is_none() && fact.out.is_none() {
                lost.nodes.retain(|n| n.key != fact.node);
            }
            lost.edges.retain(|e| {
                let (end, kind) = match &fact.r#in {
                    Some(kind) => (&e.dst, Some(kind)),
                    None => (&e.src, fact.out.as_ref()),
                };
                let platform = e.data.get("platform").and_then(|p| p.as_str());
                *end != fact.node
                    || Some(&e.kind) != kind
                    || fact
                        .platform
                        .as_deref()
                        .is_some_and(|p| Some(p) != platform)
            });
            lost.finish();
            let refused = check(&lost, None, &[], None)
                .err()
                .context(fact.node.clone())?;
            let refused = refused.to_string();
            assert!(refused.contains(&fact.node), "{refused}");
            // Losing one fact is one reason.
            assert_eq!(refused.lines().count(), 2, "{refused}");
        }
        Ok(())
    }

    #[test]
    fn every_layer_has_a_fact() -> Result<()> {
        let graph = graph()?;
        let facts = facts()?;
        let mut kinds: BTreeSet<&str> = facts
            .iter()
            .flat_map(|f| [&f.r#in, &f.out].into_iter().flatten())
            .map(String::as_str)
            .collect();
        for fact in &facts {
            kinds.insert(&graph.node(&fact.node).context(fact.node.clone())?.kind);
        }
        // Every other layer hangs on functions and files, and commands on their permissions.
        kinds.extend(["file", "fn", "permission"]);
        let counts = counts(&graph, None);
        let all: BTreeSet<&str> = counts.keys().map(String::as_str).collect();
        assert_eq!(all, kinds);
        Ok(())
    }

    /// An index whose `master` had these nodes and edges.
    fn index(counts: BTreeMap<String, usize>, warnings: usize) -> Index {
        let graph = GraphFile {
            commit: "0".repeat(40),
            commit_date: String::new(),
            sha256: String::new(),
            calls: None,
            calls_schema: None,
        };
        Index {
            schema: String::new(),
            tool: Tool {
                version: String::new(),
                commit: None,
            },
            master: Master {
                graph,
                indexed_at: 0,
                counts,
                warnings,
            },
            releases: Vec::new(),
            log: Vec::new(),
        }
    }

    #[test]
    fn a_kind_may_lose_a_fifth() -> Result<()> {
        let mut graph = graph()?;
        for i in 0..80 {
            graph.add(Node {
                key: format!("sign:{i}"),
                kind: "sign".into(),
                ..Node::default()
            });
        }
        let now = counts(&graph, None);
        let refusal = |kind: &str, before: usize| {
            let mut counts = now.clone();
            counts.insert(kind.into(), before);
            let refused = check(&graph, None, &[], Some(&index(counts, 0))).err();
            refused.map(|e| e.to_string())
        };
        for before in [0, 80, 100] {
            assert_eq!(refusal("sign", before), None);
        }
        let reason = |text: &str| Some(format!("nothing is published:\n- {text}"));
        assert_eq!(refusal("sign", 101), reason("`sign` went from 101 to 80"));
        assert_eq!(refusal("lamp", 1), reason("`lamp` went from 1 to 0"));
        Ok(())
    }

    #[test]
    fn a_graph_may_bring_five_warnings() -> Result<()> {
        let mut graph = graph()?;
        graph.warnings = vec!["odd".into(); 7];
        let counts = counts(&graph, None);
        check(&graph, None, &[], Some(&index(counts.clone(), 2)))?;
        let refused = check(&graph, None, &[], Some(&index(counts, 1))).err();
        assert_eq!(
            refused.context("warnings")?.to_string(),
            "nothing is published:\n- the warnings went from 1 to 7"
        );
        Ok(())
    }

    #[test]
    fn a_published_release_stays_what_it_is() -> Result<()> {
        let graph = graph()?;
        let release = |tag: &str, digit: &str| Release {
            tag: tag.into(),
            graph: GraphFile {
                commit: digit.repeat(40),
                commit_date: String::new(),
                sha256: String::new(),
                calls: None,
                calls_schema: None,
            },
        };
        let mut previous = index(counts(&graph, None), 0);
        previous.releases = vec![release("1.0.0", "1"), release("1.1.0", "2")];
        let more = [
            release("1.0.0", "1"),
            release("1.1.0", "2"),
            release("1.2.0", "3"),
        ];
        check(&graph, None, &more, Some(&previous))?;
        let moved = [release("1.0.0", "4")];
        let refused = check(&graph, None, &moved, Some(&previous))
            .err()
            .context("moved")?;
        assert_eq!(
            refused.to_string(),
            "nothing is published:\n\
             - release 1.0.0 is now 444444444444 instead of 111111111111\n\
             - release 1.1.0 is gone"
        );
        check(&graph, None, &moved, None)
    }
}
