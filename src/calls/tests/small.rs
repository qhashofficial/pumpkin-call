//! Which function a call reaches and what is locked at it, in cores of one file.

use std::fmt::Write as _;
use std::fs;

use anyhow::{Context, Result};
use serde_json::json;

use super::super::{CallMap, SCHEMA, answer, link, mir};
use super::{FILE, MIR};

/// A function in MIR with the line its result stands in, its locals and its blocks. Each block has
/// the line of its call and goes on to the next one if it does not say where.
fn function(head: &str, line: u32, locals: &[&str], blocks: &[(u32, &str)]) -> String {
    let place = |line| format!("// scope 0 at {FILE}:{line}:1: {line}:999");
    let mut out = format!(
        "fn {head} {{\n    let mut _0: (); // return place in scope 0 at {FILE}:{line}:1: {line}:2\n"
    );
    for local in locals {
        let _ = writeln!(out, "    {local}");
    }
    for (number, (line, text)) in blocks.iter().enumerate() {
        let goes = text.contains(" -> [") || text.ends_with("return");
        let next = format!(" -> [return: bb{}, unwind continue]", number + 1);
        let next = if goes { "" } else { &next };
        let place = place(*line);
        let text = text.replace('\n', &format!("; {place}\n        "));
        let _ = writeln!(
            out,
            "\n    bb{number}: {{\n        {text}{next}; {place}\n    }}"
        );
    }
    out + "}\n\n"
}

/// The map of a core that is one file.
fn small(source: &str, functions: &[String]) -> Result<CallMap> {
    let root = tempfile::tempdir()?;
    let path = root.path().join(FILE);
    fs::create_dir_all(path.parent().context("a directory")?)?;
    fs::write(path, source)?;
    let functions = mir::read(functions.concat().as_bytes())?;
    let files = [FILE.to_string()];
    let (definitions, sites) = link::link(&functions, &link::Sources::new(root.path()), &files)?;
    let map = json!({
        "schema": SCHEMA, "commit": "0", "commit_date": "", "tree": "0",
        "definitions": definitions, "sites": sites, "files": files,
    });
    CallMap::parse(&serde_json::to_vec(&map)?)
}

/// Each call of a map: its line, what it can reach and what is locked.
fn calls(map: &CallMap) -> Vec<String> {
    let sites = map.sites.iter().map(|site| {
        let to = site.to.iter().map(|to| {
            let to = &map.definitions[*to as usize];
            format!("{}:{}", to.name, to.line)
        });
        let sign = if site.certain { "=" } else { "?" };
        let locks = site.locks.iter().map(|lock| format!(" [{lock}]"));
        let to = to.collect::<Vec<_>>().join(", ");
        let around = site.around.iter().map(|lock| format!(" ({lock})"));
        let locks: String = locks.chain(around).collect();
        format!("{} {sign} {to}{locks}", site.line)
    });
    sites.collect()
}

fn ask(map: &CallMap, query: &str, direction: &str) -> Result<String> {
    let args = [("query", query), ("direction", direction)];
    let args = args.map(|(key, value)| (key.to_string(), value.to_string()));
    answer(map, "master", &args.into(), false)
}

const LOCKS: &str = "\
fn hit() {}
fn late(items: MutexGuard<Items>) {
    hit();
    drop(items);
    hit();
}
fn ends() {
    let items = lock();
    hit();
    hit();
}
async fn waits() {
    let items = lock();
    hit();
    wait().await;
    hit();
}
fn other() {
    let cell = borrow();
    hit();
}
fn closures() {
    let items = lock();
    items.map(|| hit());
    spawn(|| hit());
}
";

