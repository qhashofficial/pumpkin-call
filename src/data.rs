//! A directory of published graphs. `index.json` names the commits it covers and the sum of
//! each graph, `graphs/<commit>.json.gz` holds them and `calls/<commit>.json.gz` the call maps.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{error, fmt, fs, io, iter};

use anyhow::{Error, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::calls::{self, CallMap};
use crate::graph::{Graph, SCHEMA_VERSION};

/// The name of the newest indexed commit.
pub const MASTER: &str = "master";

const INDEX: &str = "index.json";

#[derive(PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    pub schema: String,
    /// The pumpkin-callmap that wrote the directory.
    pub tool: Tool,
    pub master: Master,
    /// Oldest first.
    pub releases: Vec<Release>,
    /// Commits `master` gained, oldest first.
    pub log: Vec<LogEntry>,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    pub version: String,
    /// The commit it was built from, if the build was told.
    pub commit: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Master {
    #[serde(flatten)]
    pub graph: GraphFile,
    /// Unix time.
    pub indexed_at: u64,
    /// Nodes and edges of each kind, to notice when a layer gets lost.
    pub counts: BTreeMap<String, usize>,
    pub warnings: usize,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub tag: String,
    #[serde(flatten)]
    pub graph: GraphFile,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub commit: String,
    pub date: String,
    pub subject: String,
    /// The report on the commit, if there was anything to report.
    pub report: Option<String>,
}

/// One file under `graphs/`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphFile {
    pub commit: String,
    pub commit_date: String,
    /// SHA-256 of the JSON inside the file.
    pub sha256: String,
    /// SHA-256 of the JSON in `calls/<commit>.json.gz`, if this commit has a call map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calls: Option<String>,
    /// The schema of that map. A release with an older one than `master` gets a new map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calls_schema: Option<String>,
}

/// Why a data directory or one of its graphs cannot be used.
#[derive(Debug)]
pub enum DataError {
    /// The directory has no `index.json`.
    Missing(PathBuf),
    /// `index.json` is not what `pumpkin-callmap update` writes.
    Index(String),
    /// The directory was written for another schema.
    Schema(String),
    /// The graph of a commit is not the one `index.json` names.
    Graph { commit: String, reason: String },
    /// The same for a call map.
    Calls { commit: String, reason: String },
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(dir) => write!(f, "no published graphs in {}", dir.display()),
            Self::Index(reason) => write!(f, "{INDEX} cannot be read: {reason}"),
            Self::Schema(found) => write!(
                f,
                "the published graphs have schema {found} and this pumpkin-callmap reads schema \
                 {SCHEMA_VERSION}: update pumpkin-callmap or run `pumpkin-callmap fetch` again"
            ),
            Self::Graph { commit, reason } => {
                write!(f, "the graph of {commit} is refused: {reason}")
            }
            Self::Calls { commit, reason } => {
                write!(f, "the call map of {commit} is refused: {reason}")
            }
        }
    }
}

impl error::Error for DataError {}

impl Index {
    /// Reads `index.json` of `dir`, whatever schema its graphs have.
    pub fn read(dir: &Path) -> Result<Self, DataError> {
        let text = match fs::read_to_string(dir.join(INDEX)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(DataError::Missing(dir.to_path_buf()));
            }
            text => text.map_err(|e| DataError::Index(e.to_string()))?,
        };
        let value: Value =
            serde_json::from_str(&text).map_err(|e| DataError::Index(e.to_string()))?;
        let schema = value["schema"].as_str().unwrap_or("").to_string();
        let index: Self = serde_json::from_value(value).map_err(|e| {
            if schema == SCHEMA_VERSION {
                DataError::Index(e.to_string())
            } else {
                DataError::Schema(schema)
            }
        })?;
        // The commits become paths and the rest is printed.
        for (name, graph) in index.versions() {
            if !(plain(name)
                && plain(&graph.commit_date)
                && hex(&graph.commit, 40)
                && hex(&graph.sha256, 64)
                && graph.calls.iter().all(|sum| hex(sum, 64)))
            {
                return Err(DataError::Index(format!("bad entry for {name:?}")));
            }
        }
        Ok(index)
    }

    /// Reads `index.json` of `dir` if its graphs can be read too.
    pub fn open(dir: &Path) -> Result<Self, DataError> {
        let index = Self::read(dir)?;
        if index.schema != SCHEMA_VERSION {
            return Err(DataError::Schema(index.schema));
        }
        Ok(index)
    }

    pub fn write(&self, dir: &Path) -> io::Result<()> {
        fs::write(dir.join(INDEX), serde_json::to_string_pretty(self)? + "\n")
    }

    /// The names of the graphs: `master`, then the releases from the newest.
    pub fn versions(&self) -> impl Iterator<Item = (&str, &GraphFile)> {
        let releases = self.releases.iter().rev();
        iter::once((MASTER, &self.master.graph)).chain(releases.map(|r| (r.tag.as_str(), &r.graph)))
    }

    /// One line for each graph.
    pub fn list(&self) -> String {
        self.versions()
            .fold(String::new(), |mut out, (name, graph)| {
                let (commit, date) = (&graph.commit, &graph.commit_date);
                let _ = writeln!(out, "{name}  {commit:.12}  {date:.10}");
                out
            })
    }

    /// The error for a version without a call map.
    pub fn no_calls(&self, spec: &str) -> Error {
        let mapped = self.versions().filter(|(_, graph)| graph.calls.is_some());
        let mapped: Vec<String> = mapped
            .map(|(name, graph)| format!("{name} ({:.12})", graph.commit))
            .collect();
        let mapped = if mapped.is_empty() {
            "none at the moment".into()
        } else {
            mapped.join(", ")
        };
        anyhow!(
            "`{spec}` has no map of function calls, so search the source instead. Versions with one: {mapped}"
        )
    }

    /// The graph with this name, or of the commit that starts with these 7 or more digits. A
    /// release has the versions of the game behind a `+`, which can be left out.
    pub fn find(&self, name: &str) -> Option<&GraphFile> {
        let short = |version: &str| version.split_once('+').is_some_and(|(of, _)| of == name);
        self.versions()
            .find(|(version, _)| *version == name)
            .or_else(|| self.versions().find(|(version, _)| short(version)))
            .or_else(|| {
                self.versions()
                    .find(|(_, graph)| name.len() >= 7 && graph.commit.starts_with(name))
            })
            .map(|(_, graph)| graph)
    }
}

