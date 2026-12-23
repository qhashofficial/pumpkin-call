//! A small core with its MIR, from the build of the map to the answer of the server.

mod crates;
mod small;

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::data::Index;
use crate::tests::Sandbox;

const FILE: &str = "crates/pumpkin-core/src/bucket.rs";
const SOURCE: &str = "\
pub fn fill(world: &World) -> bool {
    world.wet()
}
impl Player {
    pub fn use_bucket(&self) {
        let items = self.items.lock();
        fill(&self.world);
        drop(items);
    }
}
impl Fluid for Water {
    fn flow(&self) { fill(self.world); }
}
pub fn tick(fluid: &dyn Fluid) {
    fluid.flow();
    spawn(move || {
        fill(world);
    });
}
pub struct Nothing;
";
const OTHER: &str = "\
impl Dispenser {
    fn dispense(&self) { fill(self.world); }
    fn tick(&self) { let _ = vec![fill(self.world)]; }
}
static USES: [fn(&Player); 1] = [|player| {
    player.use_bucket()
}];
#[derive(Clone)]
struct Cup;
";
/// `$` is the file and `%` the other one.
const MIR: &str = r"// WARNING: This output format is intended for human consumers only
fn fill(_1: &World) -> bool {
    debug world => _1;                   // in scope 0 at $:1:13: 1:18
    let mut _0: bool;                    // return place in scope 0 at $:1:31: 1:35

    bb0: {
        _0 = World::wet(copy _1) -> [return: bb1, unwind continue]; // scope 0 at $:2:5: 2:16
    }

    bb1: {
        return;                          // scope 0 at $:3:2: 3:2
    }
}

fn bucket::<impl at $:4:1: 4:12>::use_bucket(_1: &Player) -> () {
    let mut _0: ();                      // return place in scope 0 at $:5:29: 5:29
    let _2: std::sync::MutexGuard<'_, Items>; // in scope 0 at $:6:13: 6:18

    bb0: {
        _2 = std::sync::Mutex::<Items>::lock(copy _3) -> [return: bb1, unwind continue]; // scope 0 at $:6:21: 6:38
    }

    bb1: {
        _4 = fill(copy _5) -> [return: bb2, unwind: bb4]; // scope 1 at $:7:9: 7:26
    }

    bb2: {
        _6 = std::mem::drop::<std::sync::MutexGuard<'_, Items>>(move _2) -> [return: bb3, unwind continue]; // scope 1 at $:8:9: 8:20
    }

    bb3: {
        return;                          // scope 0 at $:9:6: 9:6
    }

    bb4 (cleanup): {
        drop(_2) -> [return: bb5, unwind terminate(cleanup)]; // scope 0 at $:9:5: 9:6
    }
}

fn bucket::<impl at $:11:1: 11:21>::flow(_1: &Water) -> () {
    let mut _0: ();                      // return place in scope 0 at $:12:20: 12:20

    bb0: {
        _2 = fill(copy _3) -> [return: bb1, unwind continue]; // scope 0 at $:12:22: 12:38
    }
}

fn bucket::tick(_1: &dyn Fluid) -> () {
    let mut _0: ();                      // return place in scope 0 at $:14:32: 14:32

    bb0: {
        _2 = <dyn Fluid as Fluid>::flow(copy _1) -> [return: bb1, unwind continue]; // scope 0 at $:15:5: 15:17
    }

    bb1: {
        _3 = std::thread::spawn::<{closure@$:16:11: 16:18}, ()>(move _4) -> [return: bb2, unwind continue]; // scope 0 at $:16:5: 18:7
    }
}

fn bucket::tick::{closure#0}(_1: {closure@$:16:11: 16:18}) -> () {
    let mut _0: ();                      // return place in scope 0 at $:16:19: 16:19

    bb0: {
        _2 = fill(copy _3) -> [return: bb1, unwind continue]; // scope 0 at $:17:9: 17:20
    }
}

