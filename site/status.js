// Decides what the page says about the data. It fetches nothing and never touches the page.

const HOUR = 60 * 60;
// The server starts the jobs on GitHub every 15 minutes. This long without one means they stopped.
const LATE = 2 * HOUR;
// The step of the index workflow in which the checks run, at the end of the build.
const CHECKS = "Update it";

const DIFFERENCES = {
  version: "It runs a version that is not among the releases.",
  tools: "Its tools or its instructions are not the published ones.",
  data: "Its maps are not the published ones.",
  answers: "Some answers are not the ones a local copy gives.",
};

const digits = new Intl.NumberFormat("en");
const day = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short" });
const count = (number, word) => `${digits.format(number)} ${word}${number === 1 ? "" : "s"}`;
const unix = (date) => Date.parse(date) / 1000;

export const short = (commit) => commit.slice(0, 7);
/** The name of a job or of its step, which can have a whole commit in it. */
const brief = (name) => name.replace(/\b[0-9a-f]{40}\b/g, short);

/** The time since `time` in words, such as "3 hours". Both times are in seconds. */
function since(time, now) {
  for (const [unit, size] of [["day", 24 * HOUR], ["hour", HOUR], ["minute", 60]]) {
    const number = Math.floor((now - time) / size);
    if (number > 0) return count(number, unit);
  }
  return "less than a minute";
}

export const ago = (time, now) => (now - time < 60 ? "just now" : `${since(time, now)} ago`);

/**
 * The way of a commit in six steps, and a verdict on all of them. `feeds` is what feeds.js
 * collects, `endpoint` the address or null, `now` is in seconds.
 *
 * A step has a `state` (ok, busy, warn, bad or off), a `value`, a `note`, and `at`, the time
 * this was true. `silent` means that its source does not answer any more. A `problem` is what
 * the verdict says about it, and `log` the id of the run to blame.
 */
export function describe(feeds, endpoint, now) {
  const index = feeds.index.data;
  const status = feeds.status.data;
  const checks = status && now - status.checked_at <= LATE ? status : null;

  const newest = newestCommit(feeds, index, status);
  const run = newestRun(feeds, status);
  const jobs = run && feeds.jobs.data?.run === run.id ? feeds.jobs.data.jobs : [];

  const steps = {
    commit: commit(newest, now),
    build: build(run, jobs, now),
    check: check(run, jobs, index),
    map: map(feeds, newest, checks, jobs, now),
    server: server(feeds, endpoint, checks, now),
    agents: agents(feeds, endpoint),
  };
  return { steps, verdict: verdict(steps, status, now), limit: feeds.limit > now ? feeds.limit : null };
}

/** The newest commit of Pumpkin, from the source that looked last. */
function newestCommit({ commits, index: published }, index, status) {
  const known = [];
  if (commits.data) known.push({ ...commits.data[0], at: commits.at, silent: commits.silent });
  if (index) {
    const { commit, commit_date, indexed_at } = index.master;
    const at = status?.index.pumpkin === commit ? status.checked_at : indexed_at;
    known.push({ commit, date: commit_date, at, silent: published.silent });
  }
  if (status?.index.behind_since) {
    const { pumpkin, behind_since } = status.index;
    known.push({ commit: pumpkin, date: behind_since * 1000, at: status.checked_at });
  }
  return known.toSorted((a, b) => b.at - a.at)[0];
}

/** The newest run of the index workflow, from GitHub or from the last probe. */
function newestRun({ runs }, status) {
  const probed = status?.runs.find(({ workflow }) => workflow === "Index");
  if (runs.data?.length && !(runs.silent && status?.checked_at > runs.at)) {
    return { ...runs.data[0], at: runs.at, silent: runs.silent };
  }
  return probed && { ...probed, status: "completed", at: status.checked_at };
}

function commit(newest, now) {
  if (!newest) return { state: "off", value: "Unknown" };
  const { commit, date, at, silent } = newest;
  return { state: "ok", commit, value: short(commit), note: `Merged ${ago(new Date(date).getTime() / 1000, now)}`, at, silent };
}

