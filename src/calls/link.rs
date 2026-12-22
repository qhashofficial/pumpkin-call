//! Turns the functions of the MIR into definitions and calls between them, with their places in
//! the source.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::Result;

use super::crates::{Crates, split};
use super::lines::{place, range};
use super::mir::{Call, Closure, Function};
use super::names::{self, Callee, Header, last, parameter, parts, plain, type_name};
use super::source::{Declared, Sources, test};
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

/// Traits of the standard library that do with references what they do with what those are of.
const THROUGH: [&str; 4] = ["PartialEq", "PartialOrd", "Ord", "Hash"];

/// The function that one of the standard library calls in an `impl` without that one.
fn behind(of_trait: &str, function: &str) -> Option<&'static str> {
    match (of_trait, function) {
        ("PartialEq", "ne") => Some("eq"),
        ("PartialOrd", "lt" | "le" | "gt" | "ge") => Some("partial_cmp"),
        _ => None,
    }
}

fn standard(name: &str) -> bool {
    STANDARD.contains(&format!(" {name} "))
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

/// An `impl` of one of the crates.
struct Block {
    /// The crate it is in.
    of: usize,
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
    /// Whether it is in one of the crates even if nothing was found.
    own: bool,
}

struct Links<'a> {
    functions: &'a [Function],
    numbers: HashMap<&'a str, Vec<usize>>,
    /// Names as a reader of the source writes them.
    pretty: Vec<String>,
    /// The functions that a derive wrote.
    derived: HashSet<usize>,
    blocks: Vec<Block>,
    /// The blocks of each trait, and the block of each function.
    traits: HashMap<String, Vec<usize>>,
    block_of: HashMap<usize, usize>,
    /// The functions of types, of modules and of the traits themselves, with the path of what
    /// they are in.
    own: HashMap<(String, String), Vec<(usize, String)>>,
    /// Those of modules only.
    free: HashMap<String, Vec<(usize, String)>>,
    /// The functions that a macro wrote for types it names.
    written: HashMap<String, Vec<usize>>,
    /// The modules in which a macro or a derive wrote a function with this name.
    macros: HashMap<String, HashSet<String>>,
    closures: HashMap<&'a Closure, usize>,
    crates: Crates,
}

/// Whether the path `long` ends with `short`.
fn ends(long: &str, short: &str) -> bool {
    let rest = long.strip_suffix(short);
    rest.is_some_and(|rest| rest.is_empty() || rest.ends_with("::"))
}

/// The module that a file of a crate is.
fn module_of(file: &str) -> String {
    let path = file.split_once("/src/").map_or("", |(_, path)| path);
    let parts = path.trim_end_matches(".rs").split('/');
    let parts = parts.filter(|part| !["lib", "main", "mod"].contains(part));
    parts.collect::<Vec<_>>().join("::")
}

/// The function that a closure with this full name is right in, with the closure it can be in.
fn around(name: &str) -> Option<&str> {
    let (around, last) = name.rsplit_once("::")?;
    last.starts_with("{closure#").then_some(around)
}

/// The function a closure is written in.
fn outer(name: &str) -> &str {
    around(name).map_or(name, outer)
}

/// The name of a function without the closures it is in.
fn shown(name: &str) -> String {
    let parts = name
        .split("::")
        .filter(|part| !part.starts_with("{closure#"));
    parts.collect::<Vec<_>>().join("::")
}