#[test]
fn a_lock_is_shown_while_it_is_held() -> Result<()> {
    let guard = "std::sync::MutexGuard<'_, Items>";
    let future = "((*_9) as variant#3).0: std::sync::MutexGuard<'_, Items>";
    let map = small(
        LOCKS,
        &[
            function("hit() -> ()", 1, &[], &[(1, "return")]),
            // An argument is held from the start, until it is moved.
            function(
                &format!("late(_1: {guard}) -> ()"),
                2,
                &[],
                &[
                    (3, "_2 = hit()"),
                    (4, "_3 = std::mem::drop::<Guard>(move _1)"),
                    (5, "_4 = hit()"),
                    (6, "return"),
                ],
            ),
            // A guard whose type has nothing to drop only ends with its place.
            function(
                "ends() -> ()",
                7,
                &[&format!("let _1: {guard};")],
                &[
                    (8, "_1 = std::sync::Mutex::<Items>::lock(copy _2)"),
                    (9, "_3 = hit()"),
                    (10, "StorageDead(_1)\n_4 = hit()"),
                    (11, "return"),
                ],
            ),
            // In an async block it is in the state that is kept over an `.await`.
            function(
                "waits::{closure#0}(_1: Pin<&mut {async fn body of waits()}>) -> Poll<()>",
                12,
                &[],
                &[
                    (12, "switchInt(move _8) -> [0: bb1, 3: bb4, otherwise: bb6]"),
                    (13, &format!("({future}) = lock()")),
                    (14, "_3 = hit()"),
                    (15, "discriminant((*_9)) = 3\nreturn"),
                    (16, "_4 = hit()"),
                    (17, &format!("drop(({future})) -> [return: bb6]")),
                    (17, "return"),
                ],
            ),
            function(
                "waits() -> {async fn body of waits()}",
                12,
                &[],
                &[(12, "return")],
            ),
            // These keep nothing locked for others.
            function(
                "other() -> ()",
                18,
                &[
                    "let _1: std::cell::RefMut<'_, Items>;",
                    "let _2: std::collections::hash_map::Entry<'_, u32, Items>;",
                    "let _3: dashmap::mapref::one::Ref<'_, u32, [Item; 9]>;",
                ],
                &[
                    (19, "_1 = borrow()"),
                    (19, "_2 = entry()"),
                    (20, "_4 = hit()"),
                    (20, "_3 = get()"),
                    (20, "_5 = hit()"),
                    (21, "return"),
                ],
            ),
        ],
    )?;
    let expected = [
        "9 = hit:1 [mutex of Items]",
        "10 = hit:1",
        "3 = hit:1 [mutex of Items]",
        "5 = hit:1",
        "20 = hit:1 [map entry of u32]",
        "14 = hit:1 [mutex of Items]",
        "16 = hit:1 [mutex of Items]",
    ];
    assert_eq!(calls(&map), expected);
    Ok(())
}

#[test]
fn a_closure_has_the_lock_around_it_if_it_is_no_task() -> Result<()> {
    let guard = "std::sync::MutexGuard<'_, Items>";
    let map = small(
        LOCKS,
        &[
            function("hit() -> ()", 1, &[], &[(1, "return")]),
            function(
                "closures() -> ()",
                22,
                &[&format!("let _1: {guard};")],
                &[
                    (23, "_1 = std::sync::Mutex::<Items>::lock(copy _2)"),
                    (
                        24,
                        &format!("_3 = map::<{{closure@{FILE}:24:15: 24:17}}>(move _4)"),
                    ),
                    (
                        25,
                        &format!("_5 = spawn::<{{closure@{FILE}:25:11: 25:13}}>(move _6)"),
                    ),
                    (26, "drop(_1) -> [return: bb4]"),
                    (26, "return"),
                ],
            ),
            function(
                &format!("closures::{{closure#0}}(_1: {{closure@{FILE}:24:15: 24:17}}) -> ()"),
                24,
                &[],
                &[(24, "_2 = hit()"), (24, "return")],
            ),
            function(
                &format!("closures::{{closure#1}}(_1: {{closure@{FILE}:25:11: 25:13}}) -> ()"),
                25,
                &[],
                &[(25, "_2 = hit()"), (25, "return")],
            ),
        ],
    )?;
    let expected = ["24 = hit:1 (mutex of Items)", "25 = hit:1"];
    assert_eq!(calls(&map), expected);
    Ok(())
}

