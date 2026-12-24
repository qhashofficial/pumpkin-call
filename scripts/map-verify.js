// Asks the program and the code of the Map page about the same functions and compares the answers.
//
//   node scripts/map-verify.js PROGRAM DATA [REF] [COUNT]
//
// PROGRAM  a `pumpkin-call` that reads the maps in DATA
// DATA     a directory of published graphs, for example what `pumpkin-call fetch` downloads
// REF      the version, `master` without it
// COUNT    places in the source, 400 without it: the functions that most places call, lines with
//          more than one function, and the rest spread over the whole map

import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";

import { find } from "../site/map/data.js";
import * as lookup from "../site/map/lookup.js";

const [program, data, ref = "master", count = "400"] = process.argv.slice(2);
if (!data) {
  console.error("usage: node scripts/map-verify.js PROGRAM DATA [REF] [COUNT]");
  process.exit(2);
}

const { master, releases } = JSON.parse(readFileSync(`${data}/index.json`));
const version = find([{ name: "master", ...master }, ...releases.map((release) => ({ name: release.tag, ...release }))], ref);
const ctx = lookup.open(JSON.parse(gunzipSync(readFileSync(`${data}/calls/${version.commit}.json.gz`))));

const places = new Map();
ctx.D.forEach(({ file, line }, id) => {
  const place = `${file}:${line}`;
  if (!places.has(place)) places.set(place, []);
  places.get(place).push(id);
});
const all = [...places.keys()];
const callers = (place) => places.get(place).reduce((sum, id) => sum + ctx.callers[id].length, 0);
const part = Math.ceil(Number(count) / 4);
const spread = (list, many) => list.filter((_, at) => at % Math.ceil(list.length / many) === 0);
const asked = new Set([
  ...all.toSorted((a, b) => callers(b) - callers(a)).slice(0, part),
  ...spread(all.filter((place) => places.get(place).length > 1), part),
  ...spread(all, 2 * part),
]);

const questions = [...asked].map((query, id) => ({ jsonrpc: "2.0", id, method: "tools/call", params: { name: "calls", arguments: { query, ref: version.name } } }));
const run = spawnSync(program, ["mcp", "--data", data], { input: questions.map((question) => JSON.stringify(question)).join("\n"), encoding: "utf8", maxBuffer: 1e9 });
const answers = new Map(run.stdout.trim().split("\n").map((line) => JSON.parse(line)).map(({ id, result }) => [id, result.content[0].text]));

/** The counts that both have to agree on. */
const summary = (name, end, from, to, fields) => `${name} to line ${end}: called from ${from}, calls in ${to}, reads ${fields} fields that others change`;

function ours(id) {
  const view = lookup.fn(ctx, id);
  const counts = ({ places, certain }) => `${places} (${certain} certain)`;
  return summary(view.name, view.end, counts(view.callers), counts(view.callees), view.values?.filter((value) => value.reads).length ?? 0);
}

function theirs(block) {
  const [, name, end] = /^`(.*)` .*-(\d+)$/m.exec(block);
  const counts = (title) => {
    const [, places, certain] = new RegExp(`^${title} (\\d+) places?: (\\d+) certain`, "m").exec(block);
    return `${places} (${certain} certain)`;
  };
  return summary(name, end, counts("Called from"), counts("Calls in"), /^Reads (\d+) fields? that others change/m.exec(block)?.[1] ?? 0);
}

/** The calls and locks in a block that a page about one of `ids` does not have in the same way. */
function missing(block, ids) {
  const views = ids.map((id) => lookup.fn(ctx, id));
  const lines = [...block.matchAll(/^- (?:line (\d+): (?:`(.+?)`|one of (\d+) functions)|(\S+):(\d+) in `(.+?)`)(.*)$/gm)];
  return lines.filter(([, line, to, many, file, at, from, rest]) => {
    const holds = / · holds ([^·]+)/.exec(rest)?.[1].trim().split(", ") ?? [];
    const fits = (row) =>
      row.lines.includes(Number(line ?? at)) &&
      (many ? row.many === Number(many) : row.fn?.name === (to ?? from)) &&
      (!file || row.file === file) &&
      row.certain === !rest.includes(" · possible") &&
      row.passed === rest.includes(" · passed on") &&
      holds.every((lock) => row.locks.includes(lock));
    return !views.some((view) => (line ? view.callees : view.callers).rows.some(fits));
  }).map(([text]) => text);
}

let [functions, lines, unlisted, wrong] = [0, 0, 0, 0];
[...asked].forEach((place, id) => {
  const text = answers.get(id);
  const ids = places.get(place);
  // More functions than the program shows at once, all written by one macro.
  if (text.includes("\nWHICH ONE: ")) return (unlisted += 1);
  const blocks = text.split(/\n(?=`.*`  \S+:\d+-\d+$)/m).slice(1);
  const [here, there] = [ids.map(ours).sort(), blocks.map(theirs).sort()];
  const lost = blocks.flatMap((block) => missing(block, ids));
  functions += ids.length;
  lines += blocks.join("\n").match(/^- /gm)?.length ?? 0;
  if (here.join("\n") === there.join("\n") && !lost.length) return;
  wrong += 1;
  console.log(`DIFFERENT ${place}\n  page:    ${here.join("\n           ")}\n  program: ${there.join("\n           ")}\n  ${lost.join("\n  ")}`);
});
console.log(`${version.name}, schema ${ctx.map.schema}: ${functions} functions at ${asked.size - unlisted} places, ${lines} listed lines, ${wrong} different, ${unlisted} places with more functions than the program shows`);
process.exitCode = wrong ? 1 : 0;
