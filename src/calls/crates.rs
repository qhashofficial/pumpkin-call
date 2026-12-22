//! The crates that the MIR is of, and which of them a name in the MIR means.

use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::Result;
use regex::{Captures, Regex};

use super::mir::Function;
use super::names::{self, last};
use super::source::{Declared, Sources};

/// The crate that a full name starts with, and the rest.
pub fn split(name: &str) -> (&str, &str) {
    name.split_once("::").unwrap_or(("", name))
}

/// One of the crates that the MIR is of.
pub struct Crate {
    /// As paths have it.
    pub name: String,
    /// The crates it can name: itself and those it depends on.
    pub sees: Vec<usize>,
    pub declared: Declared,
    pub modules: HashSet<String>,
    /// The names of the functions that a derive wrote.
    pub derived: HashSet<String>,
}

pub struct Crates {
    pub all: Vec<Crate>,
    /// The names of all crates in the lock file.
    others: HashSet<String>,
    word: Regex,
}

impl Crates {
    pub fn new(functions: &[Function], sources: &Sources, files: &[String]) -> Result<Self> {
        let mut crates = Self {
            all: Vec::new(),
            others: HashSet::new(),
            word: Regex::new(r"\b[A-Z]\w*")?,
        };
        for function in functions {
            let (name, _) = split(&function.name);
            if !crates.all.iter().any(|of| of.name == name) {
                let of = |file: &str| Some(file.split('/').nth(1)?.replace('-', "_"));
                let files = files.iter().filter(|f| of(f).as_deref() == Some(name));
                crates.all.push(Crate {
                    name: name.to_string(),
                    sees: Vec::new(),
                    declared: Declared::new(sources, files)?,
                    modules: HashSet::new(),
                    derived: HashSet::new(),
                });
            }
        }
        crates.depend(&fs::read_to_string(sources.root.join("Cargo.lock")).unwrap_or_default());
        Ok(crates)
    }

    /// Reads which crates there are and which of them each one can name.
    fn depend(&mut self, lock: &str) {
        let name = |text: &str| {
            let name = text.trim_matches([' ', '"', ',']).split(' ').next();
            name.unwrap_or("").replace('-', "_")
        };
        let mut needs: HashMap<String, Vec<String>> = HashMap::new();
        for package in lock.split("[[package]]").skip(1) {
            let mut lines = package.lines();
            let of = lines.find_map(|line| line.strip_prefix("name = "));
            let others = lines.skip_while(|line| *line != "dependencies = [").skip(1);
            let others = others.take_while(|line| *line != "]").map(name);
            let needed = needs.entry(name(of.unwrap_or(""))).or_default();
            needed.extend(others);
        }
        for at in 0..self.all.len() {
            let mut names = vec![self.all[at].name.clone()];
            let mut next = 0;
            while let Some(name) = names.get(next) {
                let new = needs.get(name).into_iter().flatten();
                let new: Vec<_> = new.filter(|n| !names.contains(n)).cloned().collect();
                names.extend(new);
                next += 1;
            }
            let sees = (0..self.all.len()).filter(|of| names.contains(&self.all[*of].name));
            self.all[at].sees = sees.collect();
        }
        let standard = ["std", "core", "alloc"].map(str::to_string);
        self.others = needs.into_keys().chain(standard).collect();
    }

    /// The crate that a function with this full name is in.
    pub fn of(&self, name: &str) -> usize {
        let (name, _) = split(name);
        let found = self.all.iter().position(|of| of.name == name);
        found.unwrap_or(0)
    }

    /// A path in the crate `from` with the real names of types that a crate passes on with others.
    pub fn real(&self, path: &str, from: usize) -> String {
        let real = |found: &Captures| {
            let name = &found[0];
            let sees = || self.all[from].sees.iter().map(|of| &self.all[*of].declared);
            let passed = sees().find_map(|of| of.passed.get(name));
            let passed = passed.filter(|(first, _)| !self.foreign(first));
            let passed = passed.filter(|_| !sees().any(|of| of.has(name)));
            passed.map_or(name, |(_, of)| of.as_str()).to_string()
        };
        self.word.replace_all(path, real).into_owned()
    }

    /// Whether a path that starts with `first` leads out of these crates.
    fn foreign(&self, first: &str) -> bool {
        self.others.contains(first) && !self.all.iter().any(|of| of.name == first)
    }

    /// The crate of a path in the crate `from`, if it is one of these.
    pub fn home(&self, path: &str, from: usize) -> Option<usize> {
        // A function that a crate has in no module comes after its name only.
        let first = names::first(path).unwrap_or(path);
        let one = self.all.iter().position(|of| of.name == first);
        let other = self.others.contains(first) && !self.all[from].modules.contains(first);
        one.or_else(|| (!other).then_some(from))
    }

    /// The crates that have the type or trait `name`, for a path that says `home`. That can be
    /// one that only passes it on, or the MIR leaves out the path of a name that is the only one.
    pub fn having(&self, name: &str, home: usize, has: fn(&Declared, &str) -> bool) -> Vec<usize> {
        if has(&self.all[home].declared, name) {
            return vec![home];
        }
        let sees = self.all[home].sees.iter().copied();
        sees.filter(|of| has(&self.all[*of].declared, name))
            .collect()
    }

    /// The crates that an `impl` with all of these types and traits can be in: it has to be in
    /// the one of the trait or of a type.
    pub fn homes(&self, text: &str, from: usize) -> HashSet<usize> {
        let mut homes = HashSet::new();
        for path in names::paths(text) {
            if let Some(home) = self.home(path, from) {
                let having = self.having(last(path), home, Declared::has);
                homes.extend(having);
                homes.insert(home);
            }
        }
        homes
    }
}
