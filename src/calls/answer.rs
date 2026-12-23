//! The text of the answers from a call map.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use anyhow::{Result, bail};

use super::{CallMap, Definition, Site, WITHOUT_PASSED};

/// Calls shown of each direction when both are asked for.
const SHORT: usize = 8;
/// Lines of a page.
const PAGE: usize = 30;
/// Functions of one name that are all shown.
const TOGETHER: usize = 3;
/// Names listed when a question fits more.
const CHOICES: usize = 8;

/// What a question names.
enum Found {
    Functions(Vec<u32>),
    File(String),
    /// What to choose from when it names too much.
    Choice(String),
    /// Why it is nothing of these.
    Nothing(String),
}

/// Answers the tool `calls`. `spec` is the version as the caller wrote it, and `code` says
/// whether lines of Pumpkin's source are shown.
pub fn answer(
    map: &CallMap,
    spec: &str,
    args: &HashMap<String, String>,
    code: bool,
) -> Result<String> {
    let arg = |key: &str| args.get(key).map_or("", String::as_str);
    let page = args.get("page").map_or("1", String::as_str);
    let Some(page) = page.parse().ok().filter(|page| *page > 0) else {
        bail!("`{page}` is not a page number");
    };
    let mut out = map.header(spec, arg("base"));
    match map.find(arg("query")) {
        Found::Nothing(why) => {
            let _ = writeln!(out, "\nNOT IN THE MAP: {why}");
        }
        Found::File(file) => out.push_str(&map.file(&file, page)),
        Found::Choice(what) => {
            let _ = writeln!(out, "\nWHICH ONE: {what}");
        }
        Found::Functions(numbers) => {
            let from = if arg("direction").is_empty() {
                0
            } else {
                (page - 1).saturating_mul(PAGE)
            };
            for &number in &numbers {
                let shown = &map.definitions[number as usize];
                let (name, place) = (short(&shown.name), shown.place());
                let _ = writeln!(out, "\n`{name}`  {place}-{}", shown.end);
                for direction in ["callers", "callees"] {
                    if [direction, ""].contains(&arg("direction")) {
                        let both = arg("direction").is_empty();
                        let count = if both { SHORT } else { PAGE };
                        out.push_str(&map.list(number, direction, from, count, code));
                    }
                }
            }
            if arg("direction") != "callees" {
                let listed = numbers.iter().map(|number| &map.callers[*number as usize]);
                let listed = listed.filter(|callers| callers.len() > from).flatten();
                let (certain, possible): (Vec<_>, Vec<_>) =
                    map.calls(listed).into_iter().partition(|site| site.certain);
                let certain = match certain.len() {
                    0 => None,
                    1 => Some("this caller".to_string()),
                    count if numbers.len() == 1 => Some(format!("these {count} callers")),
                    _ => Some("these callers".to_string()),
                };
                out.push_str(&reminder(certain, !possible.is_empty()));
            }
        }
    }
    Ok(out)
}

/// The last line of an answer that lists callers. `certain` is what it calls the certain ones.
fn reminder(certain: Option<String>, possible: bool) -> String {
    let callers = match (certain, possible) {
        (None, false) => return String::new(),
        (None, true) => "the possible callers that apply".to_string(),
        (Some(certain), false) => certain,
        (Some(certain), true) => format!("{certain}, and the possible ones that apply"),
    };
    format!("\nAfter you edit, check your git diff against {callers}.\n")
}

/// What stands below the entries of a page. `how` is how to ask for another one.
fn below(all: usize, from: usize, count: usize, how: &str) -> String {
    let shown = from.saturating_add(count).min(all);
    if from > 0 && from >= all {
        let last = all.div_ceil(PAGE).max(1);
        format!("- nothing on this page, the last one is page {last}\n")
    } else if shown < all {
        let (left, page) = (all - shown, shown / PAGE + 1);
        format!("- {left} more: {how}page {page}\n")
    } else {
        String::new()
    }
}

