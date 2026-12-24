// The addresses that the page links to.

const REPOSITORY = "https://github.com/qhashofficial/pumpkin-call";

export const commitUrl = (commit) => `https://github.com/Pumpkin-MC/Pumpkin/commit/${encodeURIComponent(commit)}`;
export const runUrl = (id) => `${REPOSITORY}/actions/runs/${encodeURIComponent(id)}`;

// The addresses of the Map page

/** The commit that its links to the source name, and the version in its addresses, empty for `master`. */
export const where = { ref: "", commit: "" };

export const sourceUrl = (file, line, end) => `https://github.com/Pumpkin-MC/Pumpkin/blob/${where.commit}/${file}#L${line}${end ? `-L${end}` : ""}`;

const readable = (value) => encodeURIComponent(value).replace(/%3A/g, ":").replace(/%2F/g, "/");

function hash(target) {
  const parts = Object.entries({ ...target, ref: where.ref }).filter(([, value]) => value !== undefined && value !== "");
  return `#${parts.map(([name, value]) => `${name}=${readable(String(value))}`).join("&")}`;
}

export const fnHash = ({ name, file, line }) => hash({ fn: name, file, line });
export const fieldHash = ({ name, file }) => hash({ field: name, file });
export const lockHash = (name) => hash({ lock: name });
export const locksHash = () => hash({ locks: 1 });
/** The same place in the version that `where` names. */
export const sameHash = () => hash({ ...target(), ref: undefined });

/** What an address names: { ref, fn | field | lock | locks, file, line }. */
export const target = (address = location.hash) => Object.fromEntries(new URLSearchParams(address.slice(1)));
