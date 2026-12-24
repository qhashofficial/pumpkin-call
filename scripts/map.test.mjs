// What the Map page reads out of a call map: node --test scripts/*.mjs

import assert from "node:assert/strict";
import { test } from "node:test";

import { fieldHash, fnHash, lockHash, sourceUrl, target, where } from "../site/links.js";
import { find, versions } from "../site/map/data.js";
import * as lookup from "../site/map/lookup.js";

const [PLAYER, WORLD] = ["crates/core/src/player.rs", "crates/world/src/world.rs"];

const definition = (name, file, line, end, rest = {}) => ({ name, file, line, end, ...rest });
const definitions = [
  definition("Player::tick", PLAYER, 10, 40, { unresolved: [[12, "poll"], [13, ""]] }),
  definition("Player::set_mode", PLAYER, 50, 90),
  definition("Player::mode", PLAYER, 100, 102),
  definition("<Player as Entity>::mode", PLAYER, 110, 112),
  definition("World::save", WORLD, 5, 60),
  definition("World::new", WORLD, 70, 71),
  definition("Chunk::new", WORLD, 80, 81),
];
const [TICK, SET, MODE, TRAIT, SAVE, WORLD_NEW, CHUNK_NEW] = definitions.keys();

const site = (from, to, line, rest = {}) => ({ from, file: definitions[from].file, line, to: [to].flat(), certain: true, code: `line(${line})`, locks: [], task: false, ...rest });
const sites = [
  site(TICK, SET, 20, { locks: ["mutex of Inventory"] }),
  site(TICK, SET, 15),
  site(TICK, MODE, 14),
  site(SAVE, SET, 9, { locks: ["mutex of Inventory", "read lock of HashMap"] }),
  site(SAVE, SET, 11, { certain: false }),
  site(SAVE, [MODE, TRAIT], 12, { certain: false }),
  site(SET, WORLD_NEW, 60, { task: true }),
  site(SET, CHUNK_NEW, 55, { passed: true, around: ["mutex of Inventory"] }),
  site(SET, MODE, 52),
];

const value = (name, file, line, uses) => ({ name, file, line, uses });
const values = [
  value("Player.mode", PLAYER, 3, [[MODE, 101, "<"], [SET, 60, "="], [SAVE, 20, "="], [TICK, 30, "?"]]),
  value("Player.age", PLAYER, 4, [[TICK, 11, "<"], [TICK, 12, "="]]),
  value("World.time", WORLD, 2, [[TICK, 13, "<"], [WORLD_NEW, 70, "="], [SAVE, 30, "="]]),
];

const map = { schema: "4", commit: "a".repeat(40), commit_date: "2026-01-02T03:04:05+00:00", crates: ["core", "world"], definitions, sites, values };
const ctx = lookup.open(map);
const names = (rows) => rows.map((row) => row.fn?.name ?? row.name);

test("maps with fields, without them and without functions passed on can be read, others can't", () => {
  const about = (schema) => lookup.about(lookup.open({ ...map, schema }));
  assert.deepEqual([about("4").hasValues, about("4").hasPassed], [true, true]);
  assert.deepEqual([about("3").hasValues, about("3").hasPassed], [false, true]);
  assert.deepEqual([about("2").hasValues, about("2").hasPassed], [false, false]);
  assert.throws(() => about("5"), /older than the map/);
});

test("a function of a trait goes by the name of its type", () => {
  assert.equal(lookup.short("<Player as Entity>::mode"), "Player::mode");
  assert.equal(lookup.short("<Vec<T> as From<&[T]>>::from"), "Vec<T>::from");
  assert.equal(lookup.short("Player::mode"), "Player::mode");
});

test("the calls from one function are one row, apart from the possible ones", () => {
  const { callers } = lookup.fn(ctx, SET);
  assert.deepEqual([callers.places, callers.functions, callers.certain, callers.locked], [4, 2, 3, 2]);
  const row = callers.rows.find((row) => row.fn.id === TICK);
  assert.deepEqual([row.lines, row.calls, row.locked, row.locks, row.code], [[15, 20], 2, 1, ["mutex of Inventory"], "line(15)"]);
  assert.deepEqual(callers.rows.map((row) => [row.fn.id, row.certain]), [[SAVE, true], [TICK, true], [SAVE, false]]);
});

