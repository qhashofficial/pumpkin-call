//! Calls from one crate to another.

use std::fmt::Write as _;
use std::fs;

use anyhow::{Context, Result};
use serde_json::json;

use super::super::crates::Crates;
use super::super::{CallMap, SCHEMA, link, mir, source};

const LOCK: &str = r#"
[[package]]
name = "pumpkin-core"
version = "1.0.0"
dependencies = [
 "pumpkin-util",
 "serde 1.0.0",
]

[[package]]
name = "pumpkin-host"
version = "1.0.0"
dependencies = [
 "pumpkin-core",
]

[[package]]
name = "pumpkin-util"
version = "1.0.0"

[[package]]
name = "serde"
version = "1.0.0"
"#;

const UTIL: &str = "\
pub struct Text;
impl Text { pub fn new() {} }
impl<T, D> Slot<T, D> { pub fn open() {} }
pub struct Slot<T, D = Home<T>>(T, D);
pub trait Named { fn name(&self); }
pub fn uses() {
    Heap::new();
    Named::name(it);
}
pub mod text { pub fn make() {} }
pub trait Keyed<S = Text> { fn key(&self); }
pub trait Codec<T> { fn write(&self); }
";

const CORE: &str = "\
pub use pumpkin_util::{Text, Slot as Place};
pub struct Heap;
impl Heap { pub fn new() {} }
pub struct Cow;
impl Named for Cow { fn name(&self) {} }
mod serde { pub fn make() {} }
pub fn uses() { serde::make(); }
";

const HOST: &str = "\
struct Cow;
trait Named { fn name(&self); }
impl Named for Cow { fn name(&self) {} }
impl Named for Slot<Cow, Home<Cow>> { fn name(&self) {} }
fn uses() {
    Text::new();
    Heap::new();
    Cow.name();
    cow.name();
    slot.name();
    serde::make();
    make();
    pumpkin_core::text::make();
    Place::open();
}
const MADE: &[u8] = &[
    make(),
];
struct Key;
impl<S> Keyed<S> for Key { fn key(&self) {} }
impl Codec<Self> for Key { fn write(&self) {} } impl Keyed<Cow> for Key { fn key(&self) {} }
fn more() {
    Key.key();
    Key.write();
    pumpkin_util::uses();
    Slot::open(cow);
    const { Heap::new() };
}
";

/// A function without arguments, its line and what it calls in which line.
type Short<'a> = (&'a str, u32, &'a [(u32, &'a str)]);

fn crate_of(name: &str, functions: &[Short]) -> Result<Vec<mir::Function>> {
    let file = format!("crates/{}/src/lib.rs", name.replace('_', "-"));
    let mut text = String::new();
    for (head, line, calls) in functions {
        let at = |line: &u32| format!("scope 0 at {file}:{line}:1: {line}:99");
        let head = head.replace('$', &file);
        let start = if head.contains(": ") && !head.contains(">::") {
            format!("{head} =")
        } else {
            format!("fn {head}() -> ()")
        };
        let _ = write!(
            text,
            "{start} {{\n    let mut _0: (); // return place in {}\n",
            at(line)
        );
        for (number, (line, call)) in calls.iter().enumerate() {
            let next = format!("-> [return: bb{}, unwind continue];", number + 1);
            let _ = write!(
                text,
                "\n    bb{number}: {{\n        _1 = {call}() {next} // {}\n    }}\n",
                at(line)
            );
        }
        text += "}\n\n";
    }
    mir::read(name, text.as_bytes())
}

/// Each call of the three crates: its place and what it can reach.
fn calls(functions: &[mir::Function]) -> Result<Vec<String>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("Cargo.lock"), LOCK)?;
    let mut files = Vec::new();
    for (name, text) in [("core", CORE), ("host", HOST), ("util", UTIL)] {
        let file = format!("crates/pumpkin-{name}/src/lib.rs");
        let path = root.path().join(&file);
        fs::create_dir_all(path.parent().context("a directory")?)?;
        fs::write(path, text)?;
        files.push(file);
    }
    let (definitions, sites) = link::link(functions, &source::Sources::new(root.path()), &files)?;
    let map = json!({
        "schema": SCHEMA, "commit": "0", "commit_date": "", "tree": "0",
        "crates": ["pumpkin-core", "pumpkin-host", "pumpkin-util"],
        "definitions": definitions, "sites": sites, "files": files,
    });
    let map = CallMap::parse(&serde_json::to_vec(&map)?)?;

    let place = |file: &str, line| {
        let name = file.trim_start_matches("crates/pumpkin-");
        format!("{}:{line}", name.trim_end_matches("/src/lib.rs"))
    };
    let calls = map.sites.iter().map(|site| {
        let to = site.to.iter().map(|to| &map.definitions[*to as usize]);
        let to: Vec<_> = to.map(|to| place(&to.file, to.line)).collect();
        let sign = if site.certain { "=" } else { "?" };
        format!("{} {sign} {}", place(&site.file, site.line), to.join(" "))
    });
    let mut calls: Vec<String> = calls.collect();
    calls.sort();
    Ok(calls)
}

