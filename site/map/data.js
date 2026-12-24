// Where the maps are, and the page's side of the worker that holds one: a question, a promise.

import { PUBLISHED } from "../feeds.js";

/** The versions with a call map, `master` first and then the newest release. */
export const versions = ({ master, releases }) =>
  [{ tag: "master", ...master }, ...releases.toReversed()]
    .filter(({ calls }) => calls)
    .map(({ tag, commit, calls }) => ({ name: tag, url: `${PUBLISHED}/data/calls/${commit}.json.gz`, sha256: calls }));

/** The version that an address names, by its tag or by the part before the `+`. */
export function find(list, ref) {
  if (!ref) return list[0];
  // An address turns a plus that somebody typed into a space.
  const tag = ref.replaceAll(" ", "+");
  return list.find(({ name }) => name === tag) ?? list.find(({ name }) => name.split("+")[0] === tag);
}

export async function published() {
  const response = await fetch(`${PUBLISHED}/data/index.json`, { cache: "no-cache", signal: AbortSignal.timeout(10_000) });
  if (!response.ok) throw new Error(`index.json: ${response.status}`);
  return versions(await response.json());
}

/** Starts a worker for one map. `progress` hears how much of it has arrived. */
export function connect(progress) {
  const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
  const waiting = new Map();
  let last = 0;
  worker.onmessage = ({ data }) => {
    if ("progress" in data) return progress(data);
    const { resolve, reject } = waiting.get(data.id);
    waiting.delete(data.id);
    if ("error" in data) reject(new Error(data.error));
    else resolve(data.result);
  };
  // Without its own file there is no worker and no answer.
  worker.onerror = () => {
    for (const { reject } of waiting.values()) reject(new Error("a part of this page is missing"));
    waiting.clear();
  };
  return {
    ask: (op, ...args) =>
      new Promise((resolve, reject) => {
        waiting.set(++last, { resolve, reject });
        worker.postMessage({ id: last, op, args });
      }),
    close: () => worker.terminate(),
  };
}
