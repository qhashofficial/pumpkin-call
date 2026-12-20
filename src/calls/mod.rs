//! The call map: which function of Pumpkin's core calls which, as the compiler resolved it for
//! one commit.

mod link;
mod mir;
mod names;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::graph::sha256;

/// Bumped when the format or the meaning of a map changes.
const SCHEMA: &str = "1";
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
}