/// The name in `query`, which can be a whole signature.
fn called(query: &str) -> &str {
    let signature = query.split_once("fn ");
    if let Some((_, name)) = signature.filter(|(q, _)| q.is_empty() || q.ends_with(' ')) {
        return name.split(['(', '<', '{', ' ']).next().unwrap_or(name);
    }
    let arguments = query.split_once('(').map(|(name, _)| name.trim_end());
    let closed = |name: &&str| name.matches('<').count() == name.matches('>').count();
    arguments.filter(closed).unwrap_or(query)
}

/// `<Type as Trait>::function` as `Type::function`.
fn short(name: &str) -> String {
    let parts = name
        .strip_prefix('<')
        .and_then(|name| name.split_once(" as "));
    match parts.and_then(|(of, rest)| Some((of, rest.split_once(">::")?.1))) {
        Some((of, function)) => format!("{of}::{function}"),
        None => name.to_string(),
    }
}

/// `Trait::function` for `<Type as Trait>::function`.
fn of_trait(name: &str) -> Option<String> {
    let (_, rest) = name.strip_prefix('<')?.split_once(" as ")?;
    let (name, function) = rest.split_once(">::")?;
    Some(format!("{name}::{function}"))
}

/// `name` without the parameters behind `::`.
fn bare(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some((before, after)) = rest.split_once("::<") {
        out.push_str(before);
        let mut depth = 1;
        let end = after.char_indices().find(|(_, c)| {
            depth += match c {
                '<' => 1,
                '>' => -1,
                _ => 0,
            };
            depth == 0
        });
        rest = end.map_or("", |(at, _)| &after[at + 1..]);
    }
    out + rest
}

/// How many of `calls` only pass the function on.
fn passes(calls: &[&Site], what: &str) -> String {
    match calls.iter().filter(|site| site.passed).count() {
        0 => String::new(),
        1 => format!(", 1 of them only passes {what} on"),
        count => format!(", {count} of them only pass {what} on"),
    }
}

fn plural(count: usize, one: &str) -> String {
    let s = if count == 1 { "" } else { "s" };
    format!("{count} {one}{s}")
}

impl Definition {
    fn place(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }

    /// The modules and the type it is in, and its name.
    fn path(&self) -> Vec<String> {
        let file = self.file.rsplit("src/").next().unwrap_or(&self.file);
        let file = file.strip_suffix(".rs").unwrap_or(file);
        let modules = file
            .split('/')
            .filter(|m| !["mod", "lib", "main"].contains(m));
        let mut path: Vec<String> = modules.map(str::to_string).collect();
        let name = short(&self.name);
        let mut parts = name.split("::").peekable();
        if path.last().map(String::as_str) == parts.peek().copied() {
            path.pop();
        }
        path.extend(parts.map(str::to_string));
        path
    }

    /// Whether every part of `name` fits, not only the last one.
    fn is(&self, name: &str) -> bool {
        if self.name == name
            || short(&self.name) == name
            || of_trait(&self.name).is_some_and(|n| n == name)
        {
            return true;
        }
        let here = ["crate", "self", "super", ""];
        let parts = name.split("::").filter(|part| !here.contains(part));
        let parts: Vec<&str> = parts.collect();
        let path = self.path();
        !parts.is_empty()
            && path.len() >= parts.len()
            && path[path.len() - parts.len()..].iter().eq(&parts)
    }
}