/// Whether `name` is made only of the characters versions and dates have.
pub fn plain(name: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "+-._:".contains(c);
    (1..=64).contains(&name.len()) && name.chars().all(allowed)
}

/// Reads everything `index.json` names and returns the index.
pub fn verify(dir: &Path) -> Result<Index, DataError> {
    let index = Index::open(dir)?;
    for (_, graph) in index.versions() {
        graph.open(dir)?;
        graph.open_calls(dir)?;
    }
    Ok(index)
}

/// Whether `text` is a commit or a sum with this many digits.
pub fn hex(text: &str, digits: usize) -> bool {
    text.len() == digits && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Where the graph of `commit` is in `dir`.
pub fn graph_path(dir: &Path, commit: &str) -> PathBuf {
    dir.join("graphs").join(format!("{commit}.json.gz"))
}

impl GraphFile {
    pub fn new(graph: &Graph) -> Self {
        Self {
            commit: graph.meta["commit"].clone(),
            commit_date: graph.meta["commit_date"].clone(),
            sha256: graph.sha256.clone(),
            calls: None,
            calls_schema: None,
        }
    }

    pub fn with_calls(mut self, map: Option<&CallMap>) -> Self {
        self.calls = map.map(|map| map.sha256.clone());
        self.calls_schema = map.map(|map| map.schema().to_string());
        self
    }

    /// Reads the call map from `dir`, if this commit has one, and checks it like the graph.
    pub fn open_calls(&self, dir: &Path) -> Result<Option<CallMap>, DataError> {
        let Some(named) = &self.calls else {
            return Ok(None);
        };
        let refused = |reason| DataError::Calls {
            commit: self.commit.clone(),
            reason,
        };
        let map = CallMap::load(&calls::path(dir, &self.commit))
            .map_err(|e| refused(format!("{e:#}")))?;
        if map.sha256 != *named || map.commit != self.commit {
            let (found, commit) = (&map.sha256, &map.commit);
            return Err(refused(format!(
                "it is of {commit} with SHA-256 {found}, {INDEX} has {named}"
            )));
        }
        Ok(Some(map))
    }

    /// Reads the graph from `dir` and checks that it is the one described here.
    pub fn open(&self, dir: &Path) -> Result<Graph, DataError> {
        let refused = |reason| DataError::Graph {
            commit: self.commit.clone(),
            reason,
        };
        let graph =
            Graph::load(&graph_path(dir, &self.commit)).map_err(|e| refused(format!("{e:#}")))?;
        if graph.sha256 != self.sha256 {
            let (found, named) = (&graph.sha256, &self.sha256);
            return Err(refused(format!(
                "its SHA-256 is {found}, {INDEX} has {named}"
            )));
        }
        Ok(graph)
    }
}

#[cfg(test)]
mod tests {
    use anyhow::{Context, Result};
    use serde_json::json;

    use super::*;
    use crate::tests::Sandbox;

    /// A data directory with the fixture as release `1.0.0` and as `master`.
    fn published() -> Result<Sandbox> {
        let sandbox = Sandbox::new()?;
        sandbox.git(&["tag", "1.0.0"])?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        Ok(sandbox)
    }

    fn edit(sandbox: &Sandbox, change: impl Fn(&mut Value)) -> Result<()> {
        let file = sandbox.path("data").join(INDEX);
        let mut index: Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
        change(&mut index);
        fs::write(file, index.to_string())?;
        Ok(())
    }

    const ASK: [&str; 4] = ["fires", "PlayerInteractEvent", "--data", "../data"];

    #[test]
    fn verify_data_reads_every_graph() -> Result<()> {
        let sandbox = published()?;
        let release = sandbox.git(&["rev-parse", "HEAD"])?;
        fs::write(sandbox.path("pumpkin/README.md"), "# Pumpkin\n")?;
        let master = sandbox.commit("docs: say hello (#2)")?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        let verify = ["verify-data", "../data"];
        let date = sandbox.git(&["log", "-1", "--format=%cs"])?;
        assert_eq!(
            sandbox.run("elsewhere", &verify)?,
            format!("master  {master:.12}  {date}\n1.0.0  {release:.12}  {date}\n")
        );

        // Only the release is damaged.
        let file = graph_path(&sandbox.path("data"), &release);
        let whole = fs::read(&file)?;
        let reason = |text: &str| format!("the graph of {release} is refused: {text}");
        fs::write(&file, &whole[..whole.len() / 2])?;
        let error = sandbox.fail("elsewhere", &verify)?;
        assert!(error.starts_with(&reason("")), "{error}");
        fs::remove_file(&file)?;
        let error = sandbox.fail("elsewhere", &verify)?;
        assert!(error.starts_with(&reason("opening ")), "{error}");
        fs::write(&file, &whole)?;

        edit(&sandbox, |index| index["schema"] = json!("999"))?;
        let error = sandbox.fail("elsewhere", &verify)?;
        assert!(error.contains("have schema 999"), "{error}");
        let error = sandbox.fail("elsewhere", &["verify-data", "."])?;
        assert!(error.starts_with("no published graphs in "), "{error}");
        Ok(())
    }

    #[test]
    fn a_release_is_found_without_the_versions_of_the_game() -> Result<()> {
        let sandbox = published()?;
        let mut index = Index::open(&sandbox.path("data"))?;
        index.releases[0].tag = "1.0.0+26.3-26.51".into();
        let release = index.releases[0].graph.commit.clone();
        for name in ["1.0.0", "1.0.0+26.3-26.51"] {
            let found = index.find(name).map(|graph| &graph.commit);
            assert_eq!(found, Some(&release), "{name}");
        }
        for name in ["1.0", "1.0.0+", "1.0.0+26.3", ""] {
            assert!(index.find(name).is_none(), "{name}");
        }
        Ok(())
    }

    #[test]
    fn a_damaged_graph_is_refused() -> Result<()> {
        let sandbox = published()?;
        assert!(sandbox.run("elsewhere", &ASK)?.contains("java and bedrock"));

        let commit = sandbox.git(&["rev-parse", "HEAD"])?;
        let file = graph_path(&sandbox.path("data"), &commit);
        let whole = fs::read(&file)?;
        for at in [0, whole.len() / 2, whole.len() - 1] {
            let mut damaged = whole.clone();
            damaged[at] ^= 1;
            fs::write(&file, damaged)?;
            let error = sandbox.fail("elsewhere", &ASK)?;
            assert!(error.contains("is refused"), "byte {at}: {error}");
        }
        Ok(())
    }

    #[test]
    fn a_replaced_graph_is_refused() -> Result<()> {
        let sandbox = published()?;
        let commit = sandbox.git(&["rev-parse", "HEAD"])?;
        let file = graph_path(&sandbox.path("data"), &commit);
        let mut other = Graph::load(&file)?;
        other.nodes.pop().context("a node")?;
        other.seal()?.save(&file)?;
        let error = sandbox.fail("elsewhere", &ASK)?;
        assert!(error.contains("SHA-256"), "{error}");
        Ok(())
    }

    #[test]
    fn an_index_of_another_schema_is_refused() -> Result<()> {
        let sandbox = published()?;
        edit(&sandbox, |index| index["schema"] = json!("999"))?;
        for command in [&ASK[..], &["refs", "--data", "../data"]] {
            let error = sandbox.fail("elsewhere", command)?;
            assert!(error.contains("have schema 999"), "{error}");
        }
        Ok(())
    }

    #[test]
    fn names_that_update_would_not_write_are_refused() -> Result<()> {
        let sandbox = published()?;
        let whole = fs::read(sandbox.path("data").join(INDEX))?;
        for (at, bad) in [
            ("/master/commit", "../../secret"),
            ("/master/commit", "HEAD"),
            ("/master/sha256", "1234"),
            ("/master/commit_date", "\u{1b}[2J"),
            ("/releases/0/commit", "/etc/passwd"),
            ("/releases/0/tag", "a b"),
            ("/releases/0/tag", ""),
        ] {
            edit(&sandbox, |index| {
                if let Some(value) = index.pointer_mut(at) {
                    *value = json!(bad);
                }
            })?;
            let error = sandbox.fail("elsewhere", &ASK)?;
            assert!(error.contains("index.json"), "{at} {bad:?}: {error}");
            fs::write(sandbox.path("data").join(INDEX), &whole)?;
        }
        Ok(())
    }
}
