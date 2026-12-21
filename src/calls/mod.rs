//! The call map: which function of Pumpkin's core calls which, as the compiler resolved it for
//! one commit. It is built once and then only read.

mod answer;
mod link;
mod mir;
mod names;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};

use crate::graph::sha256;
use crate::store::{git, unpack};

pub use answer::answer;

/// Bumped when the format or the meaning of a map changes.
const SCHEMA: &str = "1";
/// The one crate a map covers.
const CRATE: &str = "pumpkin-core";
/// The most bytes of JSON a map may hold.
const MAX_JSON: u64 = 100_000_000;

#[derive(Serialize, Deserialize)]
pub struct CallMap {
    schema: String,
    pub commit: String,
    commit_date: String,
    /// What git calls the content of the crate, which is the same in all commits that did not
    /// change it.
    tree: String,
    pub definitions: Vec<Definition>,
    pub sites: Vec<Site>,
    /// The source files of the crate.
    files: Vec<String>,
    /// SHA-256 of the map as JSON.
    #[serde(skip)]
    pub sha256: String,
    /// The calls that can reach a definition.
    #[serde(skip)]
    callers: Vec<Vec<u32>>,
    /// The calls in a definition.
    #[serde(skip)]
    callees: Vec<Vec<u32>>,
}

/// A function with its first and last line.
#[derive(Serialize, Deserialize)]
pub struct Definition {
    name: String,
    file: String,
    line: u32,
    end: u32,
    /// Calls in it that go to the core or through a pointer, but to no known function: the line
    /// and the name.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    unresolved: BTreeSet<(u32, String)>,
}

/// A place in the source that calls a function.
#[derive(Serialize, Deserialize)]
pub struct Site {
    /// The definition it is in.
    from: u32,
    file: String,
    line: u32,
    /// The definitions it can reach.
    to: Vec<u32>,
    /// Whether it always reaches that one, or the MIR names only a trait or a parameter.
    certain: bool,
    code: String,
    /// What is locked during the call by the function it is in.
    locks: BTreeSet<String>,
    /// What is locked where the closure it is in is passed on.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    around: BTreeSet<String>,
    /// Whether it runs in a task that its function starts.
    task: bool,
}

/// Builds the map of `commit` of `repo` from the MIR of its core. MIR does not say which commit
/// it is of, so the name of its file has to: `<commit>.mir`.
pub fn build(repo: &Path, commit: &str, mir: &Path) -> Result<CallMap> {
    if mir.file_name() != Some(OsStr::new(&format!("{commit}.mir"))) {
        bail!("{} is not the MIR of {commit}", mir.display());
    }
    let mir = File::open(mir).with_context(|| format!("opening {}", mir.display()))?;
    let directory = format!("crates/{CRATE}");
    let functions = mir::read(BufReader::new(mir))?;
    let list = ["ls-tree", "-r", "--name-only", commit, "--", &directory];
    let list = git(repo, &list)?;
    let files = list
        .lines()
        .filter(|file| file.strip_suffix(".rs").is_some());
    let files: Vec<String> = files.map(str::to_string).collect();
    let sources = tempfile::tempdir()?;
    unpack(repo, commit, sources.path())?;
    let sources = link::Sources::new(sources.path());
    let (definitions, sites) = link::link(&functions, &sources, &files)?;
    if sites.is_empty() {
        bail!("the MIR has no calls");
    }
    let map = CallMap {
        schema: SCHEMA.into(),
        commit: commit.into(),
        commit_date: git(repo, &["log", "-1", "--format=%cs", commit])?,
        tree: git(repo, &["rev-parse", &format!("{commit}:{directory}")])?,
        definitions,
        sites,
        files,
        sha256: String::new(),
        callers: Vec::new(),
        callees: Vec::new(),
    };
    let json = serde_json::to_vec(&map)?;
    CallMap::parse(&json)
}

/// Where the map of `commit` is in a directory of published graphs.
pub fn path(data: &Path, commit: &str) -> PathBuf {
    data.join("calls").join(format!("{commit}.json.gz"))
}

impl CallMap {
    fn parse(json: &[u8]) -> Result<Self> {
        let mut map: Self = serde_json::from_slice(json)?;
        if map.schema != SCHEMA {
            bail!("it has schema {:?} instead of {SCHEMA:?}", map.schema);
        }
        map.sha256 = sha256(json);
        map.callers = vec![Vec::new(); map.definitions.len()];
        map.callees = vec![Vec::new(); map.definitions.len()];
        for (number, site) in map.sites.iter().enumerate() {
            let from = map.callees.get_mut(site.from as usize);
            from.context("a call in no function")?.push(number as u32);
            if site.to.is_empty() {
                bail!("it has a call without a function");
            }
            for to in &site.to {
                let to = map.callers.get_mut(*to as usize);
                to.context("a call to no function")?.push(number as u32);
            }
        }
        Ok(map)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let file = File::create(path).with_context(|| format!("writing {}", path.display()))?;
        let mut gz = GzEncoder::new(file, Compression::default());
        gz.write_all(&serde_json::to_vec(self)?)?;
        gz.finish()?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut json = Vec::new();
        GzDecoder::new(BufReader::new(file))
            .take(MAX_JSON + 1)
            .read_to_end(&mut json)?;
        if json.len() as u64 > MAX_JSON {
            bail!("it holds more than {MAX_JSON} bytes");
        }
        Self::parse(&json)
    }
}
