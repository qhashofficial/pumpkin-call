// Runs mir.sh as cargo does, with a stand-in for the compiler:
// node --test scripts/*.mjs

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("mir.sh", import.meta.url));

// Each run says which of the two it is. The one for the MIR has more arguments.
const rustc = `#!/bin/sh
for arg; do case $arg in --emit=mir=*)
  printf %s "$MIR" > "\${arg#--emit=mir=}"
  printf '%s\\n' "$LOG" >&2
  exit "$CODE"
esac; done
echo "usual $*"
exit "$USUAL"
`;
const mir = "fn a() -> () {\n    bb0: {\n        return;\n    }\n}\n";
const error = (message) =>
  JSON.stringify({ $message_type: "diagnostic", message, code: null, level: "error", spans: [], children: [] });
const missing = error("missing optimized MIR for `f` in the crate `b`");
const sum = (count) => error(`aborting due to ${count} previous errors`);
const crate = (name, kind, emit = "dep-info,metadata") => ["--crate-name", name, "--crate-type", kind, `--emit=${emit}`, "x.rs"];
const library = crate("pumpkin_core", "lib");

/** What a run of the script for one crate leaves. */
function run(t, { code = 0, log = [], file = mir, usual = 0, args = library, name = "pumpkin-core", dir } = {}) {
  dir ??= directory(t);
  const env = { PATH: "/usr/bin:/bin", CARGO_PKG_NAME: name, PUMPKIN_MIR: join(dir, "mir"), MIR: file, LOG: log.join("\n"), CODE: code, USUAL: usual };
  const { status, stdout } = spawnSync(script, [join(dir, "rustc"), ...args], { env, encoding: "utf8" });
  const files = readdirSync(join(dir, "mir")).map((name) => [name, readFileSync(join(dir, "mir", name), "utf8")]);
  return { status, stdout, files: Object.fromEntries(files) };
}

function directory(t) {
  const dir = mkdtempSync(join(tmpdir(), "mir-"));
  t.after(() => rmSync(dir, { recursive: true }));
  spawnSync("mkdir", [join(dir, "mir")]);
  writeFileSync(join(dir, "rustc"), rustc, { mode: 0o755 });
  return dir;
}

test("a crate is compiled as usual and leaves its MIR", (t) => {
  const { status, stdout, files } = run(t);
  assert.equal(status, 0);
  assert.equal(stdout, `usual ${library.join(" ")}\n`);
  assert.deepEqual(files, { "pumpkin-core.mir": mir });
});

test("missing MIR of dependencies is the only error that may happen", (t) => {
  const passes = (code, log) => run(t, { code, log }).status === 0;
  assert.ok(passes(1, [missing, sum(1)]));
  assert.ok(passes(1, [missing, missing, sum(2)]));

  const other = error("cannot find value `x` in this scope");
  assert.ok(!passes(1, [missing, other, sum(2)]));
  assert.ok(!passes(1, [other, sum(1)]));
  assert.ok(!passes(1, []));
  assert.ok(!passes(101, [missing, sum(1)]));
  assert.ok(!passes(137, [missing]));
});

test("a file that is empty or cut off is refused", (t) => {
  for (const file of ["", mir.slice(0, -1), mir.slice(0, -2), mir.slice(0, 40), mir.slice(0, 15), "fn a("]) {
    assert.notEqual(run(t, { file }).status, 0, JSON.stringify(file));
  }
});

test("the last line can be an item of its own", (t) => {
  const lines = [
    'const LAST: &str = const "a";',
    "const S::a::{constant#0}: usize = const 4_usize;",
    "alloc2 (fn: g)",
    "alloc1 (size: 0, align: 1) {}",
    "// HINT: See also -Z dump-mir for MIR at specific points during compilation.",
  ];
  for (const line of lines) {
    assert.equal(run(t, { file: `${mir}\n${line}\n` }).status, 0, line);
  }
});

test("a crate that does not compile stops cargo", (t) => {
  assert.equal(run(t, { usual: 1 }).status, 1);
});

test("a program is added to the library with its name", (t) => {
  const dir = directory(t);
  const name = "pumpkin";
  run(t, { dir, name, args: crate(name, "lib") });
  const { files } = run(t, { dir, name, args: crate(name, "bin"), file: mir.replace("a()", "main()") });
  assert.deepEqual(files, { "pumpkin.mir": mir + mir.replace("a()", "main()") });
});

test("the file has the name of the package, as its directory", (t) => {
  const { files } = run(t, { name: "pumpkin-host-v0_1", args: crate("pumpkin_host_v0_1", "lib") });
  assert.deepEqual(files, { "pumpkin-host-v0_1.mir": mir });
});

test("macros, build scripts, crates built for them and questions are left alone", (t) => {
  for (const args of [
    ["-vV"],
    ["-", "--crate-name", "___", "--print=file-names"],
    crate("build_script_build", "bin", "dep-info,link"),
    crate("pumpkin_macros", "proc-macro", "dep-info,link"),
    crate("pumpkin_core", "lib", "dep-info,metadata,link"),
  ]) {
    const { status, stdout, files } = run(t, { args });
    assert.equal(status, 0);
    assert.equal(stdout, `usual ${args.join(" ")}\n`);
    assert.deepEqual(files, {});
  }
});
