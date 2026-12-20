//! The map of a small core.

use anyhow::{Context, Result};

use super::mir;

const FILE: &str = "crates/pumpkin-core/src/bucket.rs";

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
fn a_part_of_a_file_is_refused() -> Result<()> {
    let whole = MIR.trim_end();
    assert!(mir::read(whole.as_bytes()).is_ok());
    let cut = whole.rsplit_once('\n').context("lines")?.0;
    let error = mir::read(cut.as_bytes()).err().context("an error")?;
    let says = "the MIR ends inside of a function, so a part of it is missing";
    assert_eq!(error.to_string(), says);
    Ok(())
}
