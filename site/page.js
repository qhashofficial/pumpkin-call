// What every page needs: the address of the endpoint and buttons that copy.

import { create, show } from "./dom.js";

async function address() {
  try {
    const response = await fetch(new URL("config.json", import.meta.url));
    return (await response.json()).endpoint ?? null;
  } catch {
    return null;
  }
}

/** The address that clients use, or null while there is none. */
export const endpoint = await address();

show("endpoint", Boolean(endpoint));
if (endpoint) {
  for (const code of document.querySelectorAll('[data-if="endpoint"] code')) {
    const place = code.querySelector("span") ?? code;
    place.textContent = place.textContent.replace("{endpoint}", endpoint);
  }
}

for (const pre of document.querySelectorAll("pre:not(.answer)")) {
  const button = create("button", "Copy", { type: "button" });
  button.addEventListener("click", async () => {
    await navigator.clipboard.writeText(pre.querySelector("code").textContent);
    button.textContent = "Copied";
    setTimeout(() => (button.textContent = "Copy"), 2000);
  });
  const block = create("div", "", { class: "block" });
  // A long line scrolls, also with the keyboard.
  pre.tabIndex = 0;
  pre.replaceWith(block);
  block.append(pre, button);
}