function build(run, jobs, now) {
  if (!run) return { state: "off", value: "Unknown" };
  const { id, number, at, silent } = run;
  const when = ago(unix(run.started_at), now);
  const step = { run: id, note: `Run #${number}, ${when}`, at, silent };
  if (run.status !== "completed") {
    const job = jobs.find(({ status }) => status === "in_progress");
    if (jobs.some(({ name, status }) => name === "Build the graphs" && status === "completed")) {
      return { ...step, state: "ok", value: "Done" };
    }
    return { ...step, state: "busy", value: "Running", note: `${brief(job?.name ?? "Starting")}, began ${when}` };
  }
  const failed = jobs.find(({ failed }) => failed)?.failed;
  if (run.conclusion === "success" || failed === CHECKS) {
    if (at - unix(run.started_at) <= LATE) return { ...step, state: "ok", value: "Done" };
    return {
      ...step,
      state: "warn",
      value: "No new run",
      problem: { title: "GitHub has stopped building", detail: `The last run began ${when}.` },
    };
  }
  if (run.conclusion === "cancelled") return { ...step, state: "off", value: "Cancelled" };
  return {
    ...step,
    state: "bad",
    value: "Failed",
    note: failed ? `At “${brief(failed)}”, ${when}` : `Run #${number}, ${when}`,
    log: id,
    problem: { title: "The last build failed", detail: "The old map stays online." },
  };
}

function check(run, jobs, index) {
  if (jobs.some(({ failed }) => failed === CHECKS)) {
    return {
      state: "bad",
      value: "Stopped it",
      note: "Nothing was published",
      log: run.id,
      at: run.at,
      silent: run.silent,
      problem: { title: "A new map failed its checks", detail: "Nobody gets it. The old map stays online." },
    };
  }
  if (jobs.some(({ name, status }) => name === "Build the graphs" && status === "in_progress")) {
    return { state: "off", value: "Waiting", note: "For the build", at: run.at, silent: run.silent };
  }
  if (!index) return { state: "off", value: "Unknown" };
  const { event, java_packet, bedrock_packet, wit_function } = index.master.counts;
  const found = [
    count(event, "event"),
    count(java_packet + bedrock_packet, "packet"),
    count(wit_function, "API function"),
  ];
  return { state: "ok", value: "Passed", note: found.join(", "), at: index.master.indexed_at };
}

function map({ index: { data: index, at, silent }, commits }, newest, checks, jobs, now) {
  if (!index) return { state: "off", value: index === null ? "None yet" : "Unknown" };
  const { commit, indexed_at } = index.master;
  const step = { state: "ok", commit, value: short(commit), note: `Published ${ago(indexed_at, now)}`, at, silent };
  if (jobs.some(({ name, status }) => name === "Publish the graphs" && status === "in_progress")) {
    return { ...step, state: "busy", note: "A new one is being published" };
  }
  if (newest.commit === commit) return step;

  // The list has the newest commit first, so the one before ours is the first that is missing.
  const place = commits.data?.findIndex((other) => other.commit === commit) ?? -1;
  const missing = place > 0 ? commits.data[place - 1].date : newest.date;
  const behind = place > 0 ? `${count(place, "commit")} behind` : "Behind Pumpkin";
  const late = checks?.index.commit === commit ? !checks.index.ok : false;
  if (!late && now - new Date(missing).getTime() / 1000 <= LATE) return { ...step, note: `${behind}, catching up` };
  return {
    ...step,
    state: "warn",
    note: `${behind}, ${step.note.toLowerCase()}`,
    problem: { title: "The map is behind Pumpkin", detail: `Answers about master describe ${short(commit)}.` },
  };
}

function online({ server, status }) {
  // A server that answers is online, also before its first check.
  if (server.data) return true;
  return status.data === undefined ? status.silent : Boolean(status.data?.endpoint?.launched);
}

function server(feeds, endpoint, checks, now) {
  const { server: live, index, status } = feeds;
  if (!endpoint || !online(feeds)) {
    return { state: "off", value: "Not online yet", note: "Run the tool yourself until then", at: status.data?.checked_at };
  }
  const probed = checks?.endpoint;
  const step = { at: live.at ?? checks?.checked_at, silent: live.silent };
  if (probed && !probed.ok && !probed.failed.includes("reachable")) {
    const reasons = probed.failed.map((name) => DIFFERENCES[name] ?? name).join(" ");
    return {
      state: "bad",
      value: "Differs",
      note: "It is not the published version",
      at: checks.checked_at,
      problem: { title: "The server differs from the published version", detail: reasons },
    };
  }
  if (live.silent || (!live.data && !probed?.ok)) {
    if (probed?.ok) {
      return {
        ...step,
        state: "warn",
        value: "No answer to you",
        note: `It answered GitHub ${ago(checks.checked_at, now)}`,
        problem: { title: "The server doesn't answer you", detail: `It answered GitHub ${ago(checks.checked_at, now)}.` },
      };
    }
    const lasting = probed ? `For ${since(probed.since, now)}` : "";
    return {
      ...step,
      state: "bad",
      value: "No answer",
      note: lasting,
      problem: { title: "The server doesn't answer", detail: "The tool on your machine still works." },
    };
  }
  const loaded = live.data?.refs.find(({ name }) => name === "master")?.commit;
  const newer = loaded && index.data && loaded !== index.data.master.commit;
  const note = loaded ? `Has ${short(loaded)}${newer ? ", the new map comes next" : ""}` : "";
  return { ...step, state: "ok", value: "Online", note };
}

