// The trail of functions that were clicked through, and what each of them has locked where it
// calls the next one. It adds nothing up that the map does not say.

import { fnLink, h, list, lockLink, span } from "./view.js";

function along(hops) {
  const steps = new Map();
  hops.forEach((hop, at) => {
    for (const lock of hop.locks) steps.set(lock, [...(steps.get(lock) ?? []), at + 1]);
  });
  const lines = hops.map((hop) =>
    h(
      "li",
      {},
      h("code", {}, hop.from.name),
      hop.passed ? " passes on " : " calls ",
      h("code", {}, hop.to.name),
      ` at ${span(hop.lines)}`,
      hop.locks.length
        ? [" and holds ", list(hop.locks.map(lockLink)), hop.locked < hop.calls ? ` at ${hop.locked} of ${hop.calls} calls` : ""]
        : " with nothing locked",
      hop.around.length > 0 && [", in a closure passed on while holding ", list(hop.around.map(lockLink))],
      hop.task && ", in a task of its own",
      hop.possible && ", possibly: through a trait or a type parameter",
    ),
  );
  const twice = [...steps]
    .filter(([, at]) => at.length > 1)
    .map(([lock, at]) => h("p", {}, lockLink(lock), ` is held at steps ${at.join(" and ")}. The map can't tell whether that is one lock or two of the same type.`));
  const apart = hops.flatMap((hop, at) => (hop.task || hop.passed ? [at + 1] : []));
  const title = steps.size ? `Locked along this trail: ${[...steps.keys()].join(", ")}` : "Nothing is locked along this trail";
  return h(
    "details",
    { class: "along small", open: steps.size > 0 },
    h("summary", {}, title),
    h("ol", {}, lines),
    twice,
    apart.length > 0 && h("p", {}, `Step ${apart.join(", ")} runs apart from the steps before it, so what those hold can be released by then.`),
    h("p", { class: "note" }, "Each line is what that function itself holds at the call. Callers above the first function are not counted, and the map finds no deadlocks."),
  );
}

/** Shows the trail once it has two functions. `at` is the one in the middle of the map. */
export function drawTrail(nav, { trail, at }, hops) {
  nav.hidden = trail.length < 2;
  if (nav.hidden) return nav.replaceChildren();
  const chips = trail.map((fn, place) => {
    const link = fnLink(fn, "trail", "");
    link.dataset.at = place;
    if (place === at) link.setAttribute("aria-current", "true");
    return h("li", {}, link);
  });
  nav.replaceChildren(h("ol", { class: "chips" }, chips), along(hops));
}