test("the calls of a function come in the order of its lines", () => {
  const { callees } = lookup.fn(ctx, SET);
  assert.deepEqual(callees.rows.map((row) => row.lines[0]), [52, 55, 60]);
  assert.deepEqual(callees.rows.map((row) => [row.passed, row.task]), [[false, false], [true, false], [false, true]]);
  assert.equal(callees.passed, 1);
});

test("a call that can reach several functions is one row with all of them", () => {
  const row = lookup.fn(ctx, SAVE).callees.rows.at(-1);
  assert.deepEqual([row.many, row.name, row.some.map((fn) => fn.id)], [2, "mode", [MODE, TRAIT]]);
});

test("a function says what it holds and what is held around its closures", () => {
  assert.deepEqual(lookup.fn(ctx, SAVE).holds.map(({ name, calls, lines }) => [name, calls, lines]), [
    ["mutex of Inventory", 1, [9]],
    ["read lock of HashMap", 1, [9]],
  ]);
  assert.deepEqual(lookup.fn(ctx, SET).holds, [{ name: "mutex of Inventory", closure: true, calls: 1, lines: [55] }]);
  assert.equal(lookup.fn(ctx, TICK).unresolved.length, 2);
});

test("a function shares the fields that others change, also those it reads through a small one", () => {
  const shared = lookup.fn(ctx, TICK).values;
  assert.deepEqual(shared.map(({ name, reads, changes, can, places }) => [name, reads, changes, can, places]), [
    ["World.time", true, false, false, 2],
    ["Player.mode", true, false, true, 2],
  ]);
  assert.equal(shared[1].through.id, MODE);
  assert.deepEqual(names(shared[1].changers), ["Player::set_mode", "World::save"]);
});

test("a field that only one function changes counts the places that call it", () => {
  const only = lookup.open({ ...map, values: [value("Player.mode", PLAYER, 3, [[TICK, 11, "<"], [SET, 60, "="]])] });
  assert.equal(lookup.fn(only, TICK).values[0].places, 4);
  assert.equal(lookup.fn(only, TICK).values[0].changers[0].places, 4);
});

test("a map without fields says so instead of naming none", () => {
  const { values: _, ...older } = map;
  assert.equal(lookup.fn(lookup.open({ ...older, schema: "3" }), TICK).values, null);
});

test("a field lists who changes it, the certain ones first, and who reads it", () => {
  const view = lookup.field(ctx, 0);
  assert.deepEqual(view.changers.map((row) => [row.fn.id, row.certain]), [[SET, true], [SAVE, true], [TICK, false]]);
  assert.deepEqual(names(view.readers), ["Player::mode"]);
});

test("a lock lists who holds it, what is called meanwhile and what is held with it", () => {
  const view = lookup.lock(ctx, "mutex of Inventory");
  assert.deepEqual([view.calls, view.closures], [2, 1]);
  assert.deepEqual(view.holders.map((row) => [row.fn.id, row.lines]), [[TICK, [20]], [SAVE, [9]]]);
  assert.deepEqual(view.called.map((row) => [row.fn.id, row.calls, row.from]), [[SET, 2, 2]]);
  assert.deepEqual(view.together, [{ name: "read lock of HashMap", calls: 1 }]);
  assert.deepEqual(names(lookup.locks(ctx).rows), ["mutex of Inventory", "read lock of HashMap"]);
  assert.equal(lookup.lock(ctx, "mutex of Nothing").calls, 0);
});

test("a trail says what each function holds where it calls the next one", () => {
  const [first, second] = lookup.hops(ctx, [TICK, SET, CHUNK_NEW]);
  assert.deepEqual([first.calls, first.locked, first.locks, first.lines], [2, 1, ["mutex of Inventory"], [15, 20]]);
  assert.deepEqual([second.passed, second.locks, second.around], [true, [], ["mutex of Inventory"]]);
  assert.deepEqual(lookup.hops(ctx, [SAVE, TRAIT]).map((hop) => hop.possible), [true]);
  assert.deepEqual(lookup.hops(ctx, [SET, WORLD_NEW]).map((hop) => hop.task), [true]);
});

