// Holds one call map and answers the page's questions about it, so that reading 50 MB of JSON
// never stops the page. A message is { id, op, args }, the answer { id, result } or { id, error }.

import * as lookup from "./lookup.js";

/** The name of the browser's store for maps. Other sites on the same host have their own. */
const STORE = "pumpkin-call-maps";

let ctx = null;

function lost() {
  throw new Error("the connection to GitHub failed");
}

async function download(url) {
  // The store below keeps it, the browser doesn't have to keep it twice.
  const response = await fetch(url, { cache: "no-store" }).catch(lost);
  if (!response.ok) throw new Error(`GitHub answered ${response.status}`);
  const total = Number(response.headers.get("content-length")) || 0;
  const reader = response.body.getReader();
  const chunks = [];
  let got = 0;
  for (;;) {
    const { done, value } = await reader.read().catch(lost);
    if (done) return new Blob(chunks);
    chunks.push(value);
    got += value.length;
    postMessage({ progress: got, total });
  }
}

/** The JSON in `packed` if it has the hash that the index names, or null. */
async function checked(packed, sha256) {
  // A host can also unpack it on the way.
  const head = new Uint8Array(await packed.slice(0, 2).arrayBuffer());
  const gzip = head[0] === 0x1f && head[1] === 0x8b;
  const stream = gzip ? packed.stream().pipeThrough(new DecompressionStream("gzip")) : packed.stream();
  const json = await new Response(stream).arrayBuffer().catch(() => null);
  if (!json) return null;
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", json));
  const hex = Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join("");
  return hex === sha256 ? json : null;
}

/** Reads the map at `url` from the store or from GitHub. The store keeps only maps of `urls`. */
async function load({ url, sha256, urls }) {
  // A browser that keeps nothing downloads the map every time.
  const store = await caches.open(STORE).catch(() => null);
  for (const kept of (await store?.keys()) ?? []) if (!urls.includes(kept.url)) await store.delete(kept);
  const kept = await store?.match(url);
  // A release can get a new map for the same commit.
  let json = kept && (await checked(await kept.blob(), sha256));
  if (!json) {
    const packed = await download(url);
    json = await checked(packed, sha256);
    if (!json) throw new Error("it is not the file that the index names, which can take some minutes after a new one");
    await store?.put(url, new Response(packed)).catch(() => {});
  }
  ctx = lookup.open(await new Response(json).json());
  return { ...lookup.about(ctx), sha256 };
}

onmessage = async ({ data: { id, op, args } }) => {
  try {
    postMessage({ id, result: op === "load" ? await load(...args) : lookup[op](ctx, ...args) });
  } catch (error) {
    postMessage({ id, error: error.message });
  }
};