function agents(feeds, endpoint) {
  const { server: live, status } = feeds;
  if (!endpoint || !online(feeds)) return { state: "off", value: "Not yet", at: status.data?.checked_at };
  const probed = status.data?.endpoint?.server;
  const total = (data) => Object.values(data.calls).reduce((sum, calls) => sum + calls, 0);
  const source = live.data
    ? { calls: total(live.data), started_at: live.data.started_at, at: live.at }
    : probed && { ...probed, at: status.data.checked_at };
  if (!source) return { state: "off", value: "Unknown" };
  const news = live.data && live.before && !live.silent ? source.calls - total(live.before) : 0;
  const from = day.format(new Date(source.started_at * 1000));
  return {
    state: news > 0 ? "busy" : live.silent ? "off" : "ok",
    value: `${digits.format(source.calls)} ${source.calls === 1 ? "time" : "times"}`,
    note: `Since ${from}, our checks included${news > 0 ? `. ${digits.format(news)} just now` : ""}`,
    at: source.at,
    silent: live.silent,
  };
}

function verdict(steps, status, now) {
  // The one that hurts most comes first, because it is the headline.
  const problems = [steps.server, steps.check, steps.build, steps.map]
    .filter(({ problem }) => problem)
    .toSorted((a, b) => (b.state === "bad") - (a.state === "bad"))
    .map(({ state, problem }) => ({ state, ...problem }));
  if (status && now - status.checked_at > LATE) {
    problems.push({ state: "warn", title: "Nobody checks the server", detail: `The last check ran ${ago(status.checked_at, now)}.` });
  }
  if (problems.length > 0) {
    const [first, ...rest] = problems;
    return { ...first, detail: [first.detail, ...rest.map(({ title }) => `${title}.`)].join(" ") };
  }
  if (steps.map.state === "off") {
    return { state: "off", title: "No data right now", detail: "GitHub didn't return the files behind this page." };
  }
  const working = steps.build.state === "busy" || steps.map.state === "busy";
  const detail = working ? "GitHub is at work on the next map." : "";
  if (steps.server.state === "ok") return { state: "ok", title: "Everything works", detail };
  return { state: "ok", title: "The map works", detail: `${detail} The server is not online yet.`.trim() };
}

/** What happened last: commits, the published map and the runs that failed. */
export function events(feeds) {
  const index = feeds.index.data;
  const commits = feeds.commits.data ?? index?.log ?? [];
  const list = commits.map(({ commit, date, subject }) => ({
    time: unix(date),
    // The log in the index has days only.
    dayOnly: date.length === 10,
    what: "Commit",
    text: subject,
    commit,
  }));
  if (index) {
    const { commit, indexed_at } = index.master;
    list.push({ time: indexed_at, what: "Map", text: `Published for ${short(commit)}`, commit });
  }
  const runs = new Map();
  for (const run of [...(feeds.status.data?.runs ?? []), ...(feeds.runs.data ?? [])]) runs.set(run.id, run);
  // Failures in a row are one event.
  const streaks = {};
  for (const { id, workflow, number, conclusion, started_at } of [...runs.values()].toSorted((a, b) => b.id - a.id)) {
    if (conclusion !== "failure") {
      delete streaks[workflow];
    } else if (streaks[workflow]) {
      streaks[workflow].failures += 1;
    } else {
      const what = workflow === "Index" ? "Build" : "Check";
      streaks[workflow] = { time: unix(started_at), what, text: `Run #${number} failed`, run: id, failures: 1 };
      list.push(streaks[workflow]);
    }
  }
  for (const event of list) if (event.failures > 1) event.text += `, ${event.failures} in a row`;
  return list.toSorted((a, b) => b.time - a.time).slice(0, 6);
}
