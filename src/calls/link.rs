//! Turns the functions of the MIR into definitions and calls between them, with their places in
//! the source.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::Result;
use regex::Regex;

use super::mir::{Call, Closure, Function, Span};
use super::names::{self, Callee, Header, last, parameter, parts, plain, type_name};
use super::{Definition, Site};
use crate::sanitize::{cut, line as clean};

/// Characters kept of a line of code.
const CODE: usize = 140;

/// Traits of the standard library. A call through one of them says nothing about Pumpkin.
const STANDARD: &str = " Clone Default From Into TryFrom TryInto Iterator IntoIterator \
    DoubleEndedIterator ExactSizeIterator Display Debug PartialEq Eq PartialOrd Ord Hash Deref \
    DerefMut Drop AsRef AsMut Borrow BorrowMut ToOwned ToString Fn FnMut FnOnce Index IndexMut \
    Add Sub Mul Div Neg Rem AddAssign SubAssign MulAssign DivAssign Not BitAnd BitOr BitXor Read \
    Write Extend FromIterator FromStr Error Any Future IntoFuture Serialize Deserialize \
    Serializer Deserializer Visitor Try FromResidual Sum Product Hasher BuildHasher AsyncRead \
    AsyncWrite ";

/// Functions that run a closure next to the caller.
const SPAWN: [&str; 6] = [
    "spawn",
    "spawn_task",
    "spawn_blocking",
    "spawn_local",
    "spawn_on",
    "spawn_fifo",
];

fn standard(name: &str) -> bool {
    STANDARD.contains(&format!(" {name} "))
}