const TRAITS: &str = "\
trait Base {
    fn world(&self) {}
    fn name(&self) {}
}
impl<T: Mob> Base for T {
    fn world(&self) { self.name(); }
}
impl Base for Cow {
    fn world(&self) {}
}
struct Cow;
struct Pig;
fn known(cow: &Cow, pig: &Pig) {
    cow.world();
    cow.name();
    pig.world();
}
fn open(any: &impl Base, other: &dyn Base) {
    any.world();
    other.world();
}
impl From<Cow> for Box<Pig> {
    fn from(cow: Cow) -> Self {}
}
impl From<Cow> for Pig {
    fn from(cow: Cow) -> Self {}
}
fn made(cow: Cow, text: &str) {
    Box::from(text);
    cow.into();
}
";

/// The `impl` of `TRAITS` at `line`.
fn at(line: u32) -> String {
    format!("<impl at {FILE}:{line}:1: {line}:9>")
}

#[test]
fn a_call_through_a_trait_is_certain_only_for_a_known_type() -> Result<()> {
    let own = |head: &str, line| function(head, line, &[], &[(line, "return")]);
    let (all, cow) = (at(5), at(8));
    let map = small(
        TRAITS,
        &[
            own("Base::world(_1: &Self) -> ()", 2),
            own("Base::name(_1: &Self) -> ()", 3),
            function(
                &format!("{all}::world(_1: &T) -> ()"),
                6,
                &["debug self => _1;"],
                &[(6, "_2 = <T as Base>::name(copy _1)"), (6, "return")],
            ),
            own(&format!("{cow}::world(_1: &Cow) -> ()"), 9),
            function(
                "known(_1: &Cow, _2: &Pig) -> ()",
                13,
                &[],
                &[
                    (14, "_3 = <Cow as Base>::world(copy _1)"),
                    (15, "_4 = <Cow as Base>::name(copy _1)"),
                    (16, "_5 = <Pig as Base>::world(copy _2)"),
                    (17, "return"),
                ],
            ),
            function(
                "open(_1: &impl Base, _2: &dyn Base) -> ()",
                18,
                &[],
                &[
                    (19, "_3 = <impl Base as Base>::world(copy _1)"),
                    (20, "_4 = <dyn Base as Base>::world(copy _2)"),
                    (21, "return"),
                ],
            ),
            own(&format!("{}::from(_1: Cow) -> Box<Pig>", at(22)), 23),
            own(&format!("{}::from(_1: Cow) -> Pig", at(25)), 26),
            function(
                "made(_1: Cow, _2: &str) -> ()",
                28,
                &[],
                &[
                    (29, "_3 = <Box<str> as From<&str>>::from(copy _2)"),
                    (30, "_4 = <Cow as Into<Pig>>::into(move _1)"),
                    (31, "return"),
                ],
            ),
        ],
    )?;
    let every = "<Cow as Base>::world:9, <T as Base>::world:6, Base::world:2";
    let expected = [
        "6 = Base::name:3".to_string(),
        "14 = <Cow as Base>::world:9".to_string(),
        "15 = Base::name:3".to_string(),
        "16 = <T as Base>::world:6".to_string(),
        "30 = <Pig as From>::from:26".to_string(),
        format!("19 ? {every}"),
        format!("20 ? {every}"),
    ];
    assert_eq!(calls(&map), expected);
    for (query, says) in [
        ("Pig::from", "this caller."),
        (
            "Cow::world",
            "this caller, and the possible ones that apply.",
        ),
        ("world", "these callers, and the possible ones that apply."),
    ] {
        let answer = ask(&map, query, "callers")?;
        let line = format!("\n\nAfter you edit, check your git diff against {says}\n");
        assert!(answer.ends_with(&line), "{query}: {answer}");
    }
    Ok(())
}

const NAMES: &str = "\
use other::{Player as Tester, Real};
type Short = Real;
impl Trait for Tester {
    fn act(&self) {}
}
impl Short {
    fn new() {}
}
macro_rules! both {
    ($name:ident) => {
        impl Trait for $name { fn act(&self) {} fn a(&self) {} fn b(&self) {} fn c(&self) {} }
    };
}
struct One;
struct Two;
#[derive(Event)]
struct Made;
trait Event {}
#[async_trait]
impl Trait for Made {
    async fn act(
        &self,
    ) -> bool {
        true
    }
}
fn uses(
    made: &Made,
    f: impl Fn(),
) {
    made.
        name(One);
    f();
    Player.act();
    One.act();
    ai::make();
    Real::new();
}
";

