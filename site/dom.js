// Puts values on the page. Everything goes in as text, whoever wrote it.

const all = (selector) => document.querySelectorAll(selector);

/** Sets the text of `name`. Text that stays the same is left alone, so nothing reads it out again. */
export function bind(name, text) {
  for (const element of all(`[data-bind="${name}"]`)) {
    if (element.textContent !== text) element.textContent = text;
  }
}

export function show(name, visible = true) {
  // Drawings have no `hidden` property, only the attribute.
  for (const element of all(`[data-if="${name}"]`)) element.toggleAttribute("hidden", !visible);
}

/** Shows how `name` is: a sign from drawings.svg and a state for the stylesheet. */
export function mark(name, state) {
  for (const element of all(`[data-node="${name}"]`)) {
    if (element.dataset.state === state) continue;
    element.dataset.state = state;
    const sign = element.querySelector(".mark use");
    sign?.setAttribute("href", sign.getAttribute("href").replace(/#.*/, `#${state}`));
  }
}

/** Points the link `name` at `url`. Without one it is plain text. */
export function link(name, url) {
  for (const element of all(`[data-link="${name}"]`)) {
    if (url) element.href = url;
    else element.removeAttribute("href");
  }
}

export function create(tag, text, attributes = {}) {
  const element = document.createElement(tag);
  element.append(text);
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  return element;
}

/** Fills `name` with one `tag` for each list of cells. */
export function fill(name, tag, rows) {
  for (const body of all(`[data-rows="${name}"]`)) {
    while (body.children.length < rows.length) body.append(document.createElement(tag));
    while (body.children.length > rows.length) body.lastElementChild.remove();
    rows.forEach((cells, place) => replace(body.children[place], cells));
  }
  show(name, rows.length > 0);
}

/** Leaves cells that stay the same alone, so a link in them keeps the focus. */
function replace(row, cells) {
  if (row.children.length !== cells.length) return row.replaceChildren(...cells);
  cells.forEach((cell, place) => {
    if (!row.children[place].isEqualNode(cell)) row.children[place].replaceWith(cell);
  });
}
