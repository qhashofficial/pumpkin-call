// The details on Status: the checks of the endpoint, the versions and the runs.

import { bind, create, fill, show } from "./dom.js";
import { commitUrl, runUrl } from "./links.js";
import { live } from "./live.js";
import { ago, short } from "./status.js";

const RESULTS = {
  success: ["ok", "Passed"],
  failure: ["bad", "Failed"],
  timed_out: ["bad", "Timed out"],
  cancelled: ["off", "Cancelled"],
};

const digits = new Intl.NumberFormat("en");
const day = new Intl.DateTimeFormat("en-GB", { dateStyle: "medium" });
const minute = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

live(({ index, status }, view, now) => {
  bind("checked", status.data ? `The last check ran ${ago(status.data.checked_at, now)}.` : "");
  if (index.data) versions(index.data);
  if (status.data) runs(status.data.runs);
  if (status.data?.endpoint?.launched) endpoint(status.data.endpoint);
});

function sign(state) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
  use.setAttribute("href", `../drawings.svg#${state}`);
  svg.setAttribute("class", "mark");
  svg.setAttribute("aria-hidden", "true");
  svg.append(use);
  return svg;
}

function versions({ master, releases }) {
  const newest = [{ tag: "master", ...master }, ...releases.toReversed()];
  fill(
    "versions",
    "tr",
    newest.map(({ tag, commit, commit_date, sha256, calls }) => [
      create("th", tag, { scope: "row" }),
      create("td", create("a", short(commit), { href: commitUrl(commit) })),
      create("td", create("time", day.format(new Date(commit_date)), { datetime: commit_date })),
      create("td", calls ? "Yes" : "No"),
      create("td", create("code", sha256), { class: "wide" }),
    ]),
  );
}

function runs(list) {
  fill(
    "runs",
    "tr",
    list.map(({ workflow, number, id, conclusion, started_at }) => {
      const [state, word] = RESULTS[conclusion] ?? ["off", conclusion];
      const result = create("td", sign(state), { "data-state": state });
      result.append(word);
      return [
        create("td", create("a", `${workflow} #${number}`, { href: runUrl(id) })),
        result,
        create("td", create("time", minute.format(new Date(started_at)), { datetime: started_at })),
      ];
    }),
  );
}

function endpoint({ url, latency_ms, tools_hash, failed, answers, days, server }) {
  bind("details.url", url);
  bind("details.latency", latency_ms === null ? "No answer" : `${digits.format(latency_ms)} ms, measured from GitHub Actions`);
  bind("details.tools", !tools_hash ? "Not checked" : failed.includes("tools") ? "Not the published list" : "Same list as the published version");
  bind("details.hash", tools_hash ?? "");
  bind("details.answers", answers ? `${answers.same} of ${answers.asked} are the same as from a local copy` : "Not compared");
  bind(
    "details.server",
    server
      ? `Version ${server.version}, running since ${day.format(new Date(server.started_at * 1000))}, ${digits.format(server.calls)} questions with ours`
      : "Nothing",
  );
  const sum = (key) => digits.format(days.reduce((total, one) => total + one[key], 0));
  bind("details.days", `${sum("passed")} of ${sum("checks")} since ${day.format(new Date(days[0].day))}`);
  fill(
    "days",
    "li",
    days.map(({ day: date, passed, checks }) => {
      const state = passed === checks ? "ok" : "bad";
      const text = `${day.format(new Date(date))}: ${passed} of ${checks} passed`;
      return [create("span", text, { class: "unseen" }), create("span", sign(state), { title: text, "data-state": state })];
    }),
  );
  show("details");
}
