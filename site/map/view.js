// Draws what the worker found: a function, a field or a lock in the middle and its neighbours
// on both sides. Everything from the map goes in as text.

import { fieldHash, fnHash, lockHash, sourceUrl } from "../links.js";

const SVG = "http://www.w3.org/2000/svg";
/** Lines of a side that are shown at once. */
const PAGE = 30;
/** Lines from which a side gets a filter. */
const MANY = 12;
/** Functions that are listed if an address fits more than one. */
const CHOICES = 60;

export function h(tag, attributes = {}, ...children) {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) {
    if (value !== false && value !== undefined) element.setAttribute(name, value === true ? "" : value);
  }
  element.append(...children.flat(Infinity).filter((child) => child || child === 0));
  return element;
}

export const plural = (count, one) => `${count.toLocaleString("en")} ${one}${count === 1 ? "" : "s"}`;

function drawing(id, name) {
  const svg = document.createElementNS(SVG, "svg");
  const use = document.createElementNS(SVG, "use");
  svg.setAttribute("class", name);
  svg.setAttribute("aria-hidden", "true");
  use.setAttribute("href", `../drawings.svg#${id}`);
  svg.append(use);
  return svg;
}

const sign = (name) => drawing(name, "sign");

/** A name that may break after each `::`. */
const broken = (name) => name.split("::").flatMap((part, at) => (at ? ["::", document.createElement("wbr"), part] : [part]));

/** Links that the page follows itself. `how` says what a function does to the trail. */
export const fnLink = (fn, how = "jump", name = "who") =>
  h("a", { class: name, href: fnHash(fn), "data-kind": "fn", "data-id": fn.id, "data-how": how }, broken(fn.name));
export const fieldLink = (field) =>
  h("a", { class: "field", href: fieldHash(field), "data-kind": "field", "data-id": field.id }, sign("field"), field.name);
export const lockLink = (name) =>
  h("a", { class: "lock", href: lockHash(name), "data-kind": "lock", "data-name": name }, sign("lock"), name);

export const list = (items, between = ", ") => items.flatMap((item, at) => (at ? [between, item] : [item]));
const crate = (file) => /^crates\/([^/]+)\//.exec(file)?.[1] ?? "";
const brief = (file) => (file.includes("src/") ? file.slice(file.lastIndexOf("src/") + 4) : file);
export const span = (lines) => (lines.length > 1 ? `lines ${lines[0]}–${lines.at(-1)}` : `line ${lines[0]}`);

/** The file and the lines of a row, each line a link to the source. */
function where(row, home) {
  const lines = row.lines.length ? row.lines : [row.fn.line];
  const links = lines.slice(0, 4).map((line) => h("a", { href: sourceUrl(row.file, line) }, String(line)));
  const other = crate(row.file) !== crate(home) ? `${crate(row.file)} · ` : "";
  const more = lines.length > 4 ? ` and ${lines.length - 4} more` : "";
  return h("span", { class: "at", title: row.file }, `${other}${brief(row.file)}:`, list(links), more);
}

function line(row, how, home) {
  const held = (locks) => list(locks.map(lockLink));
  const some = row.locked < row.calls ? ` at ${row.locked} of ${row.calls} calls` : "";
  const tags = [
    row.calls > 1 && h("span", {}, `${row.calls} calls`),
    row.from && h("span", {}, `from ${plural(row.from, "function")}`),
    row.certain === false && h("span", {}, row.side ? "possible, it hands the field on" : "possible"),
    row.passed && h("span", {}, "passed on as a value"),
    row.task && h("span", {}, "in a task of its own"),
    row.locks.length > 0 &&
      (how === "callee" ? h("span", {}, "called with ", held(row.locks), " held", some) : h("span", {}, "holds ", held(row.locks), some)),
    row.around.length > 0 && h("span", {}, "in a closure passed on while holding ", held(row.around)),
  ].filter(Boolean);
  const name = row.fn
    ? fnLink(row.fn, how)
    : h(
        "details",
        {},
        h("summary", {}, `one of ${row.many} functions ${row.name}`),
        row.some.map((fn) => fnLink(fn, how, "")),
        row.many > row.some.length && h("span", { class: "at" }, `and ${row.many - row.some.length} more`),
      );
  const state = [row.locks.length || row.around.length ? "locked" : "", row.certain === false ? "possible" : ""];
  return h(
    "li",
    { class: `row ${state.join(" ")}` },
    name,
    where(row, home),
    row.code && h("code", { class: "src", title: row.code }, row.code),
    tags.length > 0 && h("span", { class: "tags" }, tags),
  );
}

