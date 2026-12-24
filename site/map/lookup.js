// What the page asks a call map. Pure functions over the published file, so they run in the
// worker and in tests. The rules follow src/calls/answer.rs and src/calls/shared.rs.

const READS = "<";
const CHANGES = "=";
/** The most lines of a function that only gets or sets something for its caller. */
const HELPER = 12;
/** The formats of a map that can be read: the newest, without fields, and also without functions that are only passed on. */
const [NEWEST, WITHOUT_FIELDS, WITHOUT_PASSED] = ["4", "3", "2"];

/** `<Type as Trait>::function` as `Type::function`. */
export function short(name) {
  if (!name.startsWith("<")) return name;
  const as = name.indexOf(" as ");
  const end = as < 0 ? -1 : name.indexOf(">::", as);
  return end < 0 ? name : `${name.slice(1, as)}::${name.slice(end + 3)}`;
}

const last = (name) => name.slice(name.lastIndexOf("::") + 2);
const unique = (list) => [...new Set(list)];
const numbers = (list) => unique(list).sort((a, b) => a - b);

/** Reads a map and builds what every question needs. */
export function open(map) {
  if (![NEWEST, WITHOUT_FIELDS, WITHOUT_PASSED].includes(map.schema)) throw new Error("this page is older than the map, so reload it");
  const { definitions: D, sites: S, values: V = [] } = map;
  const callers = D.map(() => []);
  const callees = D.map(() => []);
  const uses = D.map(() => []);
  const locks = new Map();
  S.forEach((site, number) => {
    callees[site.from].push(number);
    for (const to of site.to) callers[to].push(number);
    for (const lock of site.locks) {
      if (!locks.has(lock)) locks.set(lock, []);
      locks.get(lock).push(number);
    }
  });
  V.forEach((value, number) => {
    for (const [of, line, how] of value.uses) uses[of].push([number, line, how]);
  });
  const names = D.map((d) => short(d.name));
  return {
    map, D, S, V, callers, callees, uses, locks, names,
    low: names.map((name) => name.toLowerCase()),
    lowValues: V.map((value) => value.name.toLowerCase()),
    hasValues: map.schema === NEWEST,
    hasPassed: map.schema !== WITHOUT_PASSED,
  };
}

const ref = (ctx, id) => ({ id, name: ctx.names[id], file: ctx.D[id].file, line: ctx.D[id].line });

/** What the page says about the map before anybody asks. */
export function about(ctx) {
  const { map, D, S, V } = ctx;
  return {
    schema: map.schema,
    commit: map.commit,
    date: map.commit_date,
    crates: map.crates,
    functions: D.length,
    calls: S.length,
    fields: V.length,
    locks: ctx.locks.size,
    hasValues: ctx.hasValues,
    hasPassed: ctx.hasPassed,
    examples: examples(ctx),
  };
}

/** Three functions worth a first look, picked by rule: one with locks, one that many call, a small one. */
function examples(ctx) {
  const { S, callers, callees } = ctx;
  let locked = null;
  let popular = null;
  let plain = null;
  const best = { locked: 0, popular: 0, plain: 0 };
  ctx.D.forEach((_, id) => {
    const from = new Set(callers[id].map((s) => S[s].from)).size;
    if (from > best.popular) [best.popular, popular] = [from, id];
    const ins = callers[id].length;
    const outs = callees[id].length;
    // A name from a macro still has its parameters in it.
    if (ins < 3 || ins > 15 || outs < 4 || outs > 20 || ctx.names[id].includes("$")) return;
    const holds = callees[id].filter((s) => S[s].locks.length).length;
    const held = callers[id].filter((s) => S[s].locks.length).length;
    const fields = new Set(ctx.uses[id].map(([value]) => value)).size;
    const score = holds && held ? holds + held + Math.min(fields, 3) : 0;
    if (score > best.locked) [best.locked, locked] = [score, id];
    const calm = holds || held ? 0 : fields + 1;
    if (calm > best.plain) [best.plain, plain] = [calm, id];
  });
  return [plain, popular, locked].filter((id) => id !== null).map((id) => ref(ctx, id));
}