fn dispenser::<impl at %:1:1: 1:15>::dispense(_1: &Dispenser) -> () {
    let mut _0: ();                      // return place in scope 0 at %:2:24: 2:24

    bb0: {
        _2 = fill(copy _3) -> [return: bb1, unwind continue]; // scope 0 at %:2:26: 2:42
    }
}

fn dispenser::<impl at %:1:1: 1:15>::tick(_1: &Dispenser) -> () {
    let mut _0: ();                      // return place in scope 0 at %:3:20: 3:20

    bb0: {
        _2 = alloc::alloc::exchange_malloc(const 1_usize) -> [return: bb1, unwind continue]; // scope 0 at /lib/macros.rs:60:13: 60:96
    }

    bb1: {
        _4 = fill(copy _3) -> [return: bb2, unwind continue]; // scope 0 at %:3:35: 3:51
    }
}

static USES: [fn(&Player); 1] = {
    let mut _0: [fn(&Player); 1];        // return place in scope 0 at %:5:14: 5:30

    bb0: {
        return;                          // scope 0 at %:5:1: 5:30
    }
}

fn USES::{closure#0}(_1: &{closure@%:5:34: 5:42}, _2: &Player) -> () {
    let mut _0: ();                      // return place in scope 0 at %:5:43: 5:43

    bb0: {
        _0 = Player::use_bucket(copy _2) -> [return: bb1, unwind continue]; // scope 0 at %:6:5: 6:24
    }
}

fn dispenser::<impl at %:8:10: 8:15>::clone(_1: &Cup) -> Cup {
    let mut _0: Cup;                     // return place in scope 0 at %:8:10: 8:15

    bb0: {
        _2 = fill(copy _1) -> [return: bb1, unwind continue]; // scope 0 at %:8:10: 8:15
    }
}
";

struct Core {
    sandbox: Sandbox,
    commit: String,
    tree: String,
}

/// Takes the call maps from the MIR that a test left.
const UPDATE: [&str; 4] = ["update", "../data", "--mir", "../mir"];

impl Core {
    /// A checkout with its published graphs, `master` with a call map.
    fn new() -> Result<Self> {
        let sandbox = Sandbox::new()?;
        let write = |path: &str, text: &str| fs::write(sandbox.path("pumpkin").join(path), text);
        let other = FILE.replace("bucket", "dispenser");
        write(FILE, SOURCE)?;
        write(&other, OTHER)?;
        let commit = sandbox.commit("feat: buckets (#2)")?;
        let tree = sandbox.git(&["rev-parse", "HEAD:crates"])?;
        let core = Self {
            sandbox,
            commit,
            tree,
        };
        core.update(&core.commit)?;
        Ok(core)
    }

    /// Updates the data with the map of `commit`.
    fn update(&self, commit: &str) -> Result<String> {
        self.compile(commit)?;
        self.sandbox.run("pumpkin", &UPDATE)
    }

    /// Leaves the MIR of `commit` for the next update.
    fn compile(&self, commit: &str) -> Result<()> {
        let text = MIR.replace('$', FILE);
        let text = text.replace('%', &FILE.replace("bucket", "dispenser"));
        let mir = self.mir(commit);
        fs::create_dir_all(mir.parent().context("a directory")?)?;
        Ok(fs::write(mir, text)?)
    }

    fn mir(&self, commit: &str) -> PathBuf {
        let mir = self.sandbox.path("mir");
        mir.join(commit).join("pumpkin-core.mir")
    }

    fn ask(&self, args: &[&str]) -> Result<String> {
        let args = [&["calls"], args, &["--data", "../data"]].concat();
        self.sandbox.run("elsewhere", &args)
    }

    fn index(&self) -> Result<Index> {
        Ok(Index::open(&self.sandbox.path("data"))?)
    }
}

/// The lines of an answer below its header.
fn body(answer: &str) -> &str {
    answer.split_once("\n\n").map_or("", |(_, body)| body)
}