/// The files the MIR is about.
pub struct Sources {
    root: PathBuf,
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
    fn lines(&self, file: &str) -> Rc<Vec<String>> {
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
    fn header(&self, file: &str, line: u32, column: usize) -> Option<Header> {
        let lines = self.lines(file);
        let from = (line as usize).saturating_sub(1).min(lines.len());
        let to = (from + 8).min(lines.len());
        let text = lines[from..to].join(" ");
        Header::new(text.get(column.checked_sub(1)?..)?)
    }
}

/// What the source of the crate declares, for the names in the MIR that say too little.
struct Declared {
    traits: HashSet<String>,
    types: HashSet<String>,
    /// Names with a bound that are no types, so those of parameters.
    bound: HashSet<String>,
    /// Other names of types and traits: those of one file, and with no file those for all.
    aliases: HashMap<(String, String), String>,
    /// Where an `impl` starts.
    impls: Vec<(String, u32, usize)>,
    word: Regex,
}

impl Declared {
    fn new(sources: &Sources, files: &[String]) -> Result<Self> {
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
            bound: HashSet::new(),
            aliases: HashMap::new(),
            impls: Vec::new(),
            word: Regex::new(r"\w+")?,
        };
        for file in files.iter().filter(|file| !test(file)) {
            let lines = sources.lines(file);
            let text = lines.join("\n");
            for found in item.captures_iter(&text) {
                let names = if &found[1] == "trait" {
                    &mut declared.traits
                } else {
                    &mut declared.types
                };
                names.insert(found[2].to_string());
            }
            let names = bound.captures_iter(&text).map(|c| c[1].to_string());
            declared.bound.extend(names);
            let imports = import.find_iter(&text).map(|i| i.as_str());
            let names = imports.flat_map(|i| renamed.captures_iter(i));
            let names = names.map(|c| (c[2].to_string(), c[1].to_string()));
            for (name, of) in names {
                declared.aliases.insert((file.clone(), name), of);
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

    /// `text` with the real names of what `file` calls differently.
    fn real(&self, file: &str, text: &str) -> String {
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

/// `<impl at file:line:column: line:column>` in a name: the text before and after it, and the
/// place.
fn implementation(name: &str) -> Option<(&str, &str, &str, u32, usize)> {
    let (before, rest) = name.split_once("<impl at ")?;
    let (place, after) = rest.split_once('>')?;
    let mut parts = place.split(':');
    let (file, line) = (parts.next()?, parts.next()?.parse().ok()?);
    let column = parts.next()?.trim().parse().ok()?;
    Some((before, after, file, line, column))
}

/// An `impl` of the core.
struct Block {
    header: Header,
    /// The functions of each name, several if a macro writes it for several types.
    functions: HashMap<String, Vec<usize>>,
    /// The type and the trait as the source has them.
    name: String,
}

/// What a call can reach.
#[derive(Default)]
struct Targets {
    to: BTreeSet<usize>,
    certain: bool,
    /// Whether it is the core's even if nothing was found.
    own: bool,
}

struct Links<'a> {
    functions: &'a [Function],
    numbers: HashMap<&'a str, Vec<usize>>,
    /// Names as a reader of the source writes them.
    pretty: Vec<String>,
    /// The functions that a derive wrote, and their names.
    derived: HashSet<usize>,
    derived_names: HashSet<String>,
    blocks: Vec<Block>,
    /// The blocks of each trait, and the block of each function.
    traits: HashMap<String, Vec<usize>>,
    block_of: HashMap<usize, usize>,
    /// The functions of types, of modules and of the traits themselves, with the path of what
    /// they are in.
    own: HashMap<(String, String), Vec<(usize, String)>>,
    /// The functions that a macro wrote for types it names.
    written: HashMap<String, Vec<usize>>,
    closures: HashMap<&'a Closure, usize>,
    declared: Declared,
    /// Crates of the lock file, without those that share their name with a module.
    crates: HashSet<String>,
}

/// The function a closure is written in.
fn outer(name: &str) -> &str {
    name.split("::{closure#").next().unwrap_or(name)
}

impl<'a> Links<'a> {
    fn new(functions: &'a [Function], sources: &Sources, files: &[String]) -> Result<Self> {
        let mut links = Self {
            functions,
            numbers: HashMap::new(),
            pretty: Vec::new(),
            derived: HashSet::new(),
            derived_names: HashSet::new(),
            blocks: Vec::new(),
            traits: HashMap::new(),
            block_of: HashMap::new(),
            own: HashMap::new(),
            written: HashMap::new(),
            closures: HashMap::new(),
            declared: Declared::new(sources, files)?,
            crates: HashSet::new(),
        };
        // An `impl` without a function counts too: it says that the ones of its trait run.
        let mut places = HashMap::new();
        for place in links.declared.impls.clone() {
            let header = sources.header(&place.0, place.1, place.2);
            let block = header.map(|header| links.block(&place.0, header));
            places.insert(place, block);
        }
        let mut modules = HashSet::new();
        for (at, function) in functions.iter().enumerate() {
            let name = function.name.as_str();
            links.numbers.entry(name).or_default().push(at);
            if let Some(closure) = &function.closure {
                links.closures.insert(closure, at);
            }
            let Some((before, after, file, line, column)) = implementation(name) else {
                let path = plain(name);
                let (of, function_name) = path.rsplit_once("::").unwrap_or(("", &path));
                modules.extend(of.split("::").map(str::to_string));
                if !name.contains("{closure") && !function.constant {
                    let key = (last(of).to_string(), function_name.to_string());
                    let own = links.own.entry(key).or_default();
                    own.push((at, of.to_string()));
                }
                links.pretty.push(name.to_string());
                continue;
            };
            let module = plain(before);
            modules.extend(module.split("::").map(str::to_string));
            let place = (file.to_string(), line, column);
            let block = *places.entry(place).or_insert_with(|| {
                let header = sources.header(file, line, column);
                header.map(|header| links.block(file, header))
            });
            let after = after.trim_start_matches("::");
            let Some(block) = block else {
                links.derived.insert(at);
                links.derived_names.insert(last(&plain(after)).to_string());
                links.pretty.push(name.to_string());
                continue;
            };
            links.block_of.insert(at, block);
            let block = &mut links.blocks[block];
            let of = type_name(&block.header.of);
            // A macro has only a sign for the type, but `self` can be of one.
            let receivers = function.receivers.iter().filter(|_| block.header.written());
            let types = receivers.flat_map(|receiver| names::words(receiver));
            let mut types = types.filter(|word| links.declared.types.contains(*word));
            let shown = match (types.next(), types.next()) {
                (Some(one), None) => block.name.replace(&of, one),
                _ => block.name.clone(),
            };
            links.pretty.push(format!("{shown}::{after}"));
            if name.contains("{closure") || function.constant {
                continue;
            }
            let path = plain(after);
            if let Some((outer, inner)) = path.rsplit_once("::") {
                // A function in a function.
                let key = (last(outer).to_string(), inner.to_string());
                let home = format!("{module}::{of}::{outer}");
                links.own.entry(key).or_default().push((at, home));
            } else if block.header.of_trait.is_some() {
                block.functions.entry(path).or_default().push(at);
            } else if block.header.written() {
                links.written.entry(path).or_default().push(at);
            } else {
                let home = format!("{module}::{of}");
                links.own.entry((of, path)).or_default().push((at, home));
            }
        }
        let lock = fs::read_to_string(sources.root.join("Cargo.lock")).unwrap_or_default();
        let named = lock
            .lines()
            .filter_map(|l| l.strip_prefix("name = \"")?.strip_suffix('"'));
        links.crates = named
            .map(|name| name.replace('-', "_"))
            .chain(["std", "core", "alloc"].map(str::to_string))
            .filter(|name| !modules.contains(name))
            .collect();
        Ok(links)
    }

    /// Adds an `impl` of `file`.
    fn block(&mut self, file: &str, mut header: Header) -> usize {
        let of = type_name(&header.of);
        let name = header.of_trait.as_ref().map_or_else(
            || of.clone(),
            |of_trait| format!("<{of} as {}>", type_name(of_trait)),
        );
        header.of = self.declared.real(file, &header.of);
        header.of_trait = header.of_trait.map(|t| self.declared.real(file, &t));
        if let Some(of_trait) = &header.of_trait {
            let blocks = self.traits.entry(type_name(of_trait)).or_default();
            blocks.push(self.blocks.len());
        }
        self.blocks.push(Block {
            header,
            functions: HashMap::new(),
            name,
        });
        self.blocks.len() - 1
    }

    fn foreign(&self, path: &str) -> bool {
        names::first(path).is_some_and(|name| self.crates.contains(name))
    }

    /// The function that `function` is or is written in.
    fn outer(&self, function: &Function) -> Option<usize> {
        let same = self.numbers.get(outer(&function.name))?;
        let (file, line) = function.start.as_ref()?;
        // Those that a macro wrote with one name are at different places.
        let before = same.iter().filter(|at| {
            let start = &self.functions[**at].start;
            start.as_ref().is_some_and(|(f, l)| f == file && l <= line)
        });
        let nearest = before.max_by_key(|at| &self.functions[**at].start);
        nearest.or_else(|| same.first()).copied()
    }

    /// The functions that a call in the function `from` can reach.
    fn targets(&self, path: &str, from: usize) -> Targets {
        match names::callee(path) {
            Callee::Trait {
                of,
                of_trait,
                function,
            } => {
                // `into` of the standard library calls `from` of the other type.
                let of_from = match type_name(of_trait).as_str() {
                    "Into" => format!("From<{of}>"),
                    "TryInto" => format!("TryFrom<{of}>"),
                    _ => return self.of_trait(of, of_trait, &function, from),
                };
                let into = of_trait.split_once('<').map_or("", |(_, into)| into);
                let into = into.strip_suffix('>').unwrap_or(into);
                self.of_trait(into, &of_from, &function.replace("into", "from"), from)
            }
            Callee::Own { of, function } => self.of_type(of, &function),
        }
    }

    /// Whether `self` of a function is the type `of`.
    fn is_for(&self, at: usize, of: &str) -> bool {
        let receivers = &self.functions[at].receivers;
        receivers.iter().any(|r| names::words(r).contains(&of))
    }

    fn has_self(&self, at: usize) -> bool {
        !self.functions[at].receivers.is_empty()
    }

    fn of_trait(&self, of: &str, of_trait: &str, function: &str, from: usize) -> Targets {
        let (of_name, name) = (type_name(of), type_name(of_trait));
        let own = self.declared.traits.contains(&name) && !self.foreign(of_trait);
        // The function that the trait itself has.
        let default = own.then(|| self.own.get(&(name.clone(), function.to_string())));
        let default = default.flatten().map_or(&[][..], Vec::as_slice);
        let default: BTreeSet<usize> = default.iter().map(|(at, _)| *at).collect();
        let blocks = self.traits.get(&name).map_or(&[][..], Vec::as_slice);
        // In an `impl` for all types its parameter is what it is for.
        let here = self.block_of.get(&from).filter(|block| {
            let header = &self.blocks[**block].header;
            blocks.contains(block) && header.wide() && header.of == of
        });
        let mut blocks = blocks.iter().map(|at| &self.blocks[*at]);
        let mut fitting: Vec<&Block> = if let Some(here) = here {
            vec![&self.blocks[*here]]
        } else if names::open(of) || self.declared.bound.contains(&of_name) {
            if !own && standard(&name) {
                // All functions of such a trait would say nothing about the call.
                return Targets {
                    own: blocks.any(|block| block.functions.contains_key(function)),
                    ..Targets::default()
                };
            }
            let all = blocks.filter_map(|block| block.functions.get(function));
            return Targets {
                to: all.flatten().chain(&default).copied().collect(),
                certain: false,
                own,
            };
        } else {
            let fits = |block: &&Block| block.header.fits(of, of_trait);
            blocks.filter(fits).collect()
        };
        // An `impl` for one type rules out those for all types, and `self` says which types a
        // macro wrote one for.
        let direct = |b: &&Block| !b.header.wide() && !b.header.written();
        let known = |b: &&Block| {
            let mut all = b.functions.values().flatten();
            b.header.written() && all.any(|at| self.is_for(*at, &of_name))
        };
        let found = if fitting.iter().any(direct) {
            fitting.retain(direct);
            true
        } else if fitting.iter().any(known) {
            fitting.retain(known);
            true
        } else {
            // A macro can have written one that nothing here shows.
            here.is_some() || !fitting.is_empty() && !self.derived_names.contains(function)
        };
        // Another crate can have more for a type that the call does not say.
        let unknown = !own && names::words(of_trait).into_iter().any(names::unknown);
        let mut to = BTreeSet::new();
        let mut certain = found && !unknown;
        for block in &fitting {
            let all = block.functions.get(function).map_or(&[][..], Vec::as_slice);
            let its = all.iter().filter(|at| self.is_for(**at, &of_name));
            let its: Vec<usize> = its.copied().collect();
            let runs = if !block.header.written() {
                all
            } else if !its.is_empty() {
                &its
            } else if known(block) && all.iter().all(|at| self.has_self(*at)) {
                // It has this function only for other types.
                &[]
            } else {
                certain &= all.is_empty();
                to.extend(&default);
                all
            };
            to.extend(runs);
            if runs.is_empty() {
                to.extend(&default);
            }
        }
        if fitting.is_empty() {
            to.extend(&default);
        }
        Targets {
            certain: certain && to.len() == 1,
            to,
            own,
        }
    }

    fn of_type(&self, of: &str, function: &str) -> Targets {
        if self.foreign(of) {
            return Targets::default();
        }
        let of_name = type_name(of);
        let key = (of_name.clone(), function.to_string());
        let Some(found) = self.own.get(&key) else {
            // A macro can have written it.
            let types = &self.declared.types;
            let written = self
                .written
                .get(function)
                .filter(|_| types.contains(&of_name));
            let written = written.map_or(&[][..], Vec::as_slice);
            let its = written.iter().filter(|at| self.is_for(**at, &of_name));
            let its: BTreeSet<usize> = its.copied().collect();
            return Targets {
                certain: its.len() == 1,
                to: if its.is_empty() {
                    let open = written.iter().filter(|at| !self.has_self(**at));
                    open.copied().collect()
                } else {
                    its
                },
                own: false,
            };
        };
        // Of two with one name it is the one in the module that the call names.
        let path = plain(of);
        let ends = |long: &str, short: &str| {
            let rest = long.strip_suffix(short);
            rest.is_some_and(|rest| rest.is_empty() || rest.ends_with("::"))
        };
        let same = |home: &str| ends(home, &path) || ends(&path, home);
        let any = !found.iter().any(|(_, home)| same(home));
        let to = found.iter().filter(|(_, home)| any || same(home));
        let to: BTreeSet<usize> = to.map(|(at, _)| *at).collect();
        Targets {
            certain: to.len() == 1,
            to,
            own: false,
        }
    }

    /// Closures that run in a task of their own.
    fn tasks(&self) -> HashSet<&'a str> {
        let calls = self.functions.iter().flat_map(|f| &f.calls);
        calls
            .filter(|call| spawns(call))
            .flat_map(|call| self.passed(call))
            .collect()
    }

    /// What is locked where a closure is passed on, for each closure.
    fn around(&self) -> HashMap<&'a str, BTreeSet<&'a String>> {
        let mut around: HashMap<_, BTreeSet<_>> = HashMap::new();
        let calls = self.functions.iter().flat_map(|f| &f.calls);
        for call in calls.filter(|call| !call.held.is_empty() && !spawns(call)) {
            for closure in self.passed(call) {
                around.entry(closure).or_default().extend(&call.held);
            }
        }
        around
    }

    /// The names of the closures that a call gets.
    fn passed(&self, call: &'a Call) -> impl Iterator<Item = &'a str> {
        let known = call.closures.iter().filter_map(|c| self.closures.get(c));
        known.map(|&at| self.functions[at].name.as_str())
    }
}

fn spawns(call: &Call) -> bool {
    !call.callee.starts_with('<') && SPAWN.contains(&last(&plain(&call.callee)))
}

/// Whether it only makes a value of a type or a variant, which has the same name.
fn constructor(function: &Function) -> bool {
    let name = plain(&function.name);
    !function.constant && last(&name).starts_with(char::is_uppercase)
}

fn test(file: &str) -> bool {
    file.contains("/tests") || file.ends_with("tests.rs") || !file.starts_with("crates/")
}

/// Whether `line` has the word `word` and then `after`.
fn has(line: &str, word: &str, after: impl Fn(&str) -> bool) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(word).any(|(at, _)| {
        let rest = &line[at + word.len()..];
        !line[..at].ends_with(part) && !rest.starts_with(part) && after(rest)
    })
}

/// The first and the last line of a function or a constant. The MIR has the line with the type of
/// its result, or the one of a macro that wrote it anew.
fn range(lines: &[String], start: u32, name: &str) -> (u32, u32) {
    let at = (start as usize).min(lines.len());
    let first = at.saturating_sub(60);
    let has_name = |line: &String| {
        let mut words = ["fn", "const", "static"].iter();
        words.any(|word| has(line, word, |rest| has(rest, name, |_| true)))
    };
    // Of a function with an attribute it has the line of that, which is before the name.
    let before = lines[first..at].iter().rposition(has_name);
    let before = before.filter(|found| end(lines, (first + found) as u32 + 1) >= start);
    let last = (end(lines, start) as usize).min(lines.len());
    let after = || Some(at + lines.get(at..last)?.iter().position(has_name)?);
    let line = before.map(|found| first + found).or_else(after);
    line.map_or((start, start), |line| {
        let line = line as u32 + 1;
        (line, end(lines, line))
    })
}

/// The last line of the function that starts at `line`.
fn end(lines: &[String], line: u32) -> u32 {
    let from = (line as usize).saturating_sub(1);
    let Some(first) = lines.get(from) else {
        return line;
    };
    if first.trim_end().ends_with(['}', ';']) {
        return line;
    }
    let indent = &first[..first.len() - first.trim_start().len()];
    let closes = |l: &String| {
        let line = l.strip_prefix(indent).unwrap_or_default().trim_end();
        line == "}" || line.ends_with(';') && !line.starts_with(char::is_whitespace)
    };
    let found = lines[from..].iter().position(closes);
    found.map_or(line, |at| line + at as u32)
}

/// What a guard keeps locked.
fn lock(guard: &str) -> String {
    let (guard, of) = guard.split_once('<').unwrap_or((guard, ""));
    let name = match last(guard) {
        name if name.contains("Mutex") => "mutex",
        name if name.contains("RwLock") && name.contains("Write") => "write lock",
        name if name.contains("RwLock") => "read lock",
        _ => "map entry",
    };
    let of = parts(of).into_iter().find(|part| !part.starts_with('\''));
    // An array or a tuple has several names.
    let of = plain(of.unwrap_or("")).replace(['>', '&'], "");
    let of = of.split(' ').map(|word| {
        let at = word.find(|c| !"([".contains(c)).unwrap_or(0);
        format!("{}{}", &word[..at], last(&word[at..]))
    });
    let of = of.collect::<Vec<_>>().join(" ");
    if of.is_empty() || parameter(&of) {
        name.to_string()
    } else {
        format!("{name} of {of}")
    }
}

/// The definitions of `functions` and the calls between them, sorted. `files` are the sources of
/// the crate.
pub fn link(
    functions: &[Function],
    sources: &Sources,
    files: &[String],
) -> Result<(Vec<Definition>, Vec<Site>)> {
    let links = Links::new(functions, sources, files)?;

    // Functions that a macro writes several times are one definition.
    let mut places = BTreeMap::new();
    let mut place_of = HashMap::new();
    let closures = functions.iter().map(|f| f.name.as_str());
    let written: HashSet<&str> = closures.filter(|n| *n != outer(n)).map(outer).collect();
    for (at, function) in functions.iter().enumerate() {
        let does = !function.calls.is_empty() || written.contains(function.name.as_str());
        if let Some((file, start)) = &function.start
            && (does || !function.constant)
            && !links.derived.contains(&at)
            && !function.name.contains("::{closure#")
            && !constructor(function)
            && !test(file)
        {
            let lines = sources.lines(file);
            let name = &links.pretty[at];
            let (line, end) = range(&lines, *start, last(&plain(name)));
            let place = (name.clone(), file.to_string(), line);
            places.insert(place.clone(), (0, end));
            place_of.insert(at, place);
        }
    }
    for (number, value) in places.values_mut().enumerate() {
        value.0 = number as u32;
    }
    let definition = |at: usize| Some(places[place_of.get(&at)?].0);
    let definitions = places
        .iter()
        .map(|((name, file, line), (_, end))| Definition {
            name: clean(name),
            file: clean(file),
            line: *line,
            end: *end,
            unresolved: BTreeSet::new(),
        });
    let mut definitions: Vec<Definition> = definitions.collect();

    let (tasks, around) = (links.tasks(), links.around());
    let mut sites: BTreeMap<(u32, String, u32, BTreeSet<u32>, bool), Site> = BTreeMap::new();
    for function in functions {
        let Some(outer) = links.outer(function) else {
            continue;
        };
        let Some(from) = definition(outer) else {
            continue;
        };
        // The closure it is and those around that one, up to one that is a task.
        let starts = function.name.match_indices("::{closure#").map(|(at, _)| at);
        let ends: Vec<usize> = starts.skip(1).chain([function.name.len()]).collect();
        let closures = ends.iter().rev().map(|end| &function.name[..*end]);
        let task = closures.clone().any(|name| tasks.contains(name));
        let closures = closures.take_while(|name| !tasks.contains(name));
        let around: Vec<_> = closures.filter_map(|name| around.get(name)).collect();
        for call in &function.calls {
            let span = call.span.as_ref().filter(|s| !test(&s.file));
            let Some(span) = span else { continue };
            let found = links.targets(&call.callee, outer);
            let to: BTreeSet<u32> = found.to.iter().copied().filter_map(definition).collect();
            let lines = sources.lines(&span.file);
            let pointer = names::pointer(&call.callee);
            let name = last(&plain(&call.callee)).to_string();
            let name = if pointer { String::new() } else { name };
            let line = place(&lines, span, &name);
            if to.is_empty() {
                if pointer || found.own || !found.to.is_empty() {
                    let calls = &mut definitions[from as usize].unresolved;
                    calls.insert((line, clean(&name)));
                }
                continue;
            }
            let code = (line as usize).checked_sub(1).and_then(|at| lines.get(at));
            let certain = found.certain && to.len() == 1;
            let key = (from, span.file.to_string(), line, to.clone(), certain);
            let site = sites.entry(key).or_insert_with(|| Site {
                from,
                file: clean(&span.file),
                line,
                to: to.into_iter().collect(),
                certain,
                code: cut(&clean(code.map_or("", |l| l.trim())), CODE),
                locks: BTreeSet::new(),
                around: BTreeSet::new(),
                task: false,
            });
            site.task |= task;
            let kind = |guard: &String| clean(&lock(guard));
            site.locks.extend(call.held.iter().map(kind));
            let around = around.iter().copied().flatten().copied();
            site.around.extend(around.map(kind));
        }
    }
    Ok((definitions, sites.into_values().collect()))
}

/// The line of `span` that has the name of its call. The arguments of the call end where `span`
/// does, so the name is before the bracket that they start with.
fn place(lines: &[String], span: &Span, name: &str) -> u32 {
    let mut depth = 0;
    for number in (span.line.max(1)..=span.last_line).rev() {
        let line = lines.get(number as usize - 1).map_or("", String::as_str);
        let end = line
            .char_indices()
            .nth((span.end_column as usize).saturating_sub(1));
        let end = end.filter(|_| number == span.last_line);
        let line = &line[..end.map_or(line.len(), |(at, _)| at)];
        for (at, sign) in line.char_indices().rev() {
            match sign {
                ')' => depth += 1,
                '(' if depth > 1 => depth -= 1,
                '(' => {
                    let called = |rest: &str| rest.is_empty() || rest.starts_with("::<");
                    let found = has(&line[..at], name, called);
                    return if found { number } else { span.line };
                }
                _ => {}
            }
        }
    }
    span.line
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