#[test]
fn a_call_goes_to_the_crate_that_it_names() -> Result<()> {
    let functions = [
        crate_of(
            "pumpkin_core",
            &[
                ("<impl at $:3:1: 3:10>::new", 3, &[]),
                ("<impl at $:5:1: 5:19>::name", 5, &[]),
                ("serde::make", 6, &[]),
                // A module with the name of a crate.
                ("uses", 7, &[(7, "serde::make")]),
            ],
        )?,
        crate_of(
            "pumpkin_host",
            &[
                ("<impl at $:3:1: 3:19>::name", 3, &[]),
                ("<impl at $:4:1: 4:36>::name", 4, &[]),
                (
                    "uses",
                    5,
                    &[
                        // The core only passes it on.
                        (6, "pumpkin_core::Text::new"),
                        // The MIR leaves out the path of a name that is the only one.
                        (7, "Heap::new"),
                        // Both crates have a trait and a type with these names.
                        (8, "<Cow as Named>::name"),
                        (9, "<pumpkin_core::Cow as pumpkin_util::Named>::name"),
                        // And the arguments of a type that are the default ones.
                        (10, "<Slot<Cow> as Named>::name"),
                        (11, "serde::make"),
                        // Two have it, and the MIR does not say which one this is.
                        (12, "make"),
                        (13, "pumpkin_core::text::make"),
                        // The core gives it another name.
                        (14, "Place::open"),
                    ],
                ),
                ("const MADE: &[u8]", 16, &[]),
                // The compiler takes this out of the constant.
                ("const MADE::promoted[0]: &[u8; 1]", 16, &[(17, "make")]),
                ("<impl at $:20:1: 20:25>::key", 20, &[]),
                ("<impl at $:21:1: 21:25>::write", 21, &[]),
                ("<impl at $:21:49: 21:72>::key", 21, &[]),
                (
                    "more",
                    22,
                    &[
                        // All arguments of the trait are the default ones.
                        (23, "<Key as Keyed>::key"),
                        (24, "<Key as Codec<Key>>::write"),
                        // In no module, and the core has one with this name too.
                        (25, "pumpkin_util::uses"),
                        // The `impl` is an argument of the type.
                        (26, "Slot::<impl Named + '_>::open"),
                    ],
                ),
                ("more::{constant#0}: ()", 27, &[(27, "Heap::new")]),
            ],
        )?,
        crate_of(
            "pumpkin_util",
            &[
                ("<impl at $:2:1: 2:10>::new", 2, &[]),
                ("<impl at $:3:1: 3:22>::open", 3, &[]),
                (
                    "uses",
                    6,
                    &[
                        // The core has one too, but this crate does not know it.
                        (7, "Heap::new"),
                        (8, "<T as Named>::name"),
                    ],
                ),
                ("text::make", 10, &[]),
            ],
        )?,
    ];
    let functions: Vec<_> = functions.into_iter().flatten().collect();
    let calls = calls(&functions)?;
    let expected = [
        "core:7 = core:6",
        "host:10 = host:4",
        "host:12 ? core:6 util:10",
        "host:13 = util:10",
        "host:14 = util:3",
        "host:17 ? core:6 util:10",
        "host:23 = host:20",
        "host:24 = host:21",
        "host:25 = util:6",
        "host:26 = util:3",
        "host:27 = core:3",
        "host:6 = util:2",
        "host:7 = core:3",
        "host:8 = host:3",
        "host:9 = core:5",
        "util:8 ? core:5",
    ];
    assert_eq!(calls, expected);
    Ok(())
}

#[test]
fn a_directory_can_have_both_signs_in_its_name() -> Result<()> {
    let root = tempfile::tempdir()?;
    let file = "crates/pumpkin-host-v0_1/src/lib.rs".to_string();
    let path = root.path().join(&file);
    fs::create_dir_all(path.parent().context("a directory")?)?;
    fs::write(path, HOST)?;
    let functions = crate_of("pumpkin_host_v0_1", &[("uses", 5, &[])])?;
    let sources = source::Sources::new(root.path());
    let crates = Crates::new(&functions, &sources, &[file])?;
    assert!(crates.all[0].declared.types.contains("Cow"));
    Ok(())
}
