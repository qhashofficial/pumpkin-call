// The Map page: loads a version, follows the address and keeps the trail of what was clicked.

import { bind, show } from "../dom.js";
import { fieldHash, fnHash, lockHash, locksHash, sameHash, target, where } from "../links.js";
import { connect, find, published } from "./data.js";
import { combobox } from "./search.js";
import { drawTrail } from "./trail.js";
import { draw, fnLink, h, plural } from "./view.js";

const [stage, about, again, nav, said, input, refs, tries, limits] = ["stage", "about", "again", "trail", "said", "q", "ref", "try", "limits"].map((id) =>
  document.getElementById(id),
);
const megabytes = (bytes) => (bytes / 1e6).toFixed(1);

let versions = [];
let version = null;
let data = null;
let map = null;
/** The functions clicked through, a caller before what it calls, and which of them is shown. */
let state = { trail: [], at: 0 };
let asked = 0;

const place = ({ id, name, file, line }) => ({ id, name, file, line });
/** The trail that the browser kept with the address. Its numbers fit only the same map. */
const kept = () => (map && history.state?.map === map.sha256 ? history.state : { trail: [], at: 0 });

function tell(text) {
  about.textContent = text;
  said.textContent = text;
}

function failed(text) {
  tell(text);
  again.hidden = false;
}

/** Loads the list of versions and the map that the address names. */
async function start() {
  again.hidden = true;
  tell("Loading the list of versions");
  try {
    versions = await published();
  } catch {
    return failed("The list of versions did not load: GitHub can't be reached.");
  }
  refs.replaceChildren(...versions.map(({ name }) => h("option", {}, name)));
  await open();
}

/** Loads the version that the address names and shows what else is in it. */
async function open() {
  const { ref } = target();
  const named = find(versions, ref);
  version = named ?? versions[0];
  refs.selectedIndex = versions.indexOf(version);
  data?.close();
  map = null;
  stage.replaceChildren();
  for (const part of [again, tries, nav, limits]) part.hidden = true;
  tell(`Loading the map of ${version.name}`);
  data = connect(({ progress, total }) => {
    const of = total ? ` of ${megabytes(total)}` : "";
    about.textContent = progress === total ? `Reading the map of ${version.name}` : `Loading the map of ${version.name}: ${megabytes(progress)}${of} MB`;
  });
  try {
    map = await data.ask("load", { ...version, urls: versions.map(({ url }) => url) });
  } catch (error) {
    return failed(`The map of ${version.name} did not load: ${error.message}.`);
  }
  Object.assign(where, { commit: map.commit, ref: version.name === "master" ? "" : version.name });
  describe(named ? "" : `There is no map of ${ref}, this is ${version.name}. `);
  state = kept();
  await route(false);
  // Somebody can type before the map is here.
  if (document.activeElement === input) input.dispatchEvent(new Event("input"));
}

/** What the page says about the map itself. */
function describe(note) {
  const counts = [plural(map.functions, "function"), plural(map.calls, "call"), map.hasValues && plural(map.fields, "field"), plural(map.locks, "lock")];
  about.textContent = `${note}${version.name} · ${map.commit.slice(0, 12)} · committed ${map.date.slice(0, 10)} · ${counts.filter(Boolean).join(", ")} · sha256:${map.sha256.slice(0, 16)}`;
  bind("crates.count", String(map.crates.length));
  bind("crates.names", map.crates.join(", "));
  show("fields", map.hasValues);
  input.placeholder = map.examples[0]?.name.split("::").at(-1) ?? "";
  tries.replaceChildren("Try ", ...map.examples.map((fn) => fnLink(fn, "jump", "")), h("a", { href: locksHash(), "data-kind": "locks" }, "all locks"));
  tries.hidden = limits.hidden = false;
}

const missing = (name, why = "") => ({ kind: "missing", name, text: `The map of this version has no ${name}.${why}` });

async function findFn({ fn, file, line }) {
  const here = state.trail[state.at];
  if (here?.name === fn && here.file === file && String(here.line) === line) return data.ask("fn", here.id);
  const found = await data.ask("resolve", { name: fn, file });
  const exact = found.filter((known) => String(known.line) === line);
  const [only, another] = exact.length ? exact : found;
  if (only && !another) return data.ask("fn", only.id);
  if (found.length) return { kind: "choice", name: fn, title: `${fn} fits ${plural(found.length, "function")}`, found };
  // One with the same name in another file can be another function, so it is only offered.
  const others = file ? await data.ask("resolve", { name: fn }) : [];
  if (others.length) return { kind: "choice", name: fn, title: `No ${fn} in ${file}. The same name is in ${plural(others.length, "other place")}`, found: others };
  return missing(fn, " It can be new, written by a macro, a test, or outside the crates of the map. A function with the same last name can be another one.");
}

