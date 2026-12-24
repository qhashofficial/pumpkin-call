// What the site says about saved data: node --test scripts/*.mjs

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { ago, describe, events } from "../site/status.js";

const HOUR = 3600;
const now = 1_800_000_000;
const address = "https://mcp.example.org/v1";
const [mapped, newer] = ["a".repeat(40), "b".repeat(40)];
const iso = (time) => new Date(time * 1000).toISOString();

const commit = (sha, age) => ({ commit: sha, date: iso(now - age), subject: "fix: something" });
const run = (changes) => ({ workflow: "Index", id: 7, number: 7, status: "completed", conclusion: "success", started_at: iso(now - 300), ...changes });
const online = { url: address, ok: true, launched: true, since: 0, failed: [], server: { version: "1", started_at: 0, calls: 5 } };

/** Feeds in which everything works. */
function feeds(changes = {}) {
  const counts = { event: 1, java_packet: 2, bedrock_packet: 3, wit_function: 4 };
  const good = {
    index: { master: { commit: mapped, commit_date: iso(now - HOUR), indexed_at: now - 600, counts }, log: [commit(mapped, HOUR)] },
    status: { checked_at: now - 60, index: { commit: mapped, pumpkin: mapped, behind_since: null, ok: true }, endpoint: online, runs: [run()] },
    server: { started_at: 0, refs: [{ name: "master", commit: mapped }], calls: { fires: 2, card: 5 } },
    commits: [commit(mapped, HOUR)],
    runs: [run()],
  };
  const all = Object.fromEntries(Object.entries({ ...good, jobs: undefined, ...changes }).map(([name, data]) => [name, { data, at: now - 5 }]));
  return { ...all, limit: undefined };
}

const status = (changes) => ({ ...feeds().status.data, ...changes });
const states = ({ steps }) => Object.values(steps).map(({ state }) => state).join(" ");
const title = (view) => view.verdict.title;
const failedAt = (step) => ({
  runs: [run({ conclusion: "failure" })],
  jobs: { run: 7, status: "completed", jobs: [{ name: "Build the graphs", status: "completed", failed: step }] },
});
const runningIn = (...jobs) => ({
  runs: [run({ status: "in_progress", conclusion: null })],
  jobs: { run: 7, status: "in_progress", jobs: jobs.map(([name, state]) => ({ name, status: state, failed: null })) },
});

test("each situation has its own headline and marks its step", () => {
  const down = { ...online, ok: false, since: now - 3 * HOUR, failed: ["reachable"], server: null };
  const late = { commits: [commit(newer, 3 * HOUR), commit(mapped, 5 * HOUR)] };
  for (const [changes, headline, expected] of [
    [{}, "Everything works", "ok ok ok ok ok ok"],
    [runningIn(["Build the graphs", "in_progress"]), "Everything works", "ok busy off ok ok ok"],
    [runningIn(["Build the graphs", "completed"], ["Publish the graphs", "in_progress"]), "Everything works", "ok ok ok busy ok ok"],
    [failedAt("Update it"), "A new map failed its checks", "ok ok bad ok ok ok"],
    [failedAt("Build pumpkin-call"), "The last build failed", "ok bad ok ok ok ok"],
    [{ runs: [run({ started_at: iso(now - 9 * HOUR) })] }, "GitHub has stopped building", "ok warn ok ok ok ok"],
    [{ commits: [commit(newer, HOUR), commit(mapped, 5 * HOUR)] }, "Everything works", "ok ok ok ok ok ok"],
    [late, "The map is behind Pumpkin", "ok ok ok warn ok ok"],
    [{ status: status({ endpoint: down }), server: undefined }, "The server doesn't answer", "ok ok ok ok bad off"],
    [{ status: status({ endpoint: { ...online, ok: false, failed: ["tools"] } }) }, "The server differs from the published version", "ok ok ok ok bad ok"],
    [{ status: status({ endpoint: { ...down, launched: false } }), server: undefined }, "The map works", "ok ok ok ok off off"],
    [{ status: null }, "Everything works", "ok ok ok ok ok ok"],
    [{ status: null, server: undefined }, "The map works", "ok ok ok ok off off"],
    [{ status: status({ checked_at: now - 9 * HOUR }) }, "Nobody checks the server", "ok ok ok ok ok ok"],
    [{ index: null, status: null, server: undefined, commits: null, runs: null }, "No data right now", "off off off off off off"],
  ]) {
    const view = describe(feeds(changes), address, now);
    assert.deepEqual([title(view), states(view)], [headline, expected]);
  }
});

