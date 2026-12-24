// The search box: what fits is listed while somebody types, and the keyboard works as on any combobox.

import { h } from "./view.js";

const NOTHING = "Nothing in the map fits. It can be new, written by a macro, a test, or outside the crates of the map.";

/** `ask(text)` finds, or gives nothing while there is no map. `pick(target)` opens what was chosen. */
export function combobox(input, found, ask, pick) {
  let options = [];
  let active = -1;
  let asked = 0;

  const mark = (at) => {
    active = at;
    options.forEach((option, place) => option.element.setAttribute("aria-selected", String(place === at)));
    if (at < 0) return input.removeAttribute("aria-activedescendant");
    input.setAttribute("aria-activedescendant", options[at].element.id);
    options[at].element.scrollIntoView({ block: "nearest" });
  };
  const close = () => {
    asked += 1;
    found.hidden = true;
    input.setAttribute("aria-expanded", "false");
    mark(-1);
  };
  const choose = (option) => {
    input.value = option.target.name;
    close();
    pick(option.target);
  };

  function show(result, heading) {
    options = [];
    const option = (target, tone, place) => {
      const element = h("li", { role: "option", id: `found-${options.length}`, "aria-selected": "false" }, h("b", { class: tone }, target.name), place && h("span", {}, place));
      options.push({ element, target });
      return element;
    };
    const group = (title, count, rows) => (rows.length ? [h("li", { class: "group", role: "presentation" }, count > rows.length ? `${title}, ${rows.length} of ${count.toLocaleString("en")}` : title), ...rows] : []);
    const [functions, fields, locks] = result.counts;
    found.replaceChildren(
      ...group(heading ?? "Functions", functions, result.functions.map((fn) => option({ kind: "fn", ...fn }, "", `${fn.file}:${fn.line}`))),
      ...group("Fields", fields, result.fields.map((field) => option({ kind: "field", ...field }, "field", `${field.file}:${field.line}`))),
      ...group("Locks", locks, result.locks.map((name) => option({ kind: "lock", name }, "lock", ""))),
    );
    if (!options.length) found.replaceChildren(h("li", { class: "none" }, NOTHING));
    found.hidden = false;
    input.setAttribute("aria-expanded", "true");
    mark(-1);
  }

  async function fill() {
    const text = input.value.trim();
    const mine = ++asked;
    if (!text) return close();
    let result = await ask(text);
    let heading;
    if (!result) return;
    // A path that fits nothing is not replaced by a function that only shares its last name.
    if (!result.counts.some(Boolean) && text.includes("::")) {
      result = await ask(text.split("::").at(-1));
      heading = `No ${text}. Others with that last name`;
    }
    if (mine === asked) show(result, heading);
  }

  input.addEventListener("input", fill);
  input.addEventListener("focus", () => input.value.trim() && found.hidden && fill());
  input.addEventListener("blur", close);
  // A click in the list leaves the cursor in the box, so the list is still there when it ends.
  found.addEventListener("mousedown", (event) => event.preventDefault());
  input.addEventListener("keydown", (event) => {
    if (event.key === "Escape") return close();
    if (found.hidden && ["ArrowDown", "Enter"].includes(event.key)) return fill();
    if (found.hidden || !options.length) return;
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step) {
      event.preventDefault();
      mark((active + step + options.length) % options.length);
    }
    if (event.key !== "Enter") return;
    event.preventDefault();
    const text = input.value.trim().toLowerCase();
    const name = options[0].target.name.toLowerCase();
    const exact = name === text || name.endsWith(`::${text}`) || name.endsWith(`.${text}`);
    // Enter opens the first one only if it is what was typed. Otherwise it marks it first.
    if (active >= 0 || exact || options.length === 1) choose(options[Math.max(active, 0)]);
    else mark(0);
  });
  found.addEventListener("click", (event) => {
    const element = event.target.closest('[role="option"]');
    const option = options.find((known) => known.element === element);
    if (option) choose(option);
  });
}
