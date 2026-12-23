//! Reads the compiler's MIR as text: the calls of each function, the functions it passes on, where
//! they are in the source, and the locks that are held at each of them.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::BufRead;
use std::sync::Arc;

use anyhow::{Result, bail};
use regex::{Captures, Regex};

use super::names;

/// Steps of the search for held locks in one function, in case it does not settle.
const STEPS: usize = 20_000;

/// A piece of the source.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Span {
    pub file: Arc<str>,
    pub line: u32,
    pub last_line: u32,
    pub column: u32,
    pub end_column: u32,
}

/// Where a closure or an async block starts, which is all its type says about it.
pub type Closure = (String, u32, u32);

pub struct Function {
    /// The crate and then the name as the compiler writes it.
    pub name: String,
    pub closure: Option<Closure>,
    /// Whether it is a constant or a static, whose value can have closures and calls.
    pub constant: bool,
    /// Where its type of result stands in the source.
    pub start: Option<(Arc<str>, u32)>,
    /// The types of `self`, several if a macro wrote it for several.
    pub receivers: BTreeSet<String>,
    pub calls: Vec<Call>,
}

pub struct Call {
    pub callee: String,
    /// Whether it is no call: the function is a value here, which something else can call.
    pub passed: bool,
    pub span: Option<Span>,
    /// Closures in the types or the arguments of the call.
    pub closures: Vec<Closure>,
    /// The types of the guards that are alive during the call.
    pub held: BTreeSet<String>,
}

struct Block {
    cleanup: bool,
    steps: Vec<String>,
    end: Option<(String, Option<Span>)>,
    /// The functions that a step names, or the end, whose number is the one after the last step.
    named: Vec<(usize, String, Option<Span>)>,
}

/// A function while its lines are read.
struct Body {
    function: Function,
    /// The type of the first argument.
    first: String,
    /// The places that keep something locked, with the type of the guard.
    guards: HashMap<String, String>,
    /// Those of them that are arguments.
    arguments: BTreeSet<String>,
    blocks: Vec<Block>,
    /// The place of each block in `blocks`.
    numbers: HashMap<u32, usize>,
    /// The line with the place of the constant that the next line is about.
    constant: String,
}

struct Patterns {
    block: Regex,
    local: Regex,
    place: Regex,
    guard: Regex,
    span: Regex,
    closure: Regex,
    argument: Regex,
    field: Regex,
    moved: Regex,
    ended: Regex,
    assigned: Regex,
    state: Regex,
    target: Regex,
    result: Regex,
}

impl Patterns {
    fn new() -> Result<Self> {
        // A local, or a field of the state of an async block, which has the locals that outlive
        // an `.await`.
        let place = |before: &str| {
            let place = r"(?:(_[0-9]+)\b|\(\*_[0-9]+\) as (variant#[0-9]+\)\.[0-9]+): )";
            Regex::new(&format!("{before}{place}"))
        };
        Ok(Self {
            block: Regex::new(r"^    bb([0-9]+)( \(cleanup\))?: \{")?,
            local: Regex::new(r"^\s+let (?:mut )?(_[0-9]+): (.*?);(?:\s+//.*)?$")?,
            place: Regex::new(r"// return place in scope 0 at (\S+?):([0-9]+):")?,
            guard: Regex::new(concat!(
                r"^(?:std::(?:result::Result|option::Option|task::Poll|sync::PoisonError)<|\()*",
                r"((?:\w+::)*\w*(?:Mutex|RwLock\w*)Guard<|dashmap::(?:\w+::)*",
                r"(?:Ref|RefMut|RefMulti|RefMutMulti|Entry|OccupiedEntry|VacantEntry|Iter|IterMut)<)",
            ))?,
            span: Regex::new(concat!(
                r"// (?:scope [0-9]+ at|\+ span:) ",
                r"(\S+?):([0-9]+):([0-9]+): ([0-9]+):([0-9]+)",
            ))?,
            closure: Regex::new(concat!(
                r"\{(?:closure|async block|async closure|coroutine|async fn body)",
                r"@([^:}]+):([0-9]+):([0-9]+): [0-9]+:[0-9]+\}",
            ))?,
            argument: Regex::new(r"\b(_[0-9]+): ")?,
            field: Regex::new(r"\(\*_[0-9]+\) as (variant#[0-9]+\)\.[0-9]+): ")?,
            moved: place(r"move \(*")?,
            ended: place(r"^(?:StorageDead|drop)\(\(*")?,
            assigned: place(r"^\(*")?,
            state: Regex::new(r"^discriminant\(\(\*_[0-9]+\)\) = ([0-9]+)$")?,
            target: Regex::new(r"\bbb([0-9]+)\b")?,
            result: Regex::new(r"^((?:\(|_)[^=]*?) = ")?,
        })
    }

