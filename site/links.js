// The addresses that the page links to.

const REPOSITORY = "https://github.com/qhashofficial/pumpkin-codegraph";

export const commitUrl = (commit) => `https://github.com/Pumpkin-MC/Pumpkin/commit/${encodeURIComponent(commit)}`;
export const runUrl = (id) => `${REPOSITORY}/actions/runs/${encodeURIComponent(id)}`;