/** Functions, fields and locks that fit what somebody typed, the closest first. */
export function search(ctx, text, limit = 10) {
  const query = text.trim().replace(/^`+|`+$/g, "").replaceAll("r#", "").toLowerCase();
  const none = { functions: [], fields: [], locks: [], counts: [0, 0, 0] };
  if (!query) return none;
  const rank = (name) => {
    if (!name.includes(query)) return -1;
    if (name === query) return 0;
    const before = name[name.length - query.length - 1];
    if (name.endsWith(query) && (before === ":" || before === ".")) return 1;
    return last(name).startsWith(query) ? 2 : 3;
  };
  const functions = [];
  ctx.low.forEach((name, id) => {
    const fit = rank(name);
    if (fit >= 0) functions.push([fit, -ctx.callers[id].length, id]);
  });
  const fields = [];
  const dotted = query.replace("::", ".");
  ctx.lowValues.forEach((name, id) => {
    const at = name.indexOf(dotted);
    if (at >= 0) fields.push([name === dotted ? 0 : name.endsWith(`.${dotted}`) ? 1 : 2, -ctx.V[id].uses.length, id]);
  });
  const locks = [...ctx.locks.keys()].filter((name) => name.toLowerCase().includes(query));
  const order = (a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2];
  return {
    functions: functions.sort(order).slice(0, limit).map(([, , id]) => ({ ...ref(ctx, id), callers: ctx.callers[id].length })),
    fields: fields.sort(order).slice(0, 5).map(([, , id]) => valueRef(ctx, id)),
    locks: locks.sort((a, b) => ctx.locks.get(b).length - ctx.locks.get(a).length).slice(0, 5),
    counts: [functions.length, fields.length, locks.length],
  };
}

/** The functions that a link names. A line only tells apart those with the same name. */
export function resolve(ctx, { name, file }) {
  const ids = [];
  ctx.names.forEach((known, id) => {
    if ((known === name || ctx.D[id].name === name) && (!file || ctx.D[id].file === file)) ids.push(id);
  });
  return ids.map((id) => ref(ctx, id));
}

export function resolveField(ctx, { name, file }) {
  const found = [];
  ctx.V.forEach((value, id) => {
    if (value.name === name && (!file || value.file === file)) found.push(valueRef(ctx, id));
  });
  return found;
}

const valueRef = (ctx, id) => ({ id, name: ctx.V[id].name, file: ctx.V[id].file, line: ctx.V[id].line });

/** One line for the calls that share `key`: what they have in common and where they differ. */
function rows(ctx, sites, key, make) {
  const groups = new Map();
  for (const number of sites) {
    const site = ctx.S[number];
    const of = `${key(site)}|${site.certain}|${site.passed ?? false}`;
    if (!groups.has(of)) groups.set(of, []);
    groups.get(of).push(site);
  }
  return [...groups.values()].map((group) => {
    const first = group.reduce((a, b) => (b.line < a.line ? b : a));
    return {
      ...make(first),
      file: first.file,
      lines: numbers(group.map((site) => site.line)),
      code: first.code,
      certain: first.certain,
      passed: first.passed ?? false,
      task: group.some((site) => site.task),
      calls: group.length,
      locks: unique(group.flatMap((site) => site.locks)).sort(),
      locked: group.filter((site) => site.locks.length).length,
      around: unique(group.flatMap((site) => site.around ?? [])).sort(),
    };
  });
}

const counts = (ctx, sites) => {
  const all = sites.map((number) => ctx.S[number]);
  return {
    places: all.length,
    functions: new Set(all.map((site) => site.from)).size,
    certain: all.filter((site) => site.certain).length,
    passed: all.filter((site) => site.passed).length,
    locked: all.filter((site) => site.locks.length).length,
  };
};

