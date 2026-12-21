//! A small core with its MIR, from the build of the map to the answer of the server.

mod small;

use std::fs;

use anyhow::{Context, Result};

use super::mir;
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
}

impl Core {
    /// A checkout with its published graphs, `master` with a call map.
    fn new() -> Result<Self> {
        let sandbox = Sandbox::new()?;
        let write = |path: &str, text: &str| fs::write(sandbox.path("pumpkin").join(path), text);
        let other = FILE.replace("bucket", "dispenser");
        write(FILE, SOURCE)?;
        write(&other, OTHER)?;
        let commit = sandbox.commit("feat: buckets (#2)")?;
        let core = Self { sandbox, commit };
        core.update(&core.commit)?;
        Ok(core)
    }

    /// Updates the data with the map of `commit`.
    fn update(&self, commit: &str) -> Result<String> {
        let mir = format!("{commit}.mir");
        let text = MIR.replace('$', FILE);
        let text = text.replace('%', &FILE.replace("bucket", "dispenser"));
        fs::write(self.sandbox.path(&mir), text)?;
        let mir = format!("../{mir}");
        self.sandbox
            .run("pumpkin", &["update", "../data", "--mir", &mir])
    }

    fn index(&self) -> Result<Index> {
        Ok(Index::open(&self.sandbox.path("data"))?)
    }
}

#[test]
fn a_function_has_its_calls_with_their_lines() -> Result<()> {
    let text = MIR.replace('$', FILE);
    let functions = mir::read(text.as_bytes())?;
    let calls = |name: &str| -> Result<Vec<String>> {
        let function = functions.iter().find(|f| f.name.ends_with(name));
        let calls = function.context("a function")?.calls.iter();
        let line = |call: &mir::Call| call.span.as_ref().map_or(0, |span| span.line);
        let calls = calls.map(|call| format!("{} {} {:?}", line(call), call.callee, call.held));
        Ok(calls.collect())
    };
    assert_eq!(
        calls("::use_bucket")?,
        [
            "6 std::sync::Mutex::<Items>::lock {}",
            "7 fill {\"std::sync::MutexGuard<'_, Items>\"}",
            "8 std::mem::drop::<std::sync::MutexGuard<'_, Items>> {\"std::sync::MutexGuard<'_, Items>\"}",
        ]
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

    // So it does with the map of another commit.
    let old = format!("../{}.mir", core.commit);
    let old = ["update", "../data", "--mir", &old];
    let error = core.sandbox.fail("pumpkin", &old)?;
    let reason = format!("is not the MIR of {commit}");
    assert!(error.contains(&reason), "{error}");

    // And with one that has no calls.
    let empty = format!("../{commit}.mir");
    fs::write(core.sandbox.path("elsewhere").join(&empty), "")?;
    let empty = ["update", "../data", "--mir", &empty];
    assert_eq!(
        core.sandbox.fail("pumpkin", &empty)?,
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
fn a_release_at_head_has_the_same_map() -> Result<()> {
    let core = Core::new()?;
    core.sandbox.git(&["tag", "1.0.0"])?;
    core.sandbox.run("pumpkin", &["update", "../data"])?;
    // Another map of the same commit replaces the one of both.
    let mir = format!("{}.mir", core.commit);
    let text = fs::read_to_string(core.sandbox.path(&mir))?;
    let text = text.replace("= Player::use_bucket(", "= Player::other(");
    fs::write(core.sandbox.path(&mir), text)?;
    let mir = format!("../{mir}");
    core.sandbox
        .run("pumpkin", &["update", "../data", "--mir", &mir])?;
    let index = core.index()?;
    assert_eq!(index.releases[0].graph.calls, index.master.graph.calls);
    core.sandbox.run("elsewhere", &["verify-data", "../data"])?;
    Ok(())
}
