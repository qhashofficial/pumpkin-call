// Keeps a page up to date: the verdict, which Home and Status share, and what each adds to it.

import { bind, mark, show } from "./dom.js";
import { follow } from "./feeds.js";
import { endpoint } from "./page.js";
import { describe } from "./status.js";

const clock = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit" });

export function live(render) {
  bind("verdict.title", "Looking…");
  show("live");
  follow(endpoint, (feeds, now) => {
    try {
      update(render, feeds, now);
    } catch (error) {
      // A file in a shape this page does not know is as good as none.
      console.error(error);
      update(render, { index: {}, status: {}, server: {}, commits: {}, runs: {}, jobs: {} }, now);
    }
  });
}

function update(render, feeds, now) {
  const view = describe(feeds, endpoint, now);
  mark("verdict", view.verdict.state);
  bind("verdict.title", view.verdict.title);
  bind("verdict.detail", view.verdict.detail);
  bind(
    "limit",
    view.limit
      ? `GitHub's hourly limit for your address is used up. Commits and runs stay as they were until ${clock.format(view.limit * 1000)}.`
      : "",
  );
  render(feeds, view, now);
}
