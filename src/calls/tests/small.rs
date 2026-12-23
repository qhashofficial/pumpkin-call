//! Which function a call reaches and what is locked at it, in cores of one file.

use std::fmt::Write as _;
use std::fs;

use anyhow::{Context, Result};
use serde_json::json;

use super::super::{CallMap, SCHEMA, answer, link, mir, source};
use super::{FILE, MIR};

const CRATE: &str = "pumpkin_core";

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
        let goes = [" -> [", " -> unwind "].iter().any(|to| text.contains(to));
        let goes = goes || text.ends_with("return");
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
    let functions = mir::read(CRATE, functions.concat().as_bytes())?;
    let files = [FILE.to_string()];
    let (definitions, sites) = link::link(&functions, &source::Sources::new(root.path()), &files)?;
    let map = json!({
        "schema": SCHEMA, "commit": "0", "commit_date": "", "tree": "0", "crates": ["pumpkin-core"],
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
        let passed = if site.passed { " passed" } else { "" };
        format!("{} {sign} {to}{locks}{passed}", site.line)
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
    ai::make(\") -> (\", '(', Real::new);
}
fn more() { native::Real::new(); }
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
            (
                38,
                r#"_9 = pig::ai::make::<fn() {pig::<impl Real>::new}>(const ") -> (", const '(')"#,
            ),
            (39, "return"),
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
        // A macro wrote another type with this name.
        own(
            &format!("native::<impl at {FILE}:16:10: 16:15>::new() -> ()"),
            16,
        ),
        function(
            "more() -> ()",
            40,
            &[],
            &[(40, "_1 = bucket::native::Real::new()"), (40, "return")],
        ),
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
        "38 = pig::ai::make:26",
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
            "more",
            "could not be resolved: line 40 `new`\n".to_string(),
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

const ALIKE: &str = "\
macro_rules! make { ($t:ident) => { impl $t { fn go() {} } }; }
make!(Gadget);
impl Gadget { fn go() {} }
impl<T: Loud> Speak for T { fn speak(&self) {} }
impl Speak for Dog { fn speak(&self) {} }
struct Dog;
struct Dog;
impl Iterator for It { fn next(&mut self) {} fn count(self) {} }
impl Iterator for It { fn next(&mut self) {} }
impl Run for Holder {
    fn run() { fn helper() {} }
}
impl Add<Self> for Weight { fn add(self) {} }
impl PartialEq for Weight { fn eq(&self) {} }
fn uses() {
    made::Gadget::go();
    dog.speak();
    it.count();
    helper();
    weight + weight;
    weight == weight;
    weight != weight;
    std::time::Instant::now();
    it.last();
}
struct Instant;
impl Instant { fn now() {} }
";

#[test]
fn what_only_looks_like_the_one_is_not_certain() -> Result<()> {
    let own =
        |head: &str, line| function(&format!("{head}() -> ()"), line, &[], &[(line, "return")]);
    let calls_of = [
        (17, "made::Gadget::go"),
        (18, "<two::Dog as Speak>::speak"),
        (19, "<g2::It as std::iter::Iterator>::count"),
        (20, "<Holder as Run>::run::helper"),
        // The type itself is the default argument.
        (21, "<Weight as std::ops::Add>::add"),
        // The standard library compares what the references are of, and has `ne`.
        (22, "<&&mut Weight as std::cmp::PartialEq>::eq"),
        (23, "<Weight as std::cmp::PartialEq>::ne"),
        (24, "std::time::Instant::now"),
        (25, "<g2::It as std::iter::Iterator>::last"),
    ];
    let calls_of = calls_of.map(|(line, name)| (line, format!("_1 = {name}()")));
    let mut blocks: Vec<_> = calls_of.iter().map(|(at, c)| (*at, c.as_str())).collect();
    blocks.push((26, "return"));
    let map = small(
        ALIKE,
        &[
            own(&format!("made::<impl at {FILE}:1:37: 1:44>::go"), 1),
            own(&format!("plain::{}::go", at(3)), 3),
            own(&format!("{}::speak", at(4)), 4),
            own(&format!("one::{}::speak", at(5)), 5),
            own(&format!("g1::{}::next", at(8)), 8),
            own(&format!("g1::{}::count", at(8)), 8),
            own(&format!("g2::{}::next", at(9)), 9),
            own(&format!("{}::run", at(10)), 11),
            own(&format!("{}::run::helper", at(10)), 11),
            own(&format!("{}::add", at(13)), 13),
            own(&format!("{}::eq", at(14)), 14),
            function("uses() -> ()", 16, &[], &blocks),
            own(&format!("clock::{}::now", at(28)), 28),
        ],
    )?;
    let expected = [
        "17 ? $t::go:1, Gadget::go:3",
        "18 ? <Dog as Speak>::speak:5, <T as Speak>::speak:4",
        "19 ? <It as Iterator>::count:8",
        "20 = <Holder as Run>::run::helper:11",
        "21 = <Weight as Add>::add:13",
        "22 = <Weight as PartialEq>::eq:14",
        "23 = <Weight as PartialEq>::eq:14",
    ];
    let mut found = calls(&map);
    found.sort();
    assert_eq!(found, expected);
    let answer = ask(&map, "uses", "callees")?;
    let says = "\n1 more call here could not be resolved: line 25 `last`\n";
    assert!(answer.contains(says), "{answer}");
    Ok(())
}

const PASSED: &str = "\
fn ripe(crop: &Crop) -> bool {}
trait Grow { fn grow(&self) {} }
struct Seed(u32);
fn harvest(field: &Field) {
    field.first().is_some_and(ripe);
    let near = field.lock();
    near.iter().any(|row| row.all(ripe));
    field.each(Grow::grow);
    field.sizes().map(Seed);
    let check = ripe;
    ripe(run(ripe));
    rot(ripe);
}
static CHECKS: [fn(&Crop) -> bool; 1] = [ripe];
fn rot(check: fn(&Crop) -> bool) -> ! {}
const SIZE: () = assert!(true);
";

/// What the compiler writes below a statement that names the function `path` at these columns.
fn named(line: u32, columns: (u32, u32), path: &str) -> String {
    let (from, to) = columns;
    format!(
        "\n                // mir::ConstOperand\
         \n                // + span: {FILE}:{line}:{from}: {line}:{to}\
         \n                // + const_: Const {{ ty: for<'a> fn(&'a Crop) -> bool {{{path}}}, val: Value({path}) }}"
    )
}

/// The functions of `PASSED`.
fn passed() -> Vec<String> {
    let own = |head: &str, line| function(head, line, &[], &[(line, "return")]);
    // The comments stand below the line of the statement.
    let below = |text: String, line: &str, comments: &[String]| {
        let end = text.find(line).map_or(0, |at| at + line.len());
        let end = end + text[end..].find('\n').unwrap_or(0);
        format!("{}{}{}", &text[..end], comments.concat(), &text[end..])
    };
    let guard = "let _4: std::sync::MutexGuard<'_, Field>;";
    let mut harvest = function(
        "harvest(_1: &Field) -> ()",
        4,
        &[guard],
        &[
            (5, "_3 = is_some_and::<fn {ripe}>(move _2, ripe)"),
            (6, "_4 = lock()"),
            (8, "_5 = each::<Crop>(copy _1, <Crop as Grow>::grow)"),
            (9, "_6 = map::<u32>(copy _1, Seed)"),
            (10, "_7 = ripe as fn(&Crop) -> bool\n_8 = run(ripe)"),
            (11, "_9 = ripe(move _8)"),
            (12, "_10 = rot(ripe) -> unwind continue"),
        ],
    );
    for (line, comments) in [
        (
            "_3 = is",
            &[
                named(5, (19, 30), "is_some_and::<fn {ripe}>"),
                named(5, (31, 35), "ripe"),
            ][..],
        ),
        ("_4 = lock", &[named(6, (22, 26), "lock")]),
        (
            "_5 = each",
            &[
                named(8, (11, 15), "each::<Crop>"),
                named(8, (16, 26), "<Crop as Grow>::grow"),
            ],
        ),
        (
            "_6 = map",
            &[named(9, (19, 22), "map::<u32>"), named(9, (23, 27), "Seed")],
        ),
        ("_7 = ripe", &[named(10, (17, 21), "ripe")]),
        (
            "_8 = run",
            &[named(11, (10, 13), "run"), named(11, (14, 18), "ripe")],
        ),
        ("_9 = ripe", &[named(11, (5, 9), "ripe")]),
        (
            "_10 = rot",
            &[named(12, (5, 8), "rot"), named(12, (9, 13), "ripe")],
        ),
    ] {
        harvest = below(harvest, line, comments);
    }
    let closure = function(
        &format!("harvest::{{closure#0}}(_1: {{closure@{FILE}:7:21: 7:26}}) -> bool"),
        7,
        &[],
        &[(7, "_0 = all(move _2, ripe)"), (7, "return")],
    );
    let checks = function("CHECKS", 14, &[], &[(14, "_1 = [ripe]\nreturn")]);
    vec![
        own("ripe(_1: &Crop) -> bool", 1),
        own("Grow::grow(_1: &Self) -> ()", 2),
        own("Seed(_1: u32) -> Seed", 3),
        own("rot(_1: fn(&Crop) -> bool) -> !", 15),
        function(
            "SIZE",
            16,
            &[],
            &[(
                16,
                "_1 = core::panicking::panic(const \"\") -> unwind continue",
            )],
        )
        .replace("fn SIZE {", "const SIZE: () = {"),
        harvest,
        below(
            closure,
            "_0 = all",
            &[named(7, (31, 34), "all"), named(7, (35, 39), "ripe")],
        ),
        below(checks, "_1 = [ripe]", &[named(14, (42, 46), "ripe")])
            .replace("fn CHECKS {", "static CHECKS: [fn(&Crop) -> bool; 1] = {"),
    ]
}

#[test]
fn a_function_that_is_passed_on_is_listed_there() -> Result<()> {
    let map = small(PASSED, &passed())?;
    let expected = [
        "14 = ripe:1 passed",
        "5 = ripe:1 passed",
        "7 = ripe:1 passed",
        "8 ? Grow::grow:2 [mutex of Field] passed",
        "10 = ripe:1 [mutex of Field] passed",
        "11 = ripe:1 [mutex of Field]",
        "11 = ripe:1 [mutex of Field] passed",
        "12 = ripe:1 [mutex of Field] passed",
        "12 = rot:15 [mutex of Field]",
    ];
    assert_eq!(calls(&map), expected);
    // A check of the compiler is no function.
    assert!(map.definitions.iter().all(|d| d.name != "SIZE"));
    // Making a value of `Seed` is no call that could not be resolved.
    let answer = ask(&map, "harvest", "callees")?;
    assert!(!answer.contains("could not be resolved"), "{answer}");
    let passes = "- line 5: `ripe` crates/pumpkin-core/src/bucket.rs:1 · passed on as a value, not called here\n";
    assert!(answer.contains(passes), "{answer}");
    assert!(
        answer.contains(
            "\nCalls in 8 places: 7 certain, 1 possible, 6 of them only pass a function on\n"
        ),
        "{answer}"
    );

    let answer = ask(&map, "ripe", "callers")?;
    let says = "\nCalled from 7 places: 7 certain, 0 possible, 6 of them only pass it on\n";
    assert!(answer.contains(says), "{answer}");
    let answer = ask(&map, "bucket.rs", "")?;
    let says = "- 1 `ripe`: 7 certain, 0 possible callers, 6 of them only pass it on;";
    assert!(answer.contains(says), "{answer}");
    Ok(())
}

#[test]
fn odd_text_does_no_harm() -> Result<()> {
    // An `impl` that ends too early, and a call that goes on after the last line.
    let far = function("far() -> ()", 1, &[], &[(1, "_1 = far()"), (1, "return")]);
    let map = small(
        "fn far() {}\nimpl<\n",
        &[far.replace(": 1:999", ": 4294967295:999")],
    )?;
    assert_eq!(calls(&map), ["1 = far:1"]);
    Ok(())
}

#[test]
fn a_part_of_a_map_is_no_map() -> Result<()> {
    let whole = MIR.trim_end();
    for end in [
        "",
        "\nconst A: &str = const \"a\";",
        "\nalloc2 (fn: g)",
        "\nalloc1 (size: 0, align: 1) {}",
    ] {
        let text = format!("{whole}{end}\n");
        assert!(mir::read(CRATE, text.as_bytes()).is_ok(), "{end}");
    }
    let cut = whole.rsplit_once('\n').context("lines")?.0;
    for cut in [
        &format!("{cut}\n"),
        whole,
        &format!("{whole}\nfn a() -> () {{\n"),
    ] {
        let error = mir::read(CRATE, cut.as_bytes()).err().context("an error")?;
        let says = "the MIR ends inside of a function, so a part of it is missing";
        assert_eq!(error.to_string(), says);
    }

    let map = |to: &[u32]| {
        let definition = json!({"name": "a", "file": FILE, "line": 1, "end": 1});
        let site = json!({
            "from": 0, "file": FILE, "line": 1, "to": to, "certain": true, "code": "",
            "locks": [], "task": false,
        });
        let map = json!({
            "schema": SCHEMA, "commit": "0", "commit_date": "", "tree": "0", "crates": ["pumpkin-core"],
            "definitions": [definition], "sites": [site], "files": [],
        });
        CallMap::parse(map.to_string().as_bytes())
    };
    assert!(map(&[0]).is_ok());
    let error = map(&[]).err().context("an error")?;
    assert_eq!(error.to_string(), "it has a call without a function");
    Ok(())
}