test("the search puts the name itself first, then the one that more places call", () => {
  const found = (text) => names(lookup.search(ctx, text).functions);
  assert.deepEqual(found("player::set_mode"), ["Player::set_mode"]);
  assert.deepEqual(found("mode"), ["Player::mode", "Player::mode", "Player::set_mode"]);
  assert.deepEqual(lookup.search(ctx, "mode").functions.map((fn) => fn.callers), [3, 1, 4]);
  assert.deepEqual(found("`World::new`"), ["World::new"]);
  assert.deepEqual(found("Player::new"), []);
  assert.deepEqual(found("  "), []);
});

test("the search finds fields by either spelling, and locks", () => {
  assert.deepEqual(names(lookup.search(ctx, "Player::age").fields), ["Player.age"]);
  assert.deepEqual(names(lookup.search(ctx, "player.r#age").fields), ["Player.age"]);
  assert.deepEqual(lookup.search(ctx, "inventory").locks, ["mutex of Inventory"]);
  assert.deepEqual(lookup.search(ctx, "new", 1).counts, [2, 0, 0]);
});

test("a link finds its function by name and file and nothing else instead", () => {
  const ids = (asked) => lookup.resolve(ctx, asked).map((fn) => fn.id);
  assert.deepEqual(ids({ name: "Player::mode", file: PLAYER }), [MODE, TRAIT]);
  assert.deepEqual(ids({ name: "<Player as Entity>::mode" }), [TRAIT]);
  assert.deepEqual(ids({ name: "Player::mode", file: WORLD }), []);
  assert.deepEqual(ids({ name: "Player::new" }), []);
  assert.deepEqual(lookup.resolveField(ctx, { name: "World.time", file: WORLD }).map((field) => field.id), [2]);
});

test("the examples come from the map", () => {
  const busy = sites.concat([TICK, SAVE, MODE].map((from) => site(from, SET, 30, { locks: ["mutex of Inventory"] })), [61, 62].map((line) => site(SET, MODE, line, { locks: ["mutex of Inventory"] })));
  assert.equal(lookup.about(lookup.open({ ...map, sites: busy })).examples.at(-1).name, "Player::set_mode");
  assert.deepEqual(lookup.about(lookup.open({ ...map, sites: [], values: [] })).examples, []);
});

test("the versions with a call map are listed, master first and then the newest", () => {
  const release = (tag, calls) => ({ tag, commit: tag[0].repeat(40), calls });
  const list = versions({ master: { commit: "f".repeat(40), calls: "11" }, releases: [release("1.0.0+26.1", "22"), release("2.0.0+26.2"), release("3.0.0+26.3", "33")] });
  assert.deepEqual(list.map(({ name, sha256 }) => [name, sha256]), [["master", "11"], ["3.0.0+26.3", "33"], ["1.0.0+26.1", "22"]]);
  assert.match(list[0].url, /^https:\/\/raw\.githubusercontent\.com\/.*\/data\/calls\/f{40}\.json\.gz$/);
  assert.equal(find(list).name, "master");
  assert.equal(find(list, "3.0.0+26.3").name, "3.0.0+26.3");
  assert.equal(find(list, "3.0.0").name, "3.0.0+26.3");
  assert.equal(find(list, "3.0.0 26.3").name, "3.0.0+26.3");
  assert.equal(find(list, "2.0.0"), undefined);
});

test("an address names the function, its place and the version, and reads back the same", () => {
  Object.assign(where, { ref: "3.0.0+26.3", commit: "b".repeat(40) });
  const fn = { name: "<Vec<T> as From<&[T]>>::from", file: PLAYER, line: 7 };
  assert.deepEqual(target(fnHash(fn)), { fn: fn.name, file: PLAYER, line: "7", ref: "3.0.0+26.3" });
  assert.deepEqual(target(fieldHash({ name: "Player.mode", file: PLAYER })), { field: "Player.mode", file: PLAYER, ref: "3.0.0+26.3" });
  Object.assign(where, { ref: "" });
  assert.equal(lockHash("mutex of ()"), "#lock=mutex%20of%20()");
  assert.equal(sourceUrl(PLAYER, 7, 9), `https://github.com/Pumpkin-MC/Pumpkin/blob/${"b".repeat(40)}/${PLAYER}#L7-L9`);
});