/** One side of the map: a title, how much there is, and the rows, thirty at a time. */
function side(place, title, summary, rows, how, home, empty) {
  let shown = PAGE;
  let text = "";
  let lock = null;
  const rowsList = h("ol", { class: "rows" });
  const nothing = h("p", { class: "empty" });
  const more = h("button", { type: "button", class: "more" });
  const filter = rows.length > MANY && h("input", { type: "search", name: `${place}-filter`, placeholder: `Filter ${rows.length}`, "aria-label": `Filter ${title.toLowerCase()}` });
  const locked = rows.filter((row) => row.locks.length || row.around.length).length;
  const chip = locked > 0 && h("button", { type: "button", class: "chip" });
  const holds = (row) => (lock === true ? row.locks.length || row.around.length : row.locks.includes(lock) || row.around.includes(lock));
  const fits = (row) => (!lock || holds(row)) && (!text || `${row.fn?.name ?? row.name} ${row.file}`.toLowerCase().includes(text));
  const fill = () => {
    const fit = rows.filter(fits);
    rowsList.replaceChildren(...fit.slice(0, shown).map((row) => line(row, how, home)));
    more.hidden = fit.length <= shown;
    more.textContent = more.hidden ? "" : `Show ${Math.min(PAGE, fit.length - shown)} more of ${fit.length.toLocaleString("en")}`;
    nothing.hidden = fit.length > 0;
    nothing.textContent = rows.length ? "Nothing fits the filter." : empty;
    if (chip) {
      chip.replaceChildren(sign("lock"), lock && lock !== true ? `Only ${lock}` : `With a lock (${locked})`);
      chip.setAttribute("aria-pressed", String(Boolean(lock)));
      chip.hidden = !lock && locked === rows.length;
    }
  };
  const only = (what) => {
    [lock, shown] = [what, PAGE];
    fill();
  };
  more.addEventListener("click", () => {
    shown += PAGE;
    fill();
  });
  if (filter) {
    filter.addEventListener("input", () => {
      [text, shown] = [filter.value.trim().toLowerCase(), PAGE];
      fill();
    });
  }
  if (chip) chip.addEventListener("click", () => only(lock ? null : true));
  fill();
  const element = h(
    "section",
    { class: `side ${place}`, "aria-labelledby": `${place}-title` },
    h("h2", { id: `${place}-title` }, title),
    h("p", { class: "count" }, summary),
    (filter || chip) && h("div", { class: "tools" }, filter, chip),
    rowsList,
    nothing,
    more,
  );
  return { element, only: (what) => (only(what), element.scrollIntoView({ block: "nearest" })) };
}

const button = (text, act) => {
  const element = h("button", { type: "button", class: "link" }, text);
  element.addEventListener("click", act);
  return element;
};

const around = (focus, from, to) =>
  h("div", { class: "around" }, focus, from.element, drawing("across-1", "vine a"), drawing("across-2", "vine b"), to.element);

const focus = (kind, title, tone, ...rest) =>
  h("article", { class: "focus", tabindex: "-1", "aria-labelledby": "focus-title" }, h("p", { class: "kind" }, kind), h("h2", { id: "focus-title", class: `title ${tone}` }, broken(title)), rest);

const sureness = (all, certain) => `${certain.toLocaleString("en")} certain, ${(all - certain).toLocaleString("en")} possible`;