/** What the address names, as the worker finds it. */
async function look() {
  const { fn, field, lock, locks, file, line } = target();
  if (fn !== undefined) return findFn({ fn, file, line });
  if (field !== undefined) {
    const [found] = await data.ask("resolveField", { name: field, file });
    if (found) return data.ask("field", found.id);
    return map.hasValues ? missing(field) : { kind: "missing", name: field, text: "The map of this version has no fields yet." };
  }
  if (lock !== undefined) {
    const view = await data.ask("lock", lock);
    return view.calls || view.closures ? view : missing(lock);
  }
  const example = map.examples.at(-1);
  if (locks !== undefined || !example) return data.ask("locks");
  return { ...(await data.ask("fn", example.id)), example: true };
}

/** Puts what the address names on the page. `moved` says that somebody asked for it. */
async function route(moved = true) {
  if (!map) return;
  const mine = ++asked;
  const view = await look();
  // The last click wins, also if an earlier answer comes later.
  if (mine !== asked) return;
  if (view.kind !== "fn") state = { trail: [], at: 0 };
  else if (state.trail[state.at]?.id !== view.id) state = { trail: [place(view)], at: 0 };
  const hops = state.trail.length > 1 ? await data.ask("hops", state.trail.map(({ id }) => id)) : [];
  if (mine !== asked) return;
  draw(stage, view);
  if (view.example) stage.prepend(h("p", { class: "note" }, "An example picked from the map. Click a name to put it in the middle."));
  drawTrail(nav, state, hops);
  document.title = `${view.name} · pumpkin-call`;
  said.textContent = view.kind === "fn" ? `${view.name}: ${plural(view.callers.functions, "caller")}, ${plural(view.callees.rows.length, "callee")}` : view.name;
  if (!moved) return;
  const top = nav.hidden ? stage : nav;
  if (top.getBoundingClientRect().top < 0) top.scrollIntoView();
  stage.querySelector('[tabindex="-1"]')?.focus({ preventScroll: true });
}

/** Goes to `address`. A function moves the trail: `how` is caller, callee, trail or jump. */
function go(address, fn, how, at) {
  const { trail, at: now } = state;
  if (how === "trail") state = { trail, at: Number(at) };
  else if (fn && how === "callee") state = { trail: [...trail.slice(0, now + 1), fn], at: Math.min(now + 1, trail.length) };
  else if (fn && how === "caller") state = { trail: [fn, ...trail.slice(now)], at: 0 };
  else state = { trail: fn ? [fn] : [], at: 0 };
  history.pushState({ ...state, map: map.sha256 }, "", address);
  return route();
}

function follow(link) {
  const { fn: name, file, line } = target(link.hash);
  const { kind, id, how, at } = link.dataset;
  go(link.hash, kind === "fn" ? { id: Number(id), name, file, line: Number(line) } : null, how, at);
}

/** Up and down along a side, left and right between the sides and the middle. */
function arrows(event) {
  if (event.target.tagName === "INPUT" || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
  const row = event.target.closest(".row");
  const side = event.target.closest(".side");
  const middle = event.target.closest(".focus");
  const first = (name) => stage.querySelector(`.${name} .row :is(a, summary)`);
  const next = {
    ArrowDown: row?.nextElementSibling?.querySelector("a, summary"),
    ArrowUp: row?.previousElementSibling?.querySelector("a, summary"),
    ArrowLeft: side?.classList.contains("to") ? stage.querySelector(".focus") : middle && first("from"),
    ArrowRight: side?.classList.contains("from") ? stage.querySelector(".focus") : middle && first("to"),
  }[event.key];
  if (!next) return;
  event.preventDefault();
  next.focus();
}

document.addEventListener("click", (event) => {
  const link = event.target.closest("a[data-kind]");
  if (!link || !map || event.metaKey || event.ctrlKey || event.shiftKey || event.button) return;
  event.preventDefault();
  follow(link);
});
document.addEventListener("keydown", (event) => {
  if (event.key !== "/" || event.ctrlKey || event.metaKey || /^(INPUT|SELECT|TEXTAREA)$/.test(document.activeElement.tagName)) return;
  event.preventDefault();
  input.focus();
});
stage.addEventListener("keydown", arrows);
addEventListener("popstate", () => {
  if (!versions.length) return;
  if ((find(versions, target().ref) ?? versions[0]) !== version) return open();
  state = kept();
  route();
});
document.getElementById("ask").addEventListener("submit", (event) => event.preventDefault());
again.addEventListener("click", start);
refs.addEventListener("change", () => {
  const { name } = versions[refs.selectedIndex];
  where.ref = name === "master" ? "" : name;
  history.pushState(null, "", sameHash());
  open();
});

combobox(
  input,
  document.getElementById("found"),
  (text) => (map ? data.ask("search", text) : null),
  (found) => {
    if (found.kind === "fn") go(fnHash(found), place(found), "jump");
    else go(found.kind === "field" ? fieldHash(found) : lockHash(found.name), null, "jump");
  },
);

start();
