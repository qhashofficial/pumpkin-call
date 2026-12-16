//! The published graphs a server holds in memory.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::data::{DataError, Index, MASTER};
use crate::graph::Graph;
use crate::query::Graphs;
use crate::store::unknown;

pub struct Live {
    pub index: Index,
    /// By their sum.
    graphs: HashMap<String, Arc<Graph>>,
}

impl Live {
    /// Reads `master` and the newest `releases` of `dir`.
    pub fn load(dir: &Path, releases: usize) -> Result<Self, DataError> {
        let mut index = Index::open(dir)?;
        let older = index.releases.len().saturating_sub(releases);
        index.releases.drain(..older);
        let mut graphs = HashMap::new();
        for (_, file) in index.versions() {
            graphs.insert(file.sha256.clone(), Arc::new(file.open(dir)?));
        }
        Ok(Self { index, graphs })
    }
}

/// The graphs as one address of the server offers them.
pub struct View {
    pub live: Arc<Live>,
    pub docs: bool,
}

impl Graphs for View {
    fn refs(&self) -> Result<String> {
        Ok(self.live.index.list())
    }

    fn default_ref(&self) -> &'static str {
        MASTER
    }

    fn open(&self, spec: &str) -> Result<Arc<Graph>> {
        let index = &self.live.index;
        let Some(file) = index.find(spec) else {
            let known: Vec<String> = index.versions().map(|(name, _)| name.to_string()).collect();
            return Err(unknown(spec, &known));
        };
        let graph = self.live.graphs.get(&file.sha256);
        graph.cloned().context("the graph is not in memory")
    }

    fn docs(&self) -> bool {
        self.docs
    }
}