impl<'a> Links<'a> {
    fn new(functions: &'a [Function], sources: &Sources, files: &[String]) -> Result<Self> {
        let mut links = Self {
            functions,
            numbers: HashMap::new(),
            pretty: Vec::new(),
            derived: HashSet::new(),
            blocks: Vec::new(),
            traits: HashMap::new(),
            block_of: HashMap::new(),
            own: HashMap::new(),
            free: HashMap::new(),
            written: HashMap::new(),
            macros: HashMap::new(),
            closures: HashMap::new(),
            crates: Crates::new(functions, sources, files)?,
        };
        // An `impl` without a function counts too: it says that the ones of its trait run.
        let mut places = HashMap::new();
        for of in 0..links.crates.all.len() {
            for place in links.crates.all[of].declared.impls.clone() {
                let header = sources.header(&place.0, place.1, place.2);
                let block = header.map(|header| links.block(of, &place.0, header));
                places.insert(place, block);
            }
        }
        for (at, function) in functions.iter().enumerate() {
            links.numbers.entry(&function.name).or_default().push(at);
            let krate = links.crates.of(&function.name);
            let (_, name) = split(&function.name);
            if let Some(closure) = &function.closure {
                links.closures.insert(closure, at);
            }
            let Some((before, after, file, line, column)) = implementation(name) else {
                links.in_module(at, krate, name);
                continue;
            };
            let module = plain(before);
            let modules = module.split("::").map(str::to_string);
            links.crates.all[krate].modules.extend(modules);
            let place = (file.to_string(), line, column);
            let block = *places.entry(place).or_insert_with(|| {
                let header = sources.header(file, line, column);
                header.map(|header| links.block(krate, file, header))
            });
            let after = after.trim_start_matches("::");
            let Some(block) = block else {
                links.derived.insert(at);
                let function = last(&plain(after)).to_string();
                let modules = links.macros.entry(function.clone()).or_default();
                modules.insert(format!("{}::", module_of(file)));
                links.crates.all[krate].derived.insert(function);
                links.pretty.push(name.to_string());
                continue;
            };
            links.block_of.insert(at, block);
            let block = &mut links.blocks[block];
            let of = type_name(&block.header.of);
            // A macro has only a sign for the type, but `self` can be of one.
            let receivers = function.receivers.iter().filter(|_| block.header.written());
            let types = receivers.flat_map(|receiver| names::words(receiver));
            let known = |word: &&str| {
                links
                    .crates
                    .all
                    .iter()
                    .any(|c| c.declared.types.contains(*word))
            };
            let mut types = types.filter(known);
            let shown = match (types.next(), types.next()) {
                (Some(one), None) => block.name.replace(&of, one),
                _ => block.name.clone(),
            };
            let path = plain(&self::shown(after));
            links
                .pretty
                .push(format!("{shown}::{}", self::shown(after)));
            if around(name).is_some() || function.constant {
                continue;
            }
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
        Ok(links)
    }

    /// Adds a function of a module, or one that a trait itself has.
    fn in_module(&mut self, at: usize, of_crate: usize, name: &str) {
        let path = plain(&shown(name));
        let (of, function_name) = path.rsplit_once("::").unwrap_or(("", &path));
        let modules = of.split("::").map(str::to_string);
        self.crates.all[of_crate].modules.extend(modules);
        let function = &self.functions[at];
        // A reader sees the module in the name of the file.
        let module = function.start.as_ref().map(|(file, _)| module_of(file));
        let rest = module.and_then(|module| path.strip_prefix(&module)?.strip_prefix("::"));
        self.pretty.push(rest.unwrap_or(&path).to_string());
        if around(name).is_some() || function.constant {
            return;
        }
        let key = (last(of).to_string(), function_name.to_string());
        let own = self.own.entry(key).or_default();
        own.push((at, of.to_string()));
        if !last(of).starts_with(char::is_uppercase) {
            let file = function.start.as_ref().map_or("", |(file, _)| file);
            let of = if of.is_empty() {
                module_of(file)
            } else {
                of.to_string()
            };
            let free = self.free.entry(function_name.to_string()).or_default();
            free.push((at, of));
        }
    }

    /// Adds an `impl` of `file` in the crate `of_crate`.
    fn block(&mut self, of_crate: usize, file: &str, mut header: Header) -> usize {
        let of = type_name(&header.of);
        let name = header.of_trait.as_ref().map_or_else(
            || of.clone(),
            |of_trait| format!("<{of} as {}>", type_name(of_trait)),
        );
        let declared = &self.crates.all[of_crate].declared;
        header.of = declared.real(file, &header.of);
        header.of_trait = header.of_trait.map(|t| declared.real(file, &t));
        if let Some(of_trait) = &header.of_trait {
            let blocks = self.traits.entry(type_name(of_trait)).or_default();
            blocks.push(self.blocks.len());
        }
        self.blocks.push(Block {
            of: of_crate,
            header,
            functions: HashMap::new(),
            name,
        });
        self.blocks.len() - 1
    }

    fn crate_of(&self, at: usize) -> usize {
        self.crates.of(&self.functions[at].name)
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
        let path = self.crates.real(path, self.crate_of(from));
        match names::callee(&path) {
            Callee::Trait {
                of,
                of_trait,
                function,
            } => {
                // `into` of the standard library calls `from` of the other type.
                let of_from = match type_name(of_trait).as_str() {
                    "Into" => format!("From<{of}>"),
                    "TryInto" => format!("TryFrom<{of}>"),
                    name => return self.through(of, of_trait, name, &function, from),
                };
                let into = of_trait.split_once('<').map_or("", |(_, into)| into);
                let into = into.strip_suffix('>').unwrap_or(into);
                self.of_trait(into, &of_from, &function.replace("into", "from"), from)
            }
            Callee::Own { of, function } => self.of_type(of, &function, from),
        }
    }

    /// The functions that a call of the trait `name` can reach, also through the ones that the
    /// standard library has of it.
    fn through(
        &self,
        of: &str,
        of_trait: &str,
        name: &str,
        function: &str,
        from: usize,
    ) -> Targets {
        let (mut of, mut of_trait) = (of, of_trait.to_string());
        while let Some(inner) = names::referent(of).filter(|_| THROUGH.contains(&name)) {
            if let Some((path, argument)) = of_trait.split_once('<') {
                let Some(argument) = names::referent(argument) else {
                    break;
                };
                of_trait = format!("{path}<{argument}");
            }
            of = inner;
        }
        let found = self.of_trait(of, &of_trait, function, from);
        let behind = behind(name, function).filter(|_| found.to.is_empty());
        behind.map_or(found, |function| {
            self.of_trait(of, &of_trait, function, from)
        })
    }

    /// Whether `self` of a function is the type `of`.
    fn is_for(&self, at: usize, of: &str) -> bool {
        let receivers = &self.functions[at].receivers;
        receivers.iter().any(|r| names::words(r).contains(&of))
    }

    fn has_self(&self, at: usize) -> bool {
        !self.functions[at].receivers.is_empty()
    }

    /// The blocks of a trait that is in one of the crates `traits`, or in none of them all.
    fn blocks_of(&self, name: &str, traits: &[usize]) -> Vec<usize> {
        // Another crate can have a trait with the same name.
        let has = |of: usize| self.crates.all[of].declared.traits.contains(name);
        let same = |block: &&usize| {
            let of = self.blocks[**block].of;
            if has(of) {
                traits.contains(&of)
            } else {
                traits.is_empty() || traits.iter().any(|of| has(*of))
            }
        };
        let blocks = self.traits.get(name).map_or(&[][..], Vec::as_slice);
        blocks.iter().filter(same).copied().collect()
    }

    fn of_trait(&self, of: &str, of_trait: &str, function: &str, from: usize) -> Targets {
        let (of_name, name) = (type_name(of), type_name(of_trait));
        let crate_of = self.crate_of(from);
        let having = |home| {
            self.crates
                .having(&name, home, |of, name| of.traits.contains(name))
        };
        // The crates that have the trait.
        let traits = self
            .crates
            .home(of_trait, crate_of)
            .map_or_else(Vec::new, having);
        let own = !traits.is_empty();
        // The function that the trait itself has.
        let default = own.then(|| self.own.get(&(name.clone(), function.to_string())));
        let default = default.flatten().map_or(&[][..], Vec::as_slice);
        let default = default.iter().map(|(at, _)| *at);
        let default = default.filter(|at| traits.contains(&self.crate_of(*at)));
        let default: BTreeSet<usize> = default.collect();
        let blocks = self.blocks_of(&name, &traits);
        // In an `impl` for all types its parameter is what it is for.
        let here = self.block_of.get(&from).filter(|block| {
            let header = &self.blocks[**block].header;
            blocks.contains(block) && header.wide() && header.of == of
        });
        let mut blocks = blocks.iter().map(|at| &self.blocks[*at]);
        let homes = self.crates.homes(&format!("{of} {of_trait}"), crate_of);
        let mut fitting: Vec<&Block> = if let Some(here) = here {
            vec![&self.blocks[*here]]
        } else if names::open(of) || self.crates.all[crate_of].declared.bound.contains(&of_name) {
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
            let fits =
                |block: &&Block| homes.contains(&block.of) && block.header.fits(of, of_trait);
            blocks.filter(fits).collect()
        };
        // An `impl` for one type rules out those for all types, and `self` says which types a
        // macro wrote one for.
        let direct = |b: &&Block| !b.header.wide() && !b.header.written();
        let known = |b: &&Block| {
            let mut all = b.functions.values().flatten();
            b.header.written() && all.any(|at| self.is_for(*at, &of_name))
        };
        let having = homes.iter().map(|of| &self.crates.all[*of].declared);
        let having: Vec<_> = having.filter(|d| d.types.contains(&of_name)).collect();
        let several = having.len() > 1 || having.iter().any(|d| d.several.contains(&of_name));
        let found = if fitting.iter().any(direct) {
            // It can be for another type with the same name.
            if !several {
                fitting.retain(direct);
            }
            true
        } else if fitting.iter().any(known) {
            fitting.retain(known);
            true
        } else {
            // A macro can have written one that nothing here shows.
            here.is_some()
                || !fitting.is_empty()
                    && !homes
                        .iter()
                        .any(|of| self.crates.all[*of].derived.contains(function))
        };
        // Another crate can have more for a type that the call does not say.
        let unknown = !own && names::words(of_trait).into_iter().any(names::unknown);
        let mut to = BTreeSet::new();
        let mut certain = found && !unknown;
        // Whether an `impl` leaves it to a trait of another crate, which is not here.
        let mut left = false;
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
                left |= default.is_empty() && !own;
            }
        }
        if fitting.is_empty() {
            to.extend(&default);
        }
        Targets {
            certain: certain && !(left && (several || standard(&name))) && to.len() == 1,
            to,
            own: own || left,
        }
    }

    fn of_type(&self, of: &str, function: &str, from: usize) -> Targets {
        let from = self.crate_of(from);
        let Some(home) = self.crates.home(of, from) else {
            return Targets::default();
        };
        let of_name = type_name(of);
        let homes = self.crates.having(&of_name, home, Declared::has);
        let homes = if homes.is_empty() { vec![home] } else { homes };
        let here = |at: usize| homes.contains(&self.crate_of(at));
        let path = plain(of);
        // A path can start with the crate.
        let path = match split(&path) {
            _ if path == self.crates.all[home].name => "",
            (first, rest) if first == self.crates.all[home].name => rest,
            _ => &path,
        };
        let of_name = if path.is_empty() {
            String::new()
        } else {
            of_name
        };
        let key = (of_name.clone(), function.to_string());
        let found = self.own.get(&key).map_or(&[][..], Vec::as_slice);
        let found: Vec<_> = found.iter().filter(|(at, _)| here(*at)).collect();
        let module = !of_name.starts_with(char::is_uppercase);
        if found.is_empty() && module && (path.is_empty() || home != from) {
            return self.elsewhere(path, function, home, from);
        }
        if found.is_empty() {
            // A macro can have written it.
            let known = |of: &usize| self.crates.all[*of].declared.types.contains(&of_name);
            let written = self.written.get(function);
            let written = written.filter(|_| homes.iter().any(known));
            let written = written.map_or(&[][..], Vec::as_slice);
            let written = || written.iter().copied().filter(|at| here(*at));
            let its: BTreeSet<usize> = written().filter(|at| self.is_for(*at, &of_name)).collect();
            return Targets {
                certain: its.len() == 1,
                to: if its.is_empty() {
                    written().filter(|at| !self.has_self(*at)).collect()
                } else {
                    its
                },
                own: false,
            };
        }
        // Of two with one name it is the one in the module that the call names.
        let same = |home: &str| ends(home, path) || ends(path, home);
        let any = !found.iter().any(|(_, home)| same(home));
        let macros = self.macros.get(function).filter(|_| any);
        if macros.is_some_and(|of| of.iter().any(|of| path.starts_with(of))) {
            // A macro wrote it for another type with the same name.
            return Targets {
                own: true,
                ..Targets::default()
            };
        }
        let to = found.iter().filter(|(_, home)| any || same(home));
        let mut to: BTreeSet<usize> = to.map(|(at, _)| *at).collect();
        // Or a macro wrote it in the module that the call names.
        let module = path.rsplit_once("::").map_or("", |(module, _)| module);
        let there = |at: &usize| {
            let (_, name) = split(&self.functions[*at].name);
            let of = implementation(name).map_or("", |(of, ..)| of.trim_end_matches("::"));
            ends(of, module) || ends(module, of)
        };
        let written = self.written.get(function).filter(|_| any);
        let written = written.into_iter().flatten().copied();
        let written = written.filter(|at| here(*at) && there(at));
        to.extend(written.filter(|at| self.is_for(*at, &of_name) || !self.has_self(*at)));
        Targets {
            certain: to.len() == 1,
            to,
            own: false,
        }
    }

    /// A function of a module in another crate than `from`. The crate `home` that the call names can
    /// only pass it on.
    fn elsewhere(&self, path: &str, function: &str, home: usize, from: usize) -> Targets {
        let sees = &self.crates.all[home].sees;
        let free = self.free.get(function).map_or(&[][..], Vec::as_slice);
        let free = free.iter().map(|(at, of)| (*at, self.crate_of(*at), of));
        let free: Vec<_> = free
            .filter(|(_, of, _)| *of != from && sees.contains(of))
            .collect();
        let module = |of: &str| !path.is_empty() && (ends(of, path) || ends(path, of));
        let best = free
            .iter()
            .map(|(_, of, at)| (module(at), *of == home))
            .max();
        let to = free
            .iter()
            .filter(|(_, of, at)| Some((module(at), *of == home)) == best);
        let to: BTreeSet<usize> = to.map(|(at, ..)| *at).collect();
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
            && around(&function.name).is_none()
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

    let (tasks, locked) = (links.tasks(), links.around());
    let mut sites: BTreeMap<(u32, String, u32, BTreeSet<u32>, bool), Site> = BTreeMap::new();
    for function in functions {
        let Some(outer) = links.outer(function) else {
            continue;
        };
        let Some(from) = definition(outer) else {
            continue;
        };
        // The closure it is and those around that one, up to one that is a task.
        let closures =
            std::iter::successors(Some(function.name.as_str()), |name| self::around(name));
        let closures = closures.take_while(|name| self::around(name).is_some());
        let task = closures.clone().any(|name| tasks.contains(name));
        let closures = closures.take_while(|name| !tasks.contains(name));
        let held: Vec<_> = closures.filter_map(|name| locked.get(name)).collect();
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
            let held = held.iter().copied().flatten().copied();
            site.around.extend(held.map(kind));
        }
    }
    Ok((definitions, sites.into_values().collect()))
}