#[test]
fn a_function_has_its_callers_and_what_it_calls() -> Result<()> {
    let core = Core::new()?;
    let answer = core.ask(&["fill"])?;
    let expected = "\
`fill`  crates/pumpkin-core/src/bucket.rs:1-3

Called from 5 places: 5 certain, 0 possible
- crates/pumpkin-core/src/dispenser.rs:2 in `Dispenser::dispense`
  `fn dispense(&self) { fill(self.world); }`
- crates/pumpkin-core/src/dispenser.rs:3 in `Dispenser::tick`
  `fn tick(&self) { let _ = vec![fill(self.world)]; }`
- crates/pumpkin-core/src/bucket.rs:7 in `Player::use_bucket` · holds mutex of Items
  `fill(&self.world);`
- crates/pumpkin-core/src/bucket.rs:12 in `Water::flow`
  `fn flow(&self) { fill(self.world); }`
- crates/pumpkin-core/src/bucket.rs:17 in `tick` · in a task of its own
  `fill(world);`

Calls in 0 places: 0 certain, 0 possible

After you edit, check your git diff against these 5 callers.
";
    assert_eq!(body(&answer), expected);

    let answer = core.ask(&["Water::flow", "--direction", "callers", "--no-docs"])?;
    let expected = "\
`Water::flow`  crates/pumpkin-core/src/bucket.rs:12-12

Called from 1 place: 0 certain, 1 possible
- crates/pumpkin-core/src/bucket.rs:15 in `tick` · possible, through a trait or a type parameter

After you edit, check your git diff against the possible callers that apply.
";
    assert_eq!(body(&answer), expected);

    // Without callers, or without a list of them, there is nothing to check.
    for args in [
        &["bucket::tick"][..],
        &["fill", "--direction", "callees"],
        &["Cow::flow"],
    ] {
        let answer = core.ask(args)?;
        assert!(!answer.contains("After you edit"), "{answer}");
    }
    Ok(())
}

#[test]
fn a_file_shows_who_uses_it_from_outside() -> Result<()> {
    let core = Core::new()?;
    let answer = core.ask(&["bucket.rs"])?;
    let expected = "\
crates/pumpkin-core/src/bucket.rs: 4 functions
- 1 `fill`: 5 certain, 0 possible callers; from other files: dispenser.rs:2; callers hold mutex of Items
- 5 `Player::use_bucket`: 1 certain, 0 possible callers; from other files: dispenser.rs:6
- 12 `Water::flow`: 0 certain, 1 possible callers
- 14 `tick`: 0 certain, 0 possible callers

After you edit, check your git diff against the callers from other files.
";
    assert_eq!(body(&answer), expected);

    // A constant is there for the functions its closures call.
    let answer = core.ask(&["USES"])?;
    let expected = "\
`USES`  crates/pumpkin-core/src/dispenser.rs:5-7

Called from 0 places: 0 certain, 0 possible

Calls in 1 place: 1 certain, 0 possible
- line 6: `Player::use_bucket` crates/pumpkin-core/src/bucket.rs:5
  `player.use_bucket()`
";
    assert_eq!(body(&answer), expected);
    Ok(())
}

#[test]
fn the_answer_says_which_code_it_is_about() -> Result<()> {
    let core = Core::new()?;
    let start = format!("pumpkin master @ {} · committed ", core.commit);
    let same = "Your base has the same code in `crates`.\n";
    let zeros = "0".repeat(40);
    let other = format!(
        "is another commit. If `git rev-parse HEAD:crates` prints {}, the code",
        core.tree
    );
    for (base, says) in [
        (core.commit.as_str(), same),
        (&core.commit[..7], same),
        (&core.tree, same),
        (&zeros, &other),
        ("0", &other),
    ] {
        let answer = core.ask(&["fill", "--base", base])?;
        assert!(answer.starts_with(&start), "{answer}");
        assert!(answer.contains(says), "{base}: {answer}");
        assert_eq!(answer.contains("MISMATCH"), says == other);
    }
    assert!(
        core.ask(&["fill"])?
            .contains("Your version was not compared")
    );
    Ok(())
}