/** A function with its callers, its calls, its locks and the fields it shares. */
export function fn(ctx, id) {
  const { D, S } = ctx;
  const d = D[id];
  const callers = rows(ctx, ctx.callers[id], (site) => site.from, (site) => ({ fn: ref(ctx, site.from) }));
  const near = (row) => row.file === d.file;
  callers.sort((a, b) => b.certain - a.certain || near(a) - near(b) || a.file.localeCompare(b.file) || a.lines[0] - b.lines[0]);
  const callees = rows(ctx, ctx.callees[id], (site) => site.to.join(), (site) =>
    site.to.length === 1
      ? { fn: ref(ctx, site.to[0]) }
      : { many: site.to.length, name: last(ctx.names[site.to[0]]), some: site.to.slice(0, 40).map((to) => ref(ctx, to)) },
  );
  callees.sort((a, b) => a.lines[0] - b.lines[0]);
  const held = new Map();
  for (const number of ctx.callees[id]) {
    for (const [lock, closure] of [...S[number].locks.map((l) => [l, false]), ...(S[number].around ?? []).map((l) => [l, true])]) {
      const of = `${lock}|${closure}`;
      if (!held.has(of)) held.set(of, { name: lock, closure, lines: [] });
      held.get(of).lines.push(S[number].line);
    }
  }
  return {
    kind: "fn",
    ...ref(ctx, id),
    full: d.name,
    end: d.end,
    callers: { ...counts(ctx, ctx.callers[id]), rows: callers },
    callees: { ...counts(ctx, ctx.callees[id]), rows: callees },
    holds: [...held.values()].map((lock) => ({ ...lock, calls: lock.lines.length, lines: numbers(lock.lines) })),
    unresolved: d.unresolved ?? [],
    hasPassed: ctx.hasPassed,
    values: ctx.hasValues ? shared(ctx, id) : null,
  };
}

const small = (ctx, id) => ctx.D[id].end - ctx.D[id].line < HELPER;

/** The fields that a function uses and others change. Those that few places change come first. */
function shared(ctx, id) {
  const { S, V } = ctx;
  const mine = new Map();
  for (const [value, , how] of ctx.uses[id]) {
    if (!mine.has(value)) mine.set(value, { reads: false, changes: false, can: false, through: null });
    const does = mine.get(value);
    if (how === READS) does.reads = true;
    else if (how === CHANGES) does.changes = true;
    else does.can = true;
  }
  for (const number of ctx.callees[id]) {
    const site = S[number];
    const to = site.to[0];
    if (!site.certain || site.passed || !small(ctx, to)) continue;
    for (const [value, , how] of ctx.uses[to]) {
      if (how !== READS) continue;
      if (!mine.has(value)) mine.set(value, { reads: true, changes: false, can: false, through: ref(ctx, to) });
      else if (!mine.get(value).reads) Object.assign(mine.get(value), { reads: true, through: ref(ctx, to) });
    }
  }
  const out = [];
  for (const [value, does] of mine) {
    const others = V[value].uses.filter(([of, , how]) => how !== READS && of !== id);
    const places = (of) => (small(ctx, of) || others.length <= 1 ? Math.max(ctx.callers[of].length, 1) : 1);
    const total = others.reduce((sum, [of]) => sum + places(of), 0);
    if (!total) continue;
    const changers = new Map();
    for (const [of, line, how] of others) {
      const known = changers.get(of);
      if (!known) changers.set(of, { fn: ref(ctx, of), line, certain: how === CHANGES, places: places(of) });
      else known.certain ||= how === CHANGES;
    }
    out.push({
      ...valueRef(ctx, value),
      ...does,
      places: total,
      changers: [...changers.values()].sort((a, b) => b.certain - a.certain),
      readers: new Set(V[value].uses.filter(([, , how]) => how === READS).map(([of]) => of)).size,
    });
  }
  return out.sort((a, b) => a.places - b.places || Boolean(a.through) - Boolean(b.through) || a.name.localeCompare(b.name));
}