test("the name of a job shows a commit as short as everywhere else", () => {
  const note = (changes) => describe(feeds(changes), address, now).steps.build.note;
  assert.equal(note(runningIn([`Compile ${newer}`, "in_progress"])), "Compile bbbbbbb, began 5 minutes ago");
  assert.equal(note(failedAt(`Compile ${newer}`)), "At “Compile bbbbbbb”, 5 minutes ago");
});

test("without an address the server is not online yet, and that is no failure", () => {
  const { steps, verdict } = describe(feeds({ status: status({ endpoint: null }), server: undefined }), null, now);
  assert.equal(steps.server.value, "Not online yet");
  assert.deepEqual([verdict.state, verdict.detail], ["ok", "The server is not online yet."]);
});

test("a second problem is named too", () => {
  const down = { ...online, ok: false, since: now - 3 * HOUR, failed: ["reachable"], server: null };
  const late = [commit(newer, 3 * HOUR), commit(mapped, 5 * HOUR)];
  const { verdict } = describe(feeds({ status: status({ endpoint: down }), server: undefined, commits: late }), address, now);
  assert.equal(verdict.title, "The server doesn't answer");
  assert.match(verdict.detail, /The map is behind Pumpkin\.$/);
});

test("a source that went silent keeps its last answer and says so", () => {
  const given = feeds();
  given.server = { ...given.server, at: now - 90, silent: true };
  const { steps } = describe(given, address, now);
  assert.deepEqual([steps.server.value, steps.server.at, steps.server.silent], ["No answer to you", now - 90, true]);
  assert.deepEqual([steps.agents.value, steps.agents.at, steps.agents.silent], ["7 times", now - 90, true]);
});

test("old news from GitHub is no proof that the builds stopped", () => {
  const given = feeds({ status: undefined });
  given.runs.at = now - 9 * HOUR;
  given.runs.data = [run({ started_at: iso(now - 9 * HOUR - 300) })];
  given.runs.silent = true;
  assert.equal(describe(given, null, now).steps.build.state, "ok");
});

test("GitHub's limit is told only while it lasts", () => {
  assert.equal(describe({ ...feeds(), limit: now + 60 }, address, now).limit, now + 60);
  assert.equal(describe({ ...feeds(), limit: now - 60 }, address, now).limit, null);
});

test("new questions are counted from one answer of the server to the next", () => {
  const given = feeds();
  given.server.before = { ...given.server.data, calls: { fires: 2, card: 3 } };
  const { agents } = describe(given, address, now).steps;
  assert.deepEqual([agents.state, agents.value], ["busy", "7 times"]);
  assert.match(agents.note, /2 just now$/);
});

test("the events are the newest first, and failures in a row are one", () => {
  const failed = [3, 2, 1].map((id) => run({ id, number: id, conclusion: "failure", started_at: iso(now - 60 * (4 - id)) }));
  const list = events(feeds({ runs: failed, status: status({ runs: [] }) }));
  assert.deepEqual(list.map(({ what }) => what), ["Build", "Map", "Commit"]);
  assert.equal(list[0].text, "Run #3 failed, 3 in a row");
});

test("a time is told in its largest unit", () => {
  for (const [seconds, words] of [
    [-5, "just now"],
    [60, "1 minute ago"],
    [2 * HOUR + 59, "2 hours ago"],
    [49 * HOUR, "2 days ago"],
  ]) {
    assert.equal(ago(now - seconds, now), words);
  }
});

test("the pages may ask the server in config.json", () => {
  const file = (path) => readFileSync(new URL(`../site/${path}`, import.meta.url), "utf8");
  const { endpoint } = JSON.parse(file("config.json"));
  if (!endpoint) return;
  for (const page of ["index.html", "status/index.html"]) {
    assert.match(file(page), new RegExp(`connect-src [^;]*${RegExp.escape?.(new URL(endpoint).origin) ?? new URL(endpoint).origin}[ ;]`));
  }
});