#[test]
fn what_the_map_does_not_have_is_said() -> Result<()> {
    let core = Core::new()?;
    for (query, says) in [
        ("empty", "no compiled function `empty`. It can be new"),
        (
            "Cow::flow",
            "Others with that last name: crates/pumpkin-core/src/bucket.rs:12 `Water::flow`",
        ),
        (
            "crates/pumpkin-world/src/lib.rs:tick",
            "it does not cover crates/pumpkin-world, only pumpkin-core.",
        ),
        (
            "crates/pumpkin-core/src/cow.rs",
            "this commit has no file crates/pumpkin-core/src/cow.rs",
        ),
        (
            "bucket.rs:20",
            "there is no compiled function at crates/pumpkin-core/src/bucket.rs:20",
        ),
    ] {
        let answer = core.ask(&[query])?;
        assert!(answer.contains("\nNOT IN THE MAP: "), "{answer}");
        assert!(answer.contains(says), "{query}: {answer}");
        assert!(!answer.contains("certain"), "{answer}");
    }
    let answer = core.ask(&["Player"])?;
    let says = "WHICH ONE: `Player` is a type or a module. Ask for one of its 1 function: `Player::use_bucket`\n";
    assert_eq!(body(&answer), says);

    // Two functions of one name are both shown.
    let answer = core.ask(&["tick"])?;
    for name in ["\n`tick`  ", "\n`Dispenser::tick`  "] {
        assert!(answer.contains(name), "{answer}");
    }
    for query in [
        "bucket.rs:7",
        "bucket.rs:use_bucket",
        "Player::use_bucket",
        "Player::use_bucket(&self)",
        "pub(crate) async fn use_bucket<T>(&self) -> bool {",
        "crate::bucket::Player::use_bucket",
    ] {
        let answer = core.ask(&[query])?;
        assert!(
            body(&answer).starts_with("`Player::use_bucket`  "),
            "{query}: {answer}"
        );
    }
    Ok(())
}

#[test]
fn a_page_past_the_end_says_so() -> Result<()> {
    let core = Core::new()?;
    let last = usize::MAX.to_string();
    for page in ["2", &last] {
        for args in [&["fill", "--direction", "callers"][..], &["bucket.rs"]] {
            let answer = core.ask(&[args, &["--page", page]].concat())?;
            let end = "\n- nothing on this page, the last one is page 1\n";
            assert!(answer.ends_with(end), "{answer}");
        }
    }
    Ok(())
}

#[test]
fn a_version_without_a_map_says_so() -> Result<()> {
    let core = Core::new()?;
    core.sandbox.git(&["tag", "1.0.0", "HEAD~1"])?;
    core.sandbox.run("pumpkin", &["update", "../data"])?;
    let args = ["calls", "fill", "--data", "../data", "--ref"];
    let error = core
        .sandbox
        .fail("elsewhere", &[&args[..], &["1.0.0"]].concat())?;
    assert_eq!(
        error,
        format!(
            "`1.0.0` has no map of function calls, so search the source instead. Versions with one: master ({:.12})",
            core.commit
        )
    );
    let error = core
        .sandbox
        .fail("elsewhere", &[&args[..], &["0123456789"]].concat())?;
    assert_eq!(
        error,
        "`0123456789` is not a version pumpkin-callmap has here: master, 1.0.0"
    );
    Ok(())
}

