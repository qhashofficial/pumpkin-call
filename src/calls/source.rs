//! What the source says that the MIR does not.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::Result;
use regex::Regex;

use super::names::Header;

/// The files the MIR is about.
pub struct Sources {
    pub root: PathBuf,
    read: RefCell<HashMap<String, Rc<Vec<String>>>>,
}

impl Sources {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.canonicalize().unwrap_or_default(),
            read: RefCell::default(),
        }
    }

    /// The lines of a file of the repository, none if there is no such file.
    pub fn lines(&self, file: &str) -> Rc<Vec<String>> {
        if let Some(lines) = self.read.borrow().get(file) {
            return Rc::clone(lines);
        }
        // Everything else is the source of a dependency, which is not the same everywhere. A `..`
        // or a link must not lead out of the repository.
        let path = self.root.join(file).canonicalize().ok();
        let path = path.filter(|p| file.starts_with("crates/") && p.starts_with(&self.root));
        let bytes = path
            .and_then(|path| fs::read(path).ok())
            .unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        let lines = Rc::new(text.lines().map(str::to_string).collect());
        self.read
            .borrow_mut()
            .insert(file.to_string(), Rc::clone(&lines));
        lines
    }

    /// The `impl` that starts at `line` and `column`. Derived code has none.
    pub fn header(&self, file: &str, line: u32, column: usize) -> Option<Header> {
        let lines = self.lines(file);
        let from = (line as usize).saturating_sub(1).min(lines.len());
        let to = (from + 8).min(lines.len());
        let text = lines[from..to].join(" ");
        Header::new(text.get(column.checked_sub(1)?..)?)
    }
}

/// What the source of a crate declares, for the names in the MIR that say too little.
pub struct Declared {
    pub traits: HashSet<String>,
    pub types: HashSet<String>,
    /// The names that more than one of them has.
    pub several: HashSet<String>,
    /// Names with a bound that are no types, so those of parameters.
    pub bound: HashSet<String>,
    /// Other names of types and traits: those of one file, and with no file those for all.
    aliases: HashMap<(String, String), String>,
    /// Where an `impl` starts.
    pub impls: Vec<(String, u32, usize)>,
    /// What it passes on with another name: how the path of that starts, and its name there.
    pub passed: HashMap<String, (String, String)>,
    word: Regex,
}

impl Declared {
    pub fn new<'a>(sources: &Sources, files: impl Iterator<Item = &'a String>) -> Result<Self> {
        let public = r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?";
        let item = Regex::new(&format!(r"{public}(struct|enum|union|trait)\s+(\w+)"))?;
        let alias = Regex::new(r"(?m)^(?:pub(?:\([^)]*\))?\s+)?type\s+(\w+)\s*=\s*([^;]+);")?;
        let import = Regex::new(&format!(r"{public}use\s+[^;]+;"))?;
        let renamed = Regex::new(r"(\w+)\s+as\s+(\w+)")?;
        let bound = Regex::new(r"\b([A-Z]\w*)\s*:\s*[\w?'$]")?;
        let implementation = Regex::new(r"^\s*((?:unsafe\s+)?impl\b)")?;
        let mut declared = Self {
            traits: HashSet::new(),
            types: HashSet::new(),
            several: HashSet::new(),
            bound: HashSet::new(),
            aliases: HashMap::new(),
            impls: Vec::new(),
            passed: HashMap::new(),
            word: Regex::new(r"\w+")?,
        };
        for file in files.filter(|file| !test(file)) {
            let lines = sources.lines(file);
            let text = lines.join("\n");
            for found in item.captures_iter(&text) {
                let names = if &found[1] == "trait" {
                    &mut declared.traits
                } else {
                    &mut declared.types
                };
                if !names.insert(found[2].to_string()) {
                    declared.several.insert(found[2].to_string());
                }
            }
            let names = bound.captures_iter(&text).map(|c| c[1].to_string());
            declared.bound.extend(names);
            for import in import.find_iter(&text).map(|i| i.as_str().trim_start()) {
                let path = import.split_once("use ").map_or("", |(_, path)| path);
                let first = path.split("::").next().unwrap_or("");
                for found in renamed.captures_iter(import) {
                    let (of, name) = (found[1].to_string(), found[2].to_string());
                    if import.starts_with("pub ") {
                        let passed = (first.to_string(), of.clone());
                        declared.passed.insert(name.clone(), passed);
                    }
                    declared.aliases.insert((file.clone(), name), of);
                }
            }
            for found in alias.captures_iter(&text) {
                let (name, of) = (found[1].to_string(), found[2].to_string());
                let all = (String::new(), name.clone());
                declared.aliases.insert(all, of.clone());
                declared.aliases.insert((file.clone(), name), of);
            }
            for (number, line) in (1..).zip(lines.iter()) {
                if let Some(start) = implementation.captures(line).and_then(|c| c.get(1)) {
                    let place = (file.clone(), number, start.start() + 1);
                    declared.impls.push(place);
                }
            }
        }
        let types = &declared.types;
        declared.bound.retain(|name| !types.contains(name));
        Ok(declared)
    }

    /// Whether it has a type or a trait with this name.
    pub fn has(&self, name: &str) -> bool {
        self.types.contains(name) || self.traits.contains(name)
    }

    /// `text` with the real names of what `file` calls differently.
    pub fn real(&self, file: &str, text: &str) -> String {
        let real = |name: &str| {
            let of = |file: &str| self.aliases.get(&(file.to_string(), name.to_string()));
            let all = || of("").filter(|_| !self.types.contains(name));
            of(file)
                .or_else(all)
                .map_or(name, String::as_str)
                .to_string()
        };
        let text = self
            .word
            .replace_all(text, |c: &regex::Captures| real(&c[0]));
        text.into_owned()
    }
}

/// Whether it is no code of the server.
pub fn test(file: &str) -> bool {
    file.contains("/tests") || file.ends_with("tests.rs") || !file.starts_with("crates/")
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use anyhow::Result;

    use super::Sources;

    #[test]
    fn only_files_of_the_repository_are_read() -> Result<()> {
        let around = tempfile::tempdir()?;
        let root = around.path().join("root");
        fs::create_dir_all(root.join("crates"))?;
        fs::write(root.join("crates/here.rs"), "here")?;
        fs::write(around.path().join("secret"), "secret")?;
        symlink(around.path().join("secret"), root.join("crates/link.rs"))?;
        let sources = Sources::new(&root);
        assert_eq!(*sources.lines("crates/here.rs"), ["here"]);
        for file in ["crates/../../secret", "crates/link.rs", "../secret"] {
            assert!(sources.lines(file).is_empty(), "{file}");
        }
        Ok(())
    }
}