    fn closures(&self, text: &str) -> Vec<Closure> {
        let found = self.closure.captures_iter(text);
        found
            .map(|c| (c[1].to_string(), number(&c[2]), number(&c[3])))
            .collect()
    }

    /// The guard that the type at the start of `text` is or has in it.
    fn guard(&self, text: &str) -> Option<String> {
        let found = self.guard.captures(text)?.get(1)?;
        let (from, open) = (found.start(), found.end() - 1);
        let end = open + names::closing(&text[open..]);
        text.get(from..=end).map(str::to_string)
    }
}

/// The place that one of the patterns for places found.
fn found(captures: &Captures) -> String {
    let place = captures.get(1).or_else(|| captures.get(2));
    place.map_or("", |p| p.as_str()).to_string()
}

fn number(digits: &str) -> u32 {
    digits.parse().unwrap_or(0)
}

/// The name in `const NAME: Type = {`, or of a `static`. A part that the compiler took out of a
/// function or a constant is still written in it, as a closure is.
fn constant(line: &str) -> Option<String> {
    let line = line.strip_suffix(" = {")?;
    let line = line
        .strip_prefix("const ")
        .or_else(|| line.strip_prefix("static mut "))
        .or_else(|| line.strip_prefix("static "))
        .or_else(|| line.contains("::{constant#").then_some(line))?;
    // The place of an `impl` has `: ` too.
    let after = line.find(">::").unwrap_or(0);
    let name = &line[..after + line[after..].find(": ")?];
    Some(
        name.replace("::promoted[", "::{closure#promoted[")
            .replace("::{constant#", "::{closure#constant "),
    )
}

/// The functions of the crate `of`, in the order of the file. Those of a macro that have one name and one
/// place are one here.
pub fn read(of: &str, mut input: impl BufRead) -> Result<Vec<Function>> {
    let patterns = Patterns::new()?;
    let mut files: HashSet<Arc<str>> = HashSet::new();
    let mut functions: Vec<Function> = Vec::new();
    let mut places = HashMap::new();
    let mut body: Option<Body> = None;
    let mut bytes = Vec::new();
    let mut closed = true;
    while input.read_until(b'\n', &mut bytes)? > 0 {
        let text = String::from_utf8_lossy(&bytes);
        let line = text.trim_end_matches(['\n', '\r']);
        if !line.is_empty() {
            // A constant, a static or an allocation can also be one line.
            closed = bytes.ends_with(b"\n") && !line.starts_with(' ') && !line.ends_with('{');
        }
        if let Some(head) = line.strip_prefix("fn ") {
            body = Some(Body::new(head, &patterns));
        } else if let Some(name) = constant(line) {
            let mut constant = Body::new(&name, &patterns);
            constant.function.constant = true;
            body = Some(constant);
        } else if line.starts_with('}') {
            let function = body.take().map(|body| body.finish(&patterns));
            let part = |f: &Function| {
                let part = f.name.rsplit("::{closure#").next().unwrap_or("");
                part.starts_with("promoted[") || part.starts_with("constant ")
            };
            if let Some(mut function) = function.filter(|f| !f.calls.is_empty() || !part(f)) {
                function.name = format!("{of}::{}", function.name);
                let place = (function.name.clone(), function.start.clone());
                let at = *places.entry(place).or_insert(functions.len());
                if let Some(known) = functions.get_mut(at) {
                    known.calls.extend(function.calls);
                    known.receivers.extend(function.receivers);
                } else {
                    functions.push(function);
                }
            }
        } else if let Some(body) = &mut body {
            body.line(line, &patterns, &mut files);
        }
        bytes.clear();
    }
    if !closed {
        bail!("the MIR ends inside of a function, so a part of it is missing");
    }
    Ok(functions)
}

