// The live drawing on Home and the list of events under it.

import { bind, create, fill, link, mark, show } from "./dom.js";
import { commitUrl, runUrl } from "./links.js";
import { live } from "./live.js";
import { ago, events, short } from "./status.js";

const day = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", timeZone: "UTC" });

live((feeds, { steps }, now) => {
  for (const [name, { state, value, note, at, silent, commit, run, log }] of Object.entries(steps)) {
    mark(name, state);
    bind(`${name}.value`, value);
    if (note !== undefined) bind(`${name}.note`, note);
    bind(`${name}.when`, at ? `${silent ? "Last known" : "Checked"} ${ago(at, now)}` : "");
    link(`${name}.url`, commit ? commitUrl(commit) : run ? runUrl(run) : null);
    link(`${name}.log`, log ? runUrl(log) : null);
    show(`${name}.log`, Boolean(log));
  }

  show("steps");
  show("waiting", steps.server.value === "Not online yet");

  fill(
    "events",
    "li",
    events(feeds).map(({ time, dayOnly, what, text, commit, run }) => {
      const date = new Date(time * 1000);
      const when = create("time", dayOnly ? day.format(date) : ago(time, now), { datetime: date.toISOString() });
      const target = run ? create("a", "Read the log", { href: runUrl(run) }) : create("a", short(commit), { href: commitUrl(commit) });
      return [when, create("b", what), create("span", text), target];
    }),
  );
});