/** A field with the functions that change it and those that read it. */
export function field(ctx, id) {
  const value = ctx.V[id];
  const by = new Map();
  for (const [of, line, how] of value.uses) {
    const side = how === READS ? "r" : "c";
    const key = `${side}${of}`;
    if (!by.has(key)) by.set(key, { fn: ref(ctx, of), side, lines: [], certain: false });
    const row = by.get(key);
    row.lines.push(line);
    row.certain ||= how !== "?";
  }
  const list = (side) =>
    [...by.values()]
      .filter((row) => row.side === side)
      .map((row) => ({ ...row, file: row.fn.file, lines: numbers(row.lines), locks: [], around: [], code: "" }))
      .sort((a, b) => b.certain - a.certain || a.file.localeCompare(b.file));
  return { kind: "field", ...valueRef(ctx, id), changers: list("c"), readers: list("r") };
}

/** Every lock with how many functions hold it during a call. */
export function locks(ctx) {
  const list = [...ctx.locks].map(([name, sites]) => ({
    name,
    calls: sites.length,
    functions: new Set(sites.map((s) => ctx.S[s].from)).size,
  }));
  return { kind: "locks", name: "Locks", rows: list.sort((a, b) => b.functions - a.functions || a.name.localeCompare(b.name)) };
}

/** A lock with the functions that hold it and what they call meanwhile. */
export function lock(ctx, name) {
  const sites = ctx.locks.get(name) ?? [];
  const holders = rows(ctx, sites, (site) => site.from, (site) => ({ fn: ref(ctx, site.from) }));
  // One line for each holder, whether its calls are certain or not.
  const merged = new Map();
  for (const row of holders) {
    const known = merged.get(row.fn.id);
    if (!known) merged.set(row.fn.id, { ...row, certain: true, passed: false, locks: [], around: [] });
    else Object.assign(known, { calls: known.calls + row.calls, lines: numbers([...known.lines, ...row.lines]) });
  }
  const called = new Map();
  const together = new Map();
  for (const number of sites) {
    const site = ctx.S[number];
    for (const other of site.locks) if (other !== name) together.set(other, (together.get(other) ?? 0) + 1);
    if (site.to.length !== 1 || site.passed) continue;
    const to = site.to[0];
    if (!called.has(to)) called.set(to, { fn: ref(ctx, to), file: ctx.D[to].file, lines: [], calls: 0, from: new Set(), certain: site.certain, locks: [], around: [], code: "" });
    const row = called.get(to);
    row.calls += 1;
    row.from.add(site.from);
  }
  return {
    kind: "lock",
    name,
    calls: sites.length,
    closures: ctx.S.filter((site) => site.around?.includes(name)).length,
    holders: [...merged.values()].sort((a, b) => b.calls - a.calls || a.file.localeCompare(b.file)),
    called: [...called.values()].map((row) => ({ ...row, from: row.from.size })).sort((a, b) => b.calls - a.calls),
    together: [...together].map(([lock, calls]) => ({ name: lock, calls })).sort((a, b) => b.calls - a.calls),
  };
}

/** The calls from each function of a trail to the next one, with what is locked at each. */
export function hops(ctx, ids) {
  return ids.slice(1).map((to, at) => {
    const from = ids[at];
    const sites = ctx.callees[from].map((s) => ctx.S[s]).filter((site) => site.to.includes(to));
    return {
      from: ref(ctx, from),
      to: ref(ctx, to),
      calls: sites.length,
      lines: numbers(sites.map((site) => site.line)),
      locks: unique(sites.flatMap((site) => site.locks)).sort(),
      locked: sites.filter((site) => site.locks.length).length,
      around: unique(sites.flatMap((site) => site.around ?? [])).sort(),
      task: sites.some((site) => site.task),
      passed: sites.length > 0 && sites.every((site) => site.passed),
      possible: sites.length > 0 && sites.every((site) => !site.certain),
    };
  });
}
