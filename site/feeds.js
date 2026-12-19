// Fetches the data behind the page: each source at its own pace, and only while somebody looks.

const PUBLISHED = "https://raw.githubusercontent.com/qhashofficial/pumpkin-codegraph";
// Without an account GitHub answers 60 requests an hour for each IP address.
const GITHUB = "https://api.github.com/repos";
const RUNS = `${GITHUB}/qhashofficial/pumpkin-codegraph/actions`;
const serverStatus = (endpoint) => endpoint.replace(/\/v1$/, "/status.json");

const MINUTE = 60;
// Below this many requests left the page stops following a build step by step.
const RESERVE = 20;
// What the browser remembers, so that a reload costs no request.
const REMEMBERED = ["commits", "runs", "jobs"];
const KEY = "pumpkin-codegraph";

const seconds = () => Date.now() / 1000;

/**
 * Calls `changed` with the feeds after every answer and at least every five seconds, once the
 * two published files are here or known to be missing. A feed has `data`, undefined
 * before the first answer and null if there is no such file, `at`, the time of that data,
 * `before`, the data of the answer before it, and `silent` if the last request failed.
 */
export function follow(endpoint, changed) {
  const { limit, ...remembered } = recall();
  const feeds = { index: {}, status: {}, server: {}, commits: {}, runs: {}, jobs: {}, ...remembered, limit };
  const tried = {};
  let left = Infinity;

  const newestRun = () => feeds.runs.data?.[0];
  const running = () => newestRun()?.status !== undefined && newestRun().status !== "completed";

  const sources = {
    index: { url: () => `${PUBLISHED}/data/index.json`, every: () => 5 * MINUTE },
    status: { url: () => `${PUBLISHED}/status/status.json`, every: () => 5 * MINUTE },
    commits: {
      url: () => `${GITHUB}/Pumpkin-MC/Pumpkin/commits?sha=master&per_page=10`,
      every: () => 5 * MINUTE,
      pick: (list) =>
        list.map(({ sha, commit }) => ({
          commit: sha,
          date: commit.committer.date,
          subject: commit.message.split("\n", 1)[0],
        })),
    },
    runs: {
      url: () => `${RUNS}/workflows/index.yml/runs?per_page=10`,
      every: () => (running() && left > RESERVE ? MINUTE : 5 * MINUTE),
      pick: ({ workflow_runs }) =>
        workflow_runs.map(({ id, run_number, status, conclusion, run_started_at }) => ({
          workflow: "Index",
          number: run_number,
          id,
          status,
          conclusion,
          started_at: run_started_at,
        })),
    },
    // Only a build that runs or failed is worth a look at its steps.
    jobs: {
      url: () => {
        const run = newestRun();
        const known = feeds.jobs.data?.run === run?.id && feeds.jobs.data?.status === "completed";
        return run && run.conclusion !== "success" && !known ? `${RUNS}/runs/${run.id}/jobs` : null;
      },
      every: () => (left > RESERVE ? MINUTE : 5 * MINUTE),
      pick: ({ jobs }) => ({
        run: newestRun().id,
        status: newestRun().status,
        jobs: jobs.map(({ name, status, conclusion, steps }) => ({
          name,
          status,
          failed: conclusion === "failure" ? (steps.find((step) => step.conclusion === "failure")?.name ?? name) : null,
        })),
      }),
    },
    server: {
      url: () => (endpoint ? serverStatus(endpoint) : null),
      every: () => (feeds.server.silent ? MINUTE : 15),
    },
  };

  async function refresh(name) {
    const { url, every, pick = (data) => data } = sources[name];
    const address = url();
    const now = seconds();
    const github = address?.startsWith(GITHUB);
    // An answer from an earlier visit counts as a try.
    const last = Math.max(tried[name] ?? 0, feeds[name].at ?? 0);
    if (!address || now - last < every() || (github && now < feeds.limit)) return;
    tried[name] = now;
    const feed = feeds[name];
    try {
      const response = await fetch(address, { signal: AbortSignal.timeout(10_000) });
      if (github) {
        left = Number(response.headers.get("x-ratelimit-remaining") ?? left);
        if ([403, 429].includes(response.status)) {
          feeds.limit = Number(response.headers.get("x-ratelimit-reset")) || now + 10 * MINUTE;
        }
      }
      if (!response.ok && response.status !== 404) throw new Error(`${address}: ${response.status}`);
      const data = response.ok ? pick(await response.json()) : null;
      feeds[name] = { data, at: now, before: feed.data };
    } catch {
      feeds[name] = { ...feed, silent: true };
    }
  }

  const answered = ({ data, silent }) => data !== undefined || silent;
  function tell() {
    if (answered(feeds.index) && answered(feeds.status)) changed(feeds, seconds());
  }

  async function round() {
    if (document.hidden) return;
    const look = (name) => refresh(name).then(tell);
    // The jobs depend on the runs.
    await Promise.all([
      look("index"),
      look("status"),
      look("server"),
      look("commits"),
      look("runs").then(() => look("jobs")),
    ]);
    remember(feeds);
  }

  document.addEventListener("visibilitychange", round);
  setInterval(round, 5_000);
  round();
}

function recall() {
  try {
    return JSON.parse(localStorage.getItem(KEY)) ?? {};
  } catch {
    return {};
  }
}

function remember(feeds) {
  const kept = { limit: feeds.limit };
  for (const name of REMEMBERED) kept[name] = { data: feeds[name].data, at: feeds[name].at };
  try {
    localStorage.setItem(KEY, JSON.stringify(kept));
  } catch {
    // A browser that keeps nothing asks again after a reload.
  }
}