function drawFn(view) {
  const { callers, callees } = view;
  const older = view.hasPassed ? "" : ", without those that only pass it on";
  const passes = callers.passed ? `, ${callers.passed.toLocaleString("en")} only ${callers.passed === 1 ? "passes" : "pass"} it on` : older;
  const called = callers.places ? `${plural(callers.places, "place")} in ${plural(callers.functions, "function")}: ${sureness(callers.places, callers.certain)}${passes}` : "Nothing in the map calls it.";
  const calls = callees.places ? `${plural(callees.places, "place")}: ${sureness(callees.places, callees.certain)}` : "It calls no function of the map.";
  const from = side("from", "Called from", called, callers.rows, "caller", view.file, "A plugin, a macro or a test can still call it.");
  const to = side("to", "Calls", calls, callees.rows, "callee", view.file, "Calls into the standard library and other crates are not in the map.");
  const holds = view.holds.map((lock) =>
    h(
      "li",
      {},
      lock.closure ? "In a closure passed on while it holds " : "",
      lockLink(lock.name),
      ` at ${lock.calls} of its ${plural(callees.places, "call")}, ${span(lock.lines)}. `,
      button("Show them", () => to.only(lock.name)),
    ),
  );
  const unresolved = view.unresolved.slice(0, 4).map(([at, name]) => `line ${at} ${name ? `\`${name}\`` : "a function pointer or a closure"}`);
  const rest = view.unresolved.length > 4 ? ` and ${view.unresolved.length - 4} more` : "";
  const nothing = callees.places ? "It has nothing locked when it calls a function of the map." : "The map sees a lock only where a function calls another one of the map.";
  const card = focus(
    "function",
    view.name,
    "",
    view.full !== view.name && h("p", { class: "full" }, view.full),
    h("p", { class: "place" }, h("a", { href: sourceUrl(view.file, view.line, view.end) }, `${view.file}:${view.line}-${view.end}`)),
    h(
      "p",
      { class: "jump small" },
      button(plural(callers.functions, "caller"), () => from.element.scrollIntoView()),
      button(plural(callees.rows.length, "callee"), () => to.element.scrollIntoView()),
      view.values?.length > 0 && button(plural(view.values.length, "shared field"), () => document.querySelector(".values").scrollIntoView()),
    ),
    h("h3", {}, "Locks"),
    holds.length ? h("ul", {}, holds) : h("p", { class: "note" }, nothing),
    callers.locked > 0 &&
      h("p", {}, `At ${callers.locked.toLocaleString("en")} of the ${plural(callers.places, "call")} to it the caller has something locked. `, button("Show them", () => from.only(true))),
    unresolved.length > 0 && h("p", { class: "note" }, `${plural(view.unresolved.length, "more call")} here could not be resolved: ${unresolved.join(", ")}${rest}.`),
  );
  return [around(card, from, to), values(view)];
}

/** The fields that the function shares, in the colour of fields. */
function values(view) {
  const section = (...rest) => h("section", { class: "values" }, h("h2", {}, "Who else changes the same fields"), rest);
  if (view.values === null) return section(h("p", { class: "note" }, "The map of this version has no fields yet."));
  if (!view.values.length) return section(h("p", { class: "note" }, "It reads or changes no field that another function changes."));
  const row = (value) => {
    const does = value.through
      ? ["reads it through ", fnLink(value.through, "callee", "")]
      : `${[value.reads && "reads", value.changes ? "changes" : value.can && "can change"].filter(Boolean).join(" and ")} it`;
    const by = value.changers.slice(0, 3).map((changer) => [
      changer.certain ? "" : "possibly ",
      fnLink(changer.fn, "jump", "field"),
      changer.places > 1 ? ` (called from ${changer.places} places)` : "",
    ]);
    const more = value.changers.length > 3 && h("a", { class: "field", href: fieldHash(value), "data-kind": "field", "data-id": value.id }, `${value.changers.length - 3} more`);
    return h("li", { class: "shared" }, h("span", {}, fieldLink(value), h("span", { class: "note" }, " ", does)), h("span", {}, "changed by ", list(by), more && " and ", more));
  };
  const group = (title, rows) => {
    if (!rows.length) return [];
    const shown = h("ul", {}, rows.slice(0, 6).map(row));
    const more = rows.length > 6 && h("button", { type: "button", class: "more" }, `Show ${rows.length - 6} more`);
    if (more) more.addEventListener("click", () => (shown.append(...rows.slice(6).map(row)), more.remove()));
    return [h("p", {}, title), shown, more];
  };
  const reads = view.values.filter((value) => value.reads);
  const writes = view.values.filter((value) => !value.reads);
  return section(
    group(`It reads ${plural(reads.length, "field")} that others change. Those that few places change come first.`, reads),
    group(`It changes ${plural(writes.length, "field")} that others change too.`, writes),
  );
}

function drawField(view) {
  const certain = view.changers.filter((row) => row.certain).length;
  const changed = `${plural(view.changers.length, "function")}: ${sureness(view.changers.length, certain)}`;
  const from = side("from", "Changed in", changed, view.changers, "jump", view.file, "No function of the map changes it.");
  const to = side("to", "Read in", plural(view.readers.length, "function"), view.readers, "jump", view.file, "No function of the map reads it.");
  const card = focus(
    "field",
    view.name,
    "field",
    h("p", { class: "place" }, h("a", { href: sourceUrl(view.file, view.line) }, `${view.file}:${view.line}`)),
    h("p", { class: "note" }, "Fields in types that a macro writes and in statics are not followed."),
  );
  return [around(card, from, to)];
}

function drawLock(view) {
  const from = side("from", "Held in", plural(view.holders.length, "function"), view.holders, "jump", "", "");
  const to = side("to", "Called meanwhile", plural(view.called.length, "function"), view.called, "jump", "", "");
  const card = focus(
    "lock",
    view.name,
    "lock",
    h("p", {}, `Held during ${plural(view.calls, "call")} in ${plural(view.holders.length, "function")}.`),
    h("p", { class: "note" }, "It is named by the type it guards. The map can't tell two locks of this type apart."),
    view.closures > 0 && h("p", { class: "note" }, `${view.closures.toLocaleString("en")} more ${view.closures === 1 ? "call is" : "calls are"} in a closure passed on while it is held.`),
    view.together.length > 0 && h("h3", {}, "Held at the same calls"),
    view.together.length > 0 && h("ul", {}, view.together.slice(0, 8).map((other) => h("li", {}, lockLink(other.name), ` at ${plural(other.calls, "call")}`))),
  );
  return [around(card, from, to)];
}

function drawLocks(view) {
  const rows = view.rows.map((lock) => h("tr", {}, h("td", {}, lockLink(lock.name)), h("td", {}, lock.functions.toLocaleString("en")), h("td", {}, lock.calls.toLocaleString("en"))));
  const head = h("thead", {}, h("tr", {}, h("th", {}, "Lock, by the type it guards"), h("th", {}, "Functions that hold it"), h("th", {}, "Calls meanwhile")));
  return [h("section", { class: "locks narrow" }, h("h2", { id: "focus-title", tabindex: "-1" }, "Locks"), h("table", {}, head, h("tbody", {}, rows)))];
}

/** Functions that an address can mean. */
function drawChoice(view) {
  const rows = view.found.slice(0, CHOICES).map((fn) => h("li", { class: "row" }, fnLink(fn), h("span", { class: "at" }, `${fn.file}:${fn.line}`)));
  const some = view.found.length > rows.length ? `, here are ${rows.length}` : "";
  return [h("section", {}, h("h2", { id: "focus-title", tabindex: "-1" }, view.title, some), h("ol", { class: "rows" }, rows))];
}

const drawMissing = (view) => [h("section", {}, h("h2", { id: "focus-title", tabindex: "-1" }, "Not in the map"), h("p", {}, view.text))];

const KINDS = { fn: drawFn, field: drawField, lock: drawLock, locks: drawLocks, choice: drawChoice, missing: drawMissing };

/** Puts `view` on the stage. */
export function draw(stage, view) {
  stage.replaceChildren(...KINDS[view.kind](view));
}