impl Body {
    /// `head` is `name(_1: Type, …) -> Type {`, or only the name of a constant.
    fn new(head: &str, patterns: &Patterns) -> Self {
        let (name, arguments) = head.split_once("(_1: ").unwrap_or_else(|| {
            let name = head.split("() -> ").next().unwrap_or(head);
            (name, "")
        });
        let closure = name
            .contains("{closure")
            .then(|| patterns.closures(arguments).into_iter().next());
        let guards = patterns.argument.captures_iter(head).filter_map(|c| {
            let kind = &head[c.get(0)?.end()..];
            Some((c[1].to_string(), patterns.guard(kind)?))
        });
        let guards: HashMap<String, String> = guards.collect();
        let first = arguments.split(") -> ").next().unwrap_or("");
        let first = first.split(", _2: ").next().unwrap_or("");
        Self {
            first: first.to_string(),
            arguments: guards.keys().cloned().collect(),
            guards,
            function: Function {
                name: name.trim().to_string(),
                closure: closure.flatten(),
                constant: false,
                start: None,
                receivers: BTreeSet::new(),
                calls: Vec::new(),
            },
            blocks: Vec::new(),
            numbers: HashMap::new(),
            constant: String::new(),
        }
    }

    fn line(&mut self, line: &str, patterns: &Patterns, files: &mut HashSet<Arc<str>>) {
        if let Some(block) = patterns.block.captures(line) {
            self.numbers.insert(number(&block[1]), self.blocks.len());
            self.blocks.push(Block {
                cleanup: block.get(2).is_some(),
                steps: Vec::new(),
                end: None,
                named: Vec::new(),
            });
            return;
        }
        let Some(block) = self.blocks.last_mut() else {
            if let Some(place) = patterns.place.captures(line) {
                self.function.start = Some((intern(files, &place[1]), number(&place[2])));
            }
            if let Some(local) = patterns.local.captures(line)
                && let Some(guard) = patterns.guard(&local[2])
            {
                self.guards.insert(local[1].to_string(), guard);
            }
            if line.starts_with("    debug self => _1;") {
                self.function.receivers.insert(self.first.clone());
            }
            return;
        };
        if !line.starts_with("        ") {
            return;
        }
        let mut place = |line: &str| {
            patterns.span.captures(line).map(|c| Span {
                file: intern(files, &c[1]),
                line: number(&c[2]),
                last_line: number(&c[4]),
                column: number(&c[3]),
                end_column: number(&c[5]),
            })
        };
        let text = line.trim();
        if text.starts_with("//") {
            // The constants of a statement come below it, each with its place first.
            if text.starts_with("// + span: ") {
                line.clone_into(&mut self.constant);
            } else if let Some(name) = function(text) {
                let steps = block.steps.len();
                let at = if block.end.is_some() {
                    steps
                } else {
                    steps.saturating_sub(1)
                };
                let name = name.to_string();
                block.named.push((at, name, place(&self.constant)));
            }
            return;
        }
        let text = text.split_once("; // ").map_or(text, |(text, _)| text);
        let nothing = ["StorageLive", "PlaceMention", "FakeRead", "nop", "debug "];
        if text.is_empty() || text == "}" || nothing.iter().any(|n| text.starts_with(n)) {
            return;
        }
        for field in patterns.field.captures_iter(text) {
            let kind = field.get(0).map_or("", |f| &text[f.end()..]);
            if let Some(guard) = patterns.guard(kind) {
                self.guards.insert(field[1].to_string(), guard);
            }
        }
        let span = place(line);
        let ends = [
            "goto",
            "return",
            "switchInt",
            "unreachable",
            "drop(",
            "resume",
        ];
        if text.contains(" -> [")
            || text.contains(" -> bb")
            // A call that never returns.
            || text.contains(" -> unwind ")
            || ends.iter().any(|end| text.starts_with(end))
        {
            block.end = Some((text.to_string(), span));
        } else {
            block.steps.push(text.to_string());
        }
    }