impl CallMap {
    /// The version, what the map covers and whether the caller works on the same code.
    fn header(&self, spec: &str, base: &str) -> String {
        let (commit, tree) = (&self.commit, &self.tree);
        let missing = if self.has_passed() {
            "Calls from plugins and in derived code can be missing. A function passed on as a value \
             is listed where that happens, not where it is called later."
        } else {
            "Calls from plugins, in derived code and through function pointers can be missing. This \
             older map does not have the places that pass a function on as a value, so search the \
             source for its name too."
        };
        let mut out = format!(
            "pumpkin {spec} @ {commit} · committed {} · calls sha256:{:.16}\n\
             Covers the {} crates of the server as compiled, without tests. {missing} `holds` names \
             what the function itself has locked, not what its callers have.\n",
            self.commit_date,
            self.sha256,
            self.crates.len()
        );
        let print = format!("`git rev-parse HEAD:crates` prints {tree}");
        let same = base.len() >= 7 && (commit.starts_with(base) || tree.starts_with(base));
        let _ = if same {
            writeln!(out, "Your base has the same code in `crates`.")
        } else if base.is_empty() {
            writeln!(
                out,
                "Your version was not compared: give `base`. It is the same code if {print}."
            )
        } else {
            writeln!(
                out,
                "MISMATCH: your base {base:.12} is another commit. If {print}, the code is the \
                 same. If not, calls and lines can differ: check each one in your files."
            )
        };
        out
    }

    fn has_passed(&self) -> bool {
        self.schema != WITHOUT_PASSED
    }

    fn find(&self, query: &str) -> Found {
        let query = query.trim().trim_matches('`').trim();
        let file = query.match_indices(".rs").find_map(|(at, end)| {
            let (file, rest) = query.split_at(at + end.len());
            (rest.is_empty() || rest.starts_with(':')).then_some((file, rest))
        });
        let Some((file, rest)) = file else {
            return self.function(query, None);
        };
        let file = file
            .find("crates/")
            .map_or_else(|| file.trim_start_matches(['.', '/']), |at| &file[at..]);
        if let Some((name, _)) = file.strip_prefix("crates/").and_then(|f| f.split_once('/'))
            && !self.crates.iter().any(|of| of == name)
        {
            return Found::Nothing(format!(
                "it does not cover crates/{name}, only {}.",
                self.crates.join(", ")
            ));
        }
        let end = format!("/{file}");
        let files = self
            .files
            .iter()
            .filter(|f| *f == file || f.ends_with(&end));
        let files: Vec<&String> = files.collect();
        let file = match files[..] {
            [] => return Found::Nothing(format!("this commit has no file {file}.")),
            [file] => file,
            _ => {
                let names = files.iter().map(|f| (*f).clone());
                return Found::Choice(format!("several files fit: {}", choices(names)));
            }
        };
        if !self.definitions.iter().any(|d| d.file == *file) {
            return Found::Nothing(format!(
                "{file} exists, but it has no compiled function here, only types, macros, \
                 tests or code that is left out of the build."
            ));
        }
        let rest = rest.trim_start_matches(':').trim();
        if rest.is_empty() {
            return Found::File(file.clone());
        }
        let digits = rest.trim_start_matches('L');
        let digits = digits.split(|c: char| !c.is_ascii_digit()).next();
        digits.and_then(|digits| digits.parse().ok()).map_or_else(
            || self.function(rest, Some(file)),
            |line| self.at(file, line),
        )
    }

    /// The innermost function at a line, several if a macro writes them there.
    fn at(&self, file: &str, line: u32) -> Found {
        let around = (0..)
            .zip(&self.definitions)
            .filter(|(_, d)| d.file == file && (d.line..=d.end).contains(&line));
        let around: Vec<(u32, &Definition)> = around.collect();
        let first = around.iter().map(|(_, d)| d.line).max();
        let inner = around.iter().filter(|(_, d)| Some(d.line) == first);
        let numbers: Vec<u32> = inner.map(|(number, _)| *number).collect();
        match numbers.len() {
            0 => Found::Nothing(format!("there is no compiled function at {file}:{line}.")),
            1..=TOGETHER => Found::Functions(numbers),
            count => {
                let names = numbers.iter().map(|number| {
                    let definition = &self.definitions[*number as usize];
                    format!("`{}`", short(&definition.name))
                });
                Found::Choice(format!(
                    "a macro writes {count} functions at {file}:{line}. Ask for one by its name: {}",
                    choices(names)
                ))
            }
        }
    }