#[test]
fn a_map_is_published_with_its_commit_or_not_at_all() -> Result<()> {
    let core = Core::new()?;
    let map = super::path(&core.sandbox.path("data"), &core.commit);
    let before = core.index()?.master.graph.calls.context("a map")?;

    // The next commit has no map yet, so the old set stays.
    core.sandbox.git(&["tag", "1.0.0"])?;
    fs::write(
        core.sandbox.path("pumpkin/crates/pumpkin-core/src/lib.rs"),
        "",
    )?;
    let commit = core.sandbox.commit("feat: third (#3)")?;
    let error = core.sandbox.fail("pumpkin", &["update", "../data"])?;
    assert!(
        error.contains("`compiled call` went from 7 to 0"),
        "{error}"
    );
    let index = core.index()?;
    assert_eq!(index.master.graph.commit, core.commit);
    assert!(core.ask(&["fill"])?.contains("5 certain"));

    // So it does with only the map of another commit.
    let error = core.sandbox.fail("pumpkin", &UPDATE)?;
    assert!(
        error.contains("`compiled call` went from 7 to 0"),
        "{error}"
    );
    let wrong = ["update", "../data", "--mir", "../data"];
    let error = core.sandbox.fail("pumpkin", &wrong)?;
    assert!(
        error.contains("has no MIR to use of HEAD or of a release"),
        "{error}"
    );

    // And with one that has no calls.
    core.compile(&commit)?;
    fs::write(core.mir(&commit), "")?;
    assert_eq!(
        core.sandbox.fail("pumpkin", &UPDATE)?,
        "the MIR has no calls"
    );

    // With its own map both change together, and the release keeps the one it had as `master`.
    core.update(&commit)?;
    let index = core.index()?;
    assert_eq!(index.master.graph.commit, commit);
    assert_eq!(index.releases[0].graph.calls, Some(before));
    assert!(map.exists());
    core.sandbox.run("elsewhere", &["verify-data", "../data"])?;

    // A map that is not the named one is refused with everything else.
    fs::copy(super::path(&core.sandbox.path("data"), &commit), &map)?;
    let error = core
        .sandbox
        .fail("elsewhere", &["verify-data", "../data"])?;
    assert!(
        error.starts_with(&format!("the call map of {} is refused", core.commit)),
        "{error}"
    );
    Ok(())
}

#[test]
fn an_older_map_says_what_it_does_not_have() -> Result<()> {
    let core = Core::new()?;
    core.sandbox.git(&["tag", "1.0.0"])?;
    core.sandbox.run("pumpkin", &["update", "../data"])?;
    assert!(!core.ask(&["fill"])?.contains("only pass"));

    // The map as it was published before there was `passed`.
    let path = super::path(&core.sandbox.path("data"), &core.commit);
    let mut map = super::CallMap::load(&path)?;
    let new = map.sha256.clone();
    map.schema = "2".into();
    map.save(&path)?;
    let old = super::CallMap::load(&path)?.sha256;
    let index = core.sandbox.path("data/index.json");
    let text = fs::read_to_string(&index)?.replace(&new, &old);
    let mut value: Value = serde_json::from_str(&text)?;
    for graph in ["/master", "/releases/0"] {
        let graph = value.pointer_mut(graph).and_then(Value::as_object_mut);
        graph.context("a graph")?.remove("calls_schema");
    }
    fs::write(&index, value.to_string())?;
    core.sandbox.run("elsewhere", &["verify-data", "../data"])?;
    let answer = core.ask(&["fill"])?;
    let says = "possible, without those that only pass it on\n";
    assert!(answer.contains(says), "{answer}");
    let says = "This older map does not have the places that pass a function on as a value";
    assert!(answer.contains(says), "{answer}");

    // The release keeps it next to a new map of `master`, and the index tells them apart.
    let head = core
        .sandbox
        .git(&["commit", "--allow-empty", "-qm", "feat: third (#3)"])
        .and_then(|_| core.sandbox.git(&["rev-parse", "HEAD"]))?;
    let (mir, later) = (core.mir(&core.commit), core.sandbox.path("later"));
    let mir = mir.parent().context("a directory")?;
    fs::rename(mir, &later)?;
    core.update(&head)?;
    let index = core.index()?;
    assert_eq!(index.releases[0].graph.calls, Some(old));
    let schema = |graph: &crate::data::GraphFile| graph.calls_schema.clone();
    assert_eq!(schema(&index.releases[0].graph).as_deref(), Some("2"));
    assert_eq!(schema(&index.master.graph).as_deref(), Some(super::SCHEMA));
    fs::rename(&later, mir)?;
    core.sandbox.run("pumpkin", &UPDATE)?;
    let index = core.index()?;
    assert_eq!(index.releases[0].graph.calls, Some(new));
    assert_eq!(
        schema(&index.releases[0].graph),
        schema(&index.master.graph)
    );
    Ok(())
}

