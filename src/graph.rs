//! The graph model and its storage as gzipped JSON.
//!
//! Everything is a node with a stable `key` (`event:PlayerInteractEvent`,
//! `fn:pumpkin_core::net::java::play::JavaClient::handle_use_item`) and a `kind`,
//! plus typed edges between nodes. Kind-specific attributes live in `data`,
//! so a new layer adds kinds, not fields.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Bumped when the same source gives a different graph, so stored graphs are rebuilt.
pub const SCHEMA_VERSION: &str = "7";

/// The key in `meta` with the version of the tool. It counts in the SHA-256 of a graph, so another
/// name for it needs a new schema.
pub const BUILT_BY: &str = "pumpkin-callmap";

/// The most bytes of JSON a graph file may hold.
const MAX_JSON: u64 = 200_000_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub key: String,
    pub kind: String,
    pub name: String,
    pub file: String,
    pub line: u32,
    pub signature: String,
    pub doc: String,
    pub data: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub src: String,
    pub dst: String,
    pub kind: String,
    pub file: String,
    pub line: u32,
    pub data: Map<String, Value>,
}

impl Edge {
    pub fn new(src: &str, dst: &str, kind: &str, file: &str, line: u32) -> Self {
        Self {
            src: src.to_string(),
            dst: dst.to_string(),
            kind: kind.to_string(),
            file: file.to_string(),
            line,
            data: Map::new(),
        }
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.data.insert(key.to_string(), value.into());
        self
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Graph {
    pub meta: BTreeMap<String, String>,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// What the index could not read; queries repeat it below their answer.
    pub warnings: Vec<String>,
    /// SHA-256 of the graph as JSON, which is what a stored file holds inside its gzip.
    /// The JSON is hashed because the compressed bytes also depend on the compressor.
    #[serde(skip)]
    pub sha256: String,
    #[serde(skip)]
    index: HashMap<String, usize>,
    #[serde(skip)]
    out_index: HashMap<String, Vec<usize>>,
    #[serde(skip)]
    in_index: HashMap<String, Vec<usize>>,
}

impl Graph {
    /// Adds a node unless one with the same key exists. Returns the key.
    pub fn add(&mut self, node: Node) -> String {
        let key = node.key.clone();
        if !self.index.contains_key(&key) {
            self.index.insert(key.clone(), self.nodes.len());
            self.nodes.push(node);
        }
        key
    }

    pub fn add_edge(&mut self, edge: Edge) {
        let i = self.edges.len();
        self.out_index.entry(edge.src.clone()).or_default().push(i);
        self.in_index.entry(edge.dst.clone()).or_default().push(i);
        self.edges.push(edge);
    }

    pub fn node(&self, key: &str) -> Option<&Node> {
        self.index.get(key).map(|&i| &self.nodes[i])
    }

    pub fn node_mut(&mut self, key: &str) -> Option<&mut Node> {
        self.index.get(key).map(|&i| &mut self.nodes[i])
    }

    pub fn out_edges<'a>(&'a self, key: &str) -> impl Iterator<Item = &'a Edge> + 'a {
        let list = self.out_index.get(key).map_or(&[][..], Vec::as_slice);
        list.iter().map(|&i| &self.edges[i])
    }

    pub fn in_edges<'a>(&'a self, key: &str) -> impl Iterator<Item = &'a Edge> + 'a {
        let list = self.in_index.get(key).map_or(&[][..], Vec::as_slice);
        list.iter().map(|&i| &self.edges[i])
    }

    /// Drops double nodes and edges whose ends are missing, and sorts for stable output.
    pub fn finish(&mut self) {
        self.nodes
            .sort_by(|a, b| (&a.kind, &a.key).cmp(&(&b.kind, &b.key)));
        self.nodes.dedup_by(|a, b| a.key == b.key);
        self.reindex();
        let index = &self.index;
        self.edges
            .retain(|e| index.contains_key(&e.src) && index.contains_key(&e.dst));
        self.edges.sort_by(|a, b| {
            (&a.kind, &a.src, &a.dst, &a.file, a.line)
                .cmp(&(&b.kind, &b.src, &b.dst, &b.file, b.line))
        });
        self.edges.dedup_by(|a, b| {
            a.kind == b.kind
                && a.src == b.src
                && a.dst == b.dst
                && a.file == b.file
                && a.line == b.line
        });
        self.reindex();
    }

    fn reindex(&mut self) {
        self.index = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.key.clone(), i))
            .collect();
        self.out_index.clear();
        self.in_index.clear();
        for (i, e) in self.edges.iter().enumerate() {
            self.out_index.entry(e.src.clone()).or_default().push(i);
            self.in_index.entry(e.dst.clone()).or_default().push(i);
        }
    }

    /// The complete graph with its sum. Nothing may change in it afterwards.
    pub fn seal(mut self) -> Result<Self> {
        self.sha256 = sha256(&serde_json::to_vec(&self)?);
        Ok(self)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let file = File::create(path).with_context(|| format!("writing {}", path.display()))?;
        let mut gz = GzEncoder::new(BufWriter::new(file), Compression::default());
        gz.write_all(&serde_json::to_vec(self)?)?;
        gz.finish()?.flush()?;
        Ok(())
    }

    /// The graph stored at `path`.
    pub fn load(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::read(GzDecoder::new(BufReader::new(file)), MAX_JSON)
    }

    /// Reads a graph of at most `limit` bytes.
    fn read(json: impl Read, limit: u64) -> Result<Self> {
        let mut bytes = Vec::new();
        json.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            bail!("it holds more than {limit} bytes");
        }
        let mut graph: Self = serde_json::from_slice(&bytes)?;
        let schema = graph.meta.get("schema").map_or("", String::as_str);
        if schema != SCHEMA_VERSION {
            bail!("it has schema {schema:?} instead of {SCHEMA_VERSION:?}");
        }
        graph.sha256 = sha256(&bytes);
        graph.reindex();
        Ok(graph)
    }
}

/// SHA-256 as lowercase hex.
pub fn sha256(bytes: &[u8]) -> String {
    let mut hex = String::new();
    for byte in Sha256::digest(bytes) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Reads a string field from node or edge data.
pub fn s<'a>(data: &'a Map<String, Value>, key: &str) -> &'a str {
    data.get(key).and_then(Value::as_str).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_graph_over_the_limit_is_not_read() -> Result<()> {
        let mut graph = Graph::default();
        graph.meta.insert("schema".into(), SCHEMA_VERSION.into());
        let json = serde_json::to_vec(&graph)?;
        let size = json.len() as u64;
        assert_eq!(Graph::read(&json[..], size)?.sha256, sha256(&json));
        let refused = Graph::read(&json[..], size - 1).err().context("read")?;
        assert_eq!(
            refused.to_string(),
            format!("it holds more than {} bytes", size - 1)
        );
        Ok(())
    }
}