    fn function(&self, name: &str, file: Option<&str>) -> Found {
        let name = bare(called(name));
        // A path can start with the crate.
        let start = name.split_once("::").and_then(|(first, rest)| {
            let of = self
                .crates
                .iter()
                .find(|of| of.replace('-', "_") == first)?;
            Some((format!("crates/{of}/"), rest.to_string()))
        });
        let (home, name) = start.unwrap_or((String::new(), name));
        let last = name.rsplit("::").next().unwrap_or(&name);
        let near = (0..).zip(&self.definitions).filter(|(_, d)| {
            d.name.rsplit("::").next() == Some(last)
                && d.file.starts_with(&home)
                && file.is_none_or(|file| d.file == file)
        });
        let near: Vec<(u32, &Definition)> = near.collect();
        let list = |of: &[(u32, &Definition)]| {
            choices(
                of.iter()
                    .map(|(_, d)| format!("{} `{}`", d.place(), short(&d.name))),
            )
        };
        let fits: Vec<_> = near.iter().copied().filter(|(_, d)| d.is(&name)).collect();
        let place = file.map(|f| format!(" in {f}")).unwrap_or_default();
        if fits.len() > TOGETHER {
            return Found::Choice(format!(
                "`{name}` fits {} functions{place}. Ask for one as file.rs:line: {}",
                fits.len(),
                list(&fits)
            ));
        }
        if !fits.is_empty() {
            return Found::Functions(fits.iter().map(|(number, _)| *number).collect());
        }
        let is_type = |d: &&Definition| {
            let path = d.path();
            path.len() > 1 && path[path.len() - 2] == name
        };
        let members = self.definitions.iter().filter(is_type);
        let members: Vec<String> = members.map(|d| format!("`{}`", short(&d.name))).collect();
        if file.is_none() && !members.is_empty() {
            return Found::Choice(format!(
                "`{name}` is a type or a module. Ask for one of its {}: {}",
                plural(members.len(), "function"),
                choices(members.into_iter())
            ));
        }
        let mut why = format!(
            "no compiled function `{name}`{place}. It can be new, made by a macro, a test, or no part \
             of the server, so search the source."
        );
        if !near.is_empty() {
            let _ = write!(why, " Others with that last name: {}", list(&near));
        }
        Found::Nothing(why)
    }

