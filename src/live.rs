//! The published graphs a server holds in memory. They come and go as one set, so an answer
//! never mixes two versions of the data.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, bail};

use crate::calls::CallMap;
use crate::data::{DataError, GraphFile, Index, MASTER};
use crate::diff::{self, Section};
use crate::graph::Graph;
use crate::query::Graphs;
use crate::store::unknown;

pub struct Live {
    pub index: Index,
    /// By their sum.
    graphs: HashMap<String, Arc<Graph>>,
    calls: HashMap<String, Arc<CallMap>>,
    /// What changed between two of them. Each pair is compared once, because that takes longer
    /// than any other question.
    diffs: Mutex<HashMap<Pair, Arc<Vec<Section>>>>,
}

/// The sums of two graphs, and whether comments count.
type Pair = (String, String, bool);

impl Live {
    /// Reads `master` and the newest `releases` of `dir`. A graph that `old` has is not read again.
    pub fn load(dir: &Path, releases: usize, old: Option<&Self>) -> Result<Self, DataError> {
        // `dir` can be a link, and it can change while the graphs are read.
        let dir = fs::canonicalize(dir).map_err(|_| DataError::Missing(dir.to_path_buf()))?;
        let mut index = Index::open(&dir)?;
        let older = index.releases.len().saturating_sub(releases);
        index.releases.drain(..older);
        let mut graphs = HashMap::new();
        let mut calls = HashMap::new();
        for (_, file) in index.versions() {
            let held = old.and_then(|old| old.graphs.get(&file.sha256));
            let graph =
                held.map_or_else(|| file.open(&dir).map(Arc::new), |g| Ok(Arc::clone(g)))?;
            graphs.insert(file.sha256.clone(), graph);
            if let Some(sum) = &file.calls {
                let held = old.and_then(|old| old.calls.get(sum)).cloned();
                let map = match held {
                    Some(map) => Some(map),
                    None => file.open_calls(&dir)?.map(Arc::new),
                };
                calls.extend(map.map(|map| (sum.clone(), map)));
            }
        }
        Ok(Self {
            index,
            graphs,
            calls,
            diffs: Mutex::default(),
        })
    }
}

/// The graphs as one address of the server offers them.
pub struct View {
    pub live: Arc<Live>,
    pub docs: bool,
    /// Whether `master` is too old to be called that.
    pub stale: bool,
}

impl View {
    fn find(&self, spec: &str) -> Result<&GraphFile> {
        let index = &self.live.index;
        if self.stale && spec == MASTER {
            let commit = &index.master.graph.commit;
            bail!(
                "`master` is stale: this server's map of it is more than a week old and Pumpkin has \
                 newer commits. Ask about a release from refs, or about {commit:.12} if the old \
                 state is what you want"
            );
        }
        index.find(spec).ok_or_else(|| {
            let known: Vec<String> = index.versions().map(|(name, _)| name.to_string()).collect();
            unknown(spec, &known)
        })
    }
}

impl Graphs for View {
    fn refs(&self) -> Result<String> {
        Ok(self.live.index.list())
    }

    fn default_ref(&self) -> &'static str {
        MASTER
    }

    fn open(&self, spec: &str) -> Result<Arc<Graph>> {
        let graph = self.live.graphs.get(&self.find(spec)?.sha256);
        graph.cloned().context("the graph is not in memory")
    }

    fn calls(&self, spec: &str) -> Result<Arc<CallMap>> {
        let sum = self.find(spec)?.calls.as_ref();
        let map = sum.and_then(|sum| self.live.calls.get(sum));
        map.cloned().ok_or_else(|| self.live.index.no_calls(spec))
    }

    fn docs(&self) -> bool {
        self.docs
    }

    fn diff(&self, a: &Graph, b: &Graph) -> Arc<Vec<Section>> {
        let pair = (a.sha256.clone(), b.sha256.clone(), self.docs);
        let new = || Arc::new(diff::diff(a, b, self.docs));
        let diffs = &self.live.diffs;
        Arc::clone(
            diffs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(pair)
                .or_insert_with(new),
        )
    }
}