    /// Follows the guards through the blocks and notes the calls.
    fn finish(mut self, patterns: &Patterns) -> Function {
        let mut held: Vec<BTreeSet<String>> = vec![BTreeSet::new(); self.blocks.len()];
        if !self.guards.is_empty() {
            let next: Vec<_> = self.blocks.iter().map(|b| self.next(b, patterns)).collect();
            let mut waiting: Vec<usize> = self.numbers.get(&0).copied().into_iter().collect();
            for &first in &waiting {
                held[first].clone_from(&self.arguments);
            }
            let mut seen = HashSet::new();
            for _ in 0..STEPS {
                let Some(at) = waiting.pop() else { break };
                let after = self.pass(at, held[at].clone(), patterns, false);
                for (to, resumed) in &next[at] {
                    let kept = after
                        .iter()
                        .filter(|p| !resumed || p.starts_with("variant"));
                    let kept: BTreeSet<String> = kept.cloned().collect();
                    if seen.insert(*to) || !kept.is_subset(&held[*to]) {
                        held[*to].extend(kept);
                        waiting.push(*to);
                    }
                }
            }
        }
        for (at, held) in held.into_iter().enumerate() {
            self.pass(at, held, patterns, true);
        }
        self.function
    }

    /// The blocks that can come after `block`, and whether that is after an `.await`.
    fn next(&self, block: &Block, patterns: &Patterns) -> Vec<(usize, bool)> {
        let end = block.end.as_ref().map_or("", |(text, _)| text);
        let targets = end.rsplit(" -> ").next().unwrap_or(end);
        let targets = patterns.target.captures_iter(targets);
        let mut next: Vec<(usize, bool)> = targets
            .filter_map(|t| Some((*self.numbers.get(&number(&t[1]))?, false)))
            .collect();
        // An async block that waits returns, and its first block goes on from the state it set.
        let state = block.steps.iter().find_map(|s| patterns.state.captures(s));
        if end.starts_with("return")
            && let Some(state) = state
            && let Some(first) = self.numbers.get(&0)
            && let Some((first, _)) = &self.blocks[*first].end
        {
            let after = first.split(['[', ',']).find_map(|to| {
                let to = to.trim().strip_prefix(&state[1])?.strip_prefix(": bb")?;
                self.numbers.get(&number(to.trim_end_matches(']')))
            });
            next.extend(after.map(|to| (*to, true)));
        }
        next
    }