    fn calls<'a>(&self, numbers: impl Iterator<Item = &'a u32>) -> Vec<&Site> {
        numbers.map(|site| &self.sites[*site as usize]).collect()
    }

    /// The calls to or from a function: certain ones first, then those from other files.
    fn list(&self, number: u32, direction: &str, from: usize, count: usize, code: bool) -> String {
        let callers = direction == "callers";
        let definition = &self.definitions[number as usize];
        let calls = if callers {
            &self.callers
        } else {
            &self.callees
        };
        let mut calls = self.calls(calls[number as usize].iter());
        let near = |s: &Site| callers && s.file == definition.file;
        calls.sort_by_key(|s| (!s.certain, near(s), &s.file, s.line));
        let certain = calls.iter().filter(|s| s.certain).count();
        let (title, what) = if callers {
            ("Called from", "it")
        } else {
            ("Calls in", "a function")
        };
        let passes = if self.has_passed() {
            passes(&calls, what)
        } else {
            format!(", without those that only pass {what} on")
        };
        let mut out = format!(
            "\n{title} {}: {certain} certain, {} possible{passes}\n",
            plural(calls.len(), "place"),
            calls.len() - certain
        );
        for site in calls.iter().skip(from).take(count) {
            let place = format!("{}:{}", site.file, site.line);
            let _ = if callers {
                let caller = &self.definitions[site.from as usize];
                write!(out, "- {place} in `{}`", short(&caller.name))
            } else {
                let to = &self.definitions[site.to[0] as usize];
                match site.to.len() {
                    1 => write!(
                        out,
                        "- line {}: `{}` {}",
                        site.line,
                        short(&to.name),
                        to.place()
                    ),
                    n => {
                        let name = to.name.rsplit("::").next().unwrap_or("");
                        write!(out, "- line {}: one of {n} functions `{name}`", site.line)
                    }
                }
            };
            if !site.certain {
                out.push_str(" · possible, through a trait or a type parameter");
            }
            if site.passed {
                out.push_str(" · passed on as a value, not called here");
            }
            if site.task {
                out.push_str(" · in a task of its own");
            }
            let list = |locks: &BTreeSet<String>| {
                let locks: Vec<&str> = locks.iter().map(String::as_str).collect();
                locks.join(", ")
            };
            if !site.locks.is_empty() {
                let _ = write!(out, " · holds {}", list(&site.locks));
            }
            if !site.around.is_empty() {
                let around = list(&site.around);
                let _ = write!(out, " · in a closure passed on while holding {around}");
            }
            if code && !site.code.is_empty() {
                let _ = write!(out, "\n  `{}`", site.code);
            }
            out.push('\n');
        }
        let how = format!("direction `{direction}`, ");
        out.push_str(&below(calls.len(), from, count, &how));
        let unresolved = &definition.unresolved;
        if !callers && !unresolved.is_empty() {
            let names = unresolved.iter().map(|(line, name)| match name.as_str() {
                "" => format!("line {line} a function pointer or a closure"),
                name => format!("line {line} `{name}`"),
            });
            let count = plural(unresolved.len(), "more call");
            let _ = writeln!(
                out,
                "{count} here could not be resolved: {}",
                choices(names)
            );
        }
        out
    }

    /// The functions of a file, and who uses them from outside of it.
    fn file(&self, file: &str, page: usize) -> String {
        let functions = (0..).zip(&self.definitions).filter(|(_, d)| d.file == file);
        let mut functions: Vec<(usize, &Definition)> = functions.collect();
        functions.sort_by_key(|(_, d)| d.line);
        let mut out = format!("\n{file}: {}\n", plural(functions.len(), "function"));
        let from = (page - 1).saturating_mul(PAGE);
        let (mut others, mut possible) = (None, false);
        for (number, definition) in functions.iter().skip(from).take(PAGE) {
            let calls = self.calls(self.callers[*number].iter());
            let certain = calls.iter().filter(|s| s.certain);
            let mut outside: BTreeMap<&str, u32> = BTreeMap::new();
            for site in certain.clone().filter(|s| s.file != file) {
                let first = outside.entry(&site.file).or_insert(site.line);
                *first = site.line.min(*first);
            }
            let certain = certain.count();
            let _ = write!(
                out,
                "- {} `{}`: {certain} certain, {} possible callers{}",
                definition.line,
                short(&definition.name),
                calls.len() - certain,
                passes(&calls, "it")
            );
            possible |= calls.iter().any(|s| !s.certain && s.file != file);
            if !outside.is_empty() {
                others = Some("the callers from other files".to_string());
                let places = outside.iter().map(|(file, line)| {
                    let file = file.rsplit("src/").next().unwrap_or(file);
                    format!("{file}:{line}")
                });
                let _ = write!(out, "; from other files: {}", choices(places));
            }
            let locks: BTreeSet<&String> = calls
                .iter()
                .flat_map(|s| s.locks.iter().chain(&s.around))
                .collect();
            if !locks.is_empty() {
                let locks = locks.into_iter().cloned();
                let _ = write!(out, "; callers hold {}", choices(locks));
            }
            out.push('\n');
        }
        out.push_str(&below(functions.len(), from, PAGE, ""));
        out.push_str(&reminder(others, possible));
        out
    }
}

/// The first of `names`, and how many more there are.
fn choices(names: impl ExactSizeIterator<Item = String>) -> String {
    let more = names.len().saturating_sub(CHOICES);
    let mut out = names.take(CHOICES).collect::<Vec<_>>().join(", ");
    if more > 0 {
        let _ = write!(out, " and {more} more");
    }
    out
}