#[test]
fn a_call_goes_to_the_one_with_its_name() -> Result<()> {
    let own = |head: &str, line| function(head, line, &[], &[(line, "return")]);
    let of_self = |head: &str, line| {
        let locals = &["debug self => _1;"];
        function(head, line, locals, &[(line, "return")])
    };
    let uses = function(
        "uses(_1: &Made, _2: impl Fn()) -> ()",
        30,
        &[],
        &[
            (31, "_3 = <Made as Event>::name(copy _1)"),
            (33, "_4 = <impl Fn() as Fn<()>>::call(copy _2)"),
            (34, "_5 = <Player as Trait>::act(copy _6)"),
            (35, "_7 = <One as Trait>::act(copy _8)"),
            (36, "_9 = pig::ai::make()"),
            (37, "_9 = Real::new()"),
            (38, "return"),
        ],
    );
    let mut functions = vec![
        own(&format!("{}::act(_1: &Player) -> ()", at(3)), 4),
        own(&format!("{}::new() -> ()", at(6)), 7),
        own(
            &format!("{}::act(_1: &Made) -> Pin<Box<dyn Future>>", at(20)),
            20,
        ),
        own("cow::ai::make() -> ()", 26),
        own("pig::ai::make() -> ()", 26),
        // The first call goes over two lines.
        uses.replace(":31:1: 31:", ":31:1: 32:"),
    ];
    let macros = format!("<impl at {FILE}:11:9: 11:31>");
    for (module, of) in [("one", "One"), ("two", "Two")] {
        for name in ["act", "a"] {
            let head = format!("{module}::{macros}::{name}(_1: &{of}) -> ()");
            functions.push(of_self(&head, 11));
        }
    }
    let map = small(NAMES, &functions)?;
    let expected = [
        "34 = <Tester as Trait>::act:4",
        "35 = <One as Trait>::act:11",
        "36 = pig::ai::make:26",
        "37 = Short::new:7",
    ];
    assert_eq!(calls(&map), expected);

    let file = FILE;
    for (query, says) in [
        ("Made::act", format!("`Made::act`  {file}:21-25\n")),
        (
            "uses",
            "\n2 more calls here could not be resolved: line 32 `name`, line 33 a function pointer or a closure\n".to_string(),
        ),
        (
            "bucket.rs:11",
            format!("WHICH ONE: a macro writes 4 functions at {file}:11. Ask for one by its name: `One::a`, `One::act`, `Two::a`, `Two::act`\n"),
        ),
    ] {
        let answer = ask(&map, query, "callees")?;
        assert!(answer.contains(&says), "{query}: {answer}");
    }
    Ok(())
}

#[test]
fn a_part_of_a_map_is_no_map() -> Result<()> {
    let whole = MIR.trim_end();
    assert!(mir::read(whole.as_bytes()).is_ok());
    let cut = whole.rsplit_once('\n').context("lines")?.0;
    let error = mir::read(cut.as_bytes()).err().context("an error")?;
    let says = "the MIR ends inside of a function, so a part of it is missing";
    assert_eq!(error.to_string(), says);

    let map = |to: &[u32]| {
        let definition = json!({"name": "a", "file": FILE, "line": 1, "end": 1});
        let site = json!({
            "from": 0, "file": FILE, "line": 1, "to": to, "certain": true, "code": "",
            "locks": [], "task": false,
        });
        let map = json!({
            "schema": SCHEMA, "commit": "0", "commit_date": "", "tree": "0",
            "definitions": [definition], "sites": [site], "files": [],
        });
        CallMap::parse(map.to_string().as_bytes())
    };
    assert!(map(&[0]).is_ok());
    let error = map(&[]).err().context("an error")?;
    assert_eq!(error.to_string(), "it has a call without a function");
    Ok(())
}