#[test]
fn a_release_at_head_has_the_same_map() -> Result<()> {
    let core = Core::new()?;
    core.sandbox.git(&["tag", "1.0.0"])?;
    core.sandbox.run("pumpkin", &["update", "../data"])?;
    // Another map of the same commit replaces the one of both.
    let text = fs::read_to_string(core.mir(&core.commit))?;
    let text = text.replace("= Player::use_bucket(", "= Player::other(");
    fs::write(core.mir(&core.commit), text)?;
    core.sandbox.run("pumpkin", &UPDATE)?;
    let index = core.index()?;
    assert_eq!(index.releases[0].graph.calls, index.master.graph.calls);
    core.sandbox.run("elsewhere", &["verify-data", "../data"])?;
    Ok(())
}

#[test]
fn a_release_gets_its_map_later() -> Result<()> {
    let core = Core::new()?;
    let old = core.sandbox.git(&["rev-parse", "HEAD~1"])?;
    core.sandbox.git(&["tag", "1.0.0", &old])?;
    core.sandbox.git(&["tag", "2.0.0"])?;
    fs::write(core.sandbox.path("pumpkin").join(FILE), SOURCE)?;
    let head = core
        .sandbox
        .git(&["commit", "--allow-empty", "-qm", "feat: more (#4)"])
        .and_then(|_| core.sandbox.git(&["rev-parse", "HEAD"]))?;
    // One that cannot be read does not keep back the others.
    core.compile(&old)?;
    fs::write(core.mir(&old), "fn cut() -> () {\n")?;
    let only = core.sandbox.path("only").join(&old);
    fs::create_dir_all(&only)?;
    fs::copy(core.mir(&old), only.join("pumpkin-core.mir"))?;
    let alone = ["update", "../data", "--mir", "../only"];
    let error = core.sandbox.fail("pumpkin", &alone)?;
    assert!(error.contains("no call map of 1.0.0: "), "{error}");
    fs::remove_dir_all(core.sandbox.path("data"))?;
    let done = core.update(&head)?;
    assert!(done.contains("no call map of 1.0.0: "), "{done}");
    assert!(done.contains("mapped the calls of 2.0.0"), "{done}");
    let index = core.index()?;
    let calls: Vec<bool> = index
        .releases
        .iter()
        .map(|r| r.graph.calls.is_some())
        .collect();
    assert_eq!(calls, [false, true]);
    assert!(core.ask(&["fill", "--ref", "2.0.0"])?.contains("5 certain"));
    core.sandbox.run("elsewhere", &["verify-data", "../data"])?;
    Ok(())
}

#[test]
fn a_direction_is_one_of_two() -> Result<()> {
    let tool = crate::tools::find("calls").context("calls")?;
    let wrong = json!({ "query": "fill", "direction": "up" });
    let error = tool
        .arguments(wrong.as_object().context("an object")?)
        .err();
    assert_eq!(
        error.context("refused")?.to_string(),
        "`direction` is callers or callees"
    );
    let list: Value = crate::tools::list();
    let last = list
        .as_array()
        .and_then(|l| l.iter().find(|t| t["name"] == "calls"));
    assert_eq!(
        last.context("calls")?["inputSchema"]["required"],
        json!(["query"])
    );
    Ok(())
}
