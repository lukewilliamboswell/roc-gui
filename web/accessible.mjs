// Chromium's own accessibility tree, in the words of `rocGui.spoken()`.

/** What the browser calls the roles that the mirror uses. */
const ROLES = {
  main: "window",
  button: "button",
  checkbox: "checkbox",
  switch: "switch",
  textbox: "textbox",
  slider: "slider",
  separator: "split",
  combobox: "select",
  listbox: "choices",
  menu: "choices",
  option: "option",
  menuitem: "menuitem",
  tablist: "tabs",
  tab: "tab",
  list: "list",
  listitem: "row",
  dialog: "dialog",
  image: "image",
  "graphics-document": "canvas",
  "graphics-object": "shape",
  group: "group",
};
/** Roles whose content is their name. */
const WHOLE = new Set(["button", "menu", "checkbox", "switch", "textbox", "slider", "split", "select", "option", "menuitem", "tab", "image"]);

const escape = (text) => text.replaceAll("\\", "\\\\").replaceAll("\t", "\\t").replaceAll("\n", "\\n");

function role(node, property) {
  if (node.role.value === "group" && property.roledescription === "scroll area") return "scroll";
  if (node.role.value === "button" && property.hasPopup === "menu") return "menu";
  if (node.role.value === "generic" || node.role.value === "none") return undefined;
  return ROLES[node.role.value] ?? node.role.value;
}

/**
 * The tree as assistive technology has it, an element to a line, and the
 * browser's node for each role and name: `{ outline, nodes }`.
 */
export async function accessible(browser) {
  const { nodes } = await browser.send("Accessibility.getFullAXTree");
  const known = new Map(nodes.map((node) => [node.nodeId, node]));
  const lines = [];
  const found = new Map();
  const walk = (node, depth) => {
    if (!node) return;
    const property = Object.fromEntries((node.properties ?? []).map(({ name, value }) => [name, value.value]));
    const inside = (deeper) => node.childIds.forEach((id) => walk(known.get(id), deeper));
    if (node.ignored || node.role.value === "RootWebArea") return inside(depth);
    // The browser's own boxes around text.
    if (node.role.value === "StaticText") {
      lines.push(`${"  ".repeat(depth)}text "${escape(node.name.value)}"`);
      found.set(`text ${node.name.value}`, node);
      return;
    }
    const word = role(node, property);
    if (!word) {
      if (property.focused) lines.push(`${"  ".repeat(depth)}focus is on no control`);
      return inside(depth);
    }
    let line = `${"  ".repeat(depth)}${word} "${escape(node.name?.value ?? "")}"`;
    const value = node.value?.value ?? property.valuetext;
    if (value !== undefined && value !== "") line += ` value=${escape(String(value))}`;
    for (const [name, as] of [
      ["checked", "checked"],
      ["pressed", "pressed"],
      ["selected", "selected"],
      ["expanded", "expanded"],
      ["disabled", "disabled"],
      ["readonly", "read-only"],
      ["focused", "focused"],
    ]) {
      const state = property[name];
      const always = ["checked", "pressed", "selected", "expanded"].includes(name);
      if (state !== undefined && (always || state === true)) line += ` ${as}=${state}`;
    }
    lines.push(line);
    found.set(`${word} ${node.name?.value ?? ""}`, node);
    if (!WHOLE.has(word)) inside(depth + 1);
  };
  walk(nodes[0], 0);
  return { outline: lines.join("\n"), nodes: found };
}

/**
 * What assistive technology does to an element, as the browser carries it
 * out: a click, the focus, or a new value with its event.
 */
const ACTS = {
  click: "function () { this.click(); }",
  focus: "function () { this.focus(); }",
  set: `function (value) {
    this.value = value;
    this.dispatchEvent(new Event("input", { bubbles: true }));
  }`,
};

export async function act(browser, what, role, name, ...args) {
  const node = (await accessible(browser)).nodes.get(`${role} ${name}`);
  if (!node) throw new Error(`the accessibility tree has no ${role} ${JSON.stringify(name)}`);
  await browser.callOn(node, ACTS[what], ...args);
}