    /// The guards that are alive after a block that starts with `held`.
    fn pass(
        &mut self,
        at: usize,
        mut held: BTreeSet<String>,
        patterns: &Patterns,
        note: bool,
    ) -> BTreeSet<String> {
        let block = &self.blocks[at];
        let kinds = |held: &BTreeSet<String>| {
            let kinds = held.iter().filter_map(|place| self.guards.get(place));
            kinds.cloned().collect::<BTreeSet<String>>()
        };
        // The functions that a step or the end passes on, without the one that it calls.
        let passed = |held: &BTreeSet<String>, number: usize, called: &str| {
            let named = block.named.iter().filter(|(at, ..)| *at == number);
            let mut named: Vec<_> = named.map(|(_, name, span)| (name, span)).collect();
            if let Some(own) = named.iter().position(|(name, _)| *name == called) {
                named.remove(own);
            }
            named.retain(|(name, _)| !names::constructor(name));
            let calls = named.into_iter().map(|(name, span)| Call {
                callee: name.clone(),
                passed: true,
                span: span.clone(),
                closures: Vec::new(),
                held: kinds(held),
            });
            calls.collect::<Vec<_>>()
        };
        let note = note && !block.cleanup;
        // What a statement or a call moves, and what it writes to.
        let step = |held: &mut BTreeSet<String>, text: &str, result: &str| {
            for moved in patterns.moved.captures_iter(text) {
                held.remove(&found(&moved));
            }
            if let Some(place) = patterns.assigned.captures(result) {
                let place = found(&place);
                if self.guards.contains_key(&place) {
                    held.insert(place);
                }
            }
        };
        for (number, text) in block.steps.iter().enumerate() {
            if note {
                self.function.calls.extend(passed(&held, number, ""));
            }
            if let Some(ended) = patterns.ended.captures(text) {
                held.remove(&found(&ended));
            } else {
                step(&mut held, text, text);
            }
        }
        let Some((text, span)) = &block.end else {
            return held;
        };
        if let Some(ended) = patterns.ended.captures(text) {
            held.remove(&found(&ended));
            return held;
        }
        let others = [
            "drop(",
            "switchInt",
            "assert",
            "goto",
            "falseEdge",
            "falseUnwind",
            "yield",
        ];
        if others.iter().any(|other| text.starts_with(other)) {
            return held;
        }
        let Some((result, callee, arguments)) = call(text, patterns) else {
            return held;
        };
        if note {
            self.function.calls.push(Call {
                callee: callee.to_string(),
                passed: false,
                span: span.clone(),
                closures: patterns.closures(&format!("{callee} {arguments}")),
                held: kinds(&held),
            });
            let passed = passed(&held, block.steps.len(), callee);
            self.function.calls.extend(passed);
        }
        step(&mut held, arguments, result.unwrap_or(""));
        held
    }
}

fn intern(files: &mut HashSet<Arc<str>>, file: &str) -> Arc<str> {
    // An `include!` of a file elsewhere leaves `a/../` in its path.
    let mut parts: Vec<&str> = Vec::new();
    for part in file.split('/') {
        if part == ".." && parts.last().is_some_and(|last| !["", ".."].contains(last)) {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    let file = parts.join("/");
    if let Some(known) = files.get(file.as_str()) {
        return Arc::clone(known);
    }
    let new: Arc<str> = file.into();
    files.insert(Arc::clone(&new));
    new
}

/// `text` with `_` for each byte in a string or a character, which can be a bracket.
fn without_texts(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let end = match first {
            '"' => {
                let mut escaped = false;
                let end = rest[1..].find(|c| {
                    let ends = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    ends
                });
                end.map_or(rest.len(), |end| end + 2)
            }
            '\'' if rest[1..].starts_with(['(', ')', '"']) && rest[2..].starts_with('\'') => 3,
            _ => 0,
        };
        if end == 0 {
            out.push(first);
            rest = &rest[first.len_utf8()..];
        } else {
            out.push_str(&"_".repeat(end));
            rest = &rest[end..];
        }
    }
    out
}

/// The function that a constant is, from the line with its type and value.
fn function(text: &str) -> Option<&str> {
    let text = text.strip_prefix("// + const_: Const { ty: ")?;
    // Only the type of a function starts like this and ends with a name.
    let types = ["fn(", "for<", "unsafe ", "extern "];
    types.iter().find(|start| text.starts_with(**start))?;
    let (_, name) = text.rsplit_once("}, val: Value(")?;
    name.strip_suffix(") }")
}

/// `_5 = f::<T>(arguments) -> [return: bb1, …]` as the result, what is called and the arguments.
fn call<'a>(text: &'a str, patterns: &Patterns) -> Option<(Option<&'a str>, &'a str, &'a str)> {
    let hidden = without_texts(text);
    let mut head = &text[..hidden.rfind(" -> ")?];
    let mut result = None;
    let mut start = 0;
    if let Some(found) = patterns.result.captures(head) {
        result = found.get(1).map(|r| r.as_str());
        start = found[0].len();
        head = &head[start..];
    }
    let inner = head.strip_suffix(')')?;
    let mut depth = 1;
    for (at, byte) in hidden[start..][..inner.len()].bytes().enumerate().rev() {
        match byte {
            b')' => depth += 1,
            b'(' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some((result, &inner[..at], &inner[at + 1..]));
        }
    }
    None
}
