// Drives built counters and galleries in a headless Chromium with real input:
//
//   CHROME=path/to/chrome-headless-shell node web/check.mjs [--webgl] [--shots DIR] SITE...
//
// Each SITE is an output of web/build.mjs for a counter or a gallery example.
// Those of a kind must all end with the same tree, and counters with the same
// work, because the host can't tell one frontend from another. After each step the
// browser's own accessibility tree must be what the view says is in sight.

import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { accessible, act } from "./accessible.mjs";
import { Browser } from "./browser.mjs";
import { serve } from "./serve.mjs";

const { values, positionals: sites } = parseArgs({
  allowPositionals: true,
  options: { webgl: { type: "boolean" }, shots: { type: "string" } },
});
if (!sites.length || !process.env.CHROME) {
  console.error("usage: CHROME=PATH node web/check.mjs [--webgl] [--shots DIR] SITE...");
  process.exit(2);
}
const graphics = values.webgl ? "webgl" : "webgpu";
const PAPER = "242,239,230";

function expect(what, found, wanted) {
  if (found !== wanted) throw new Error(`${what}:\n${found}\nis not\n${wanted}`);
}

const middle = async (browser, role, name) => {
  const [x, y, width, height] = await browser.evaluate(
    `Array.from(rocGui.place(${JSON.stringify(role)}, ${JSON.stringify(name)}))`,
  );
  return [x + width / 2, y + height / 2];
};

/** The count, read from the tree. */
const COUNT = `rocGui.tree().match(/:font-size 64.*"(-?[0-9]+)"/)?.[1]`;
const shows = (browser, count) => browser.until(`${COUNT} === '${count}'`, `the count ${count}`, 10);

/**
 * What the screen shows: the paper's color, and how many pixels of the count
 * differ from it.
 */
async function pixels(browser, count, shot) {
  return browser.evaluate(`(async () => {
    const bytes = Uint8Array.from(atob("${shot.toString("base64")}"), (letter) => letter.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const context = new OffscreenCanvas(image.width, image.height).getContext("2d");
    context.drawImage(image, 0, 0);
    const at = Array.from(rocGui.place("text", "${count}"), (side) => side * devicePixelRatio);
    const color = (data, from) => data.slice(from, from + 3).join();
    const paper = color(context.getImageData(4, 4, 1, 1).data, 0);
    const { data } = context.getImageData(...at.map(Math.floor));
    let ink = 0;
    for (let from = 0; from < data.length; from += 4) ink += color(data, from) !== paper;
    return { paper, ink };
  })()`);
}

/** Two frames, so that the screen has what the last turn changed. */
const drawn = (browser) =>
  browser.evaluate("new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))");

/** Wait until the browser's accessibility tree is what the view shows. */
async function heard(browser, what) {
  let found;
  let wanted;
  // A list goes to where it is told in a few frames.
  for (let tries = 0; tries < 20; tries++) {
    await drawn(browser);
    wanted = (await browser.evaluate("rocGui.spoken()")).trimEnd();
    found = (await accessible(browser)).outline;
    if (found === wanted) return found;
  }
  return expect(`the accessibility tree ${what}`, found, wanted);
}

/** Wait until assistive technology finds this line. */
async function hears(browser, line, what) {
  const found = await heard(browser, what);
  if (!found.split("\n").some((other) => other.trim() === line)) {
    throw new Error(`${what}, the accessibility tree has no line ${line}:\n${found}`);
  }
}

async function counter(browser, shoot) {
  const look = async (count) => {
    const shot = await shoot(`count${count}`);
    const { paper, ink } = await pixels(browser, count, shot);
    expect("the paper", paper, PAPER);
    if (ink < 100) throw new Error(`the count ${count} is not drawn: ${ink} pixels of ink`);
    return shot;
  };
  const initial = await browser.evaluate("rocGui.tree()");
  await heard(browser, "at the start");
  const before = await look(0);

  await browser.click(...(await middle(browser, "button", "Increase")));
  await shows(browser, 1);
  if (before.equals(await look(1))) throw new Error("a click changed the tree and not the screen");
  await browser.press("ArrowUp", { keyCode: 38 });
  await shows(browser, 2);
  await browser.press("ArrowDown", { keyCode: 40 });
  await browser.press("ArrowDown", { keyCode: 40 });
  await browser.press("ArrowDown", { keyCode: 40 });
  await shows(browser, -1);
  await look(-1);
  await hears(browser, 'text "-1"', "after the keys");

  // The same page, by what assistive technology does to it.
  const writes = await browser.evaluate("rocGui.writes");
  await act(browser, "click", "button", "Increase");
  await shows(browser, 0);
  await hears(browser, 'text "0"', "after a click on the element");
  // The text, its place, and the button that is of no use at 0.
  const more = (await browser.evaluate("rocGui.writes")) - writes;
  if (more > 4) throw new Error(`one click changed the mirror ${more} times`);
  await act(browser, "focus", "button", "Decrease");
  await hears(browser, 'button "Decrease" focused=true', "after its focus");
  await browser.press("Enter", { keyCode: 13 });
  await shows(browser, -1);

  await browser.click(...(await middle(browser, "button", "Reset")));
  await shows(browser, 0);
  // The button has disabled itself, so the focus is on none, and the
  // program's own keys still work.
  if ((await heard(browser, "after Reset")).includes("focused=true")) throw new Error("a disabled button has the focus");
  await browser.press("ArrowUp", { keyCode: 38 });
  await shows(browser, 1);
  await act(browser, "click", "button", "Reset");
  await shows(browser, 0);
  if ((await heard(browser, "after a click on Reset")).includes("focused=true")) throw new Error("a disabled button has the focus");
  await browser.press("ArrowDown", { keyCode: 40 });
  await shows(browser, -1);
  return { tree: initial };
}

async function gallery(browser, shoot) {
  const click = async (role, name) => browser.click(...(await middle(browser, role, name)));
  const ask = async (what, role, name, ...more) => {
    const line = more.pop();
    await act(browser, what, role, name, ...more);
    await hears(browser, line, `after ${what} on ${role} ${name}`);
  };
  /** The page as it is, in light and in dark. */
  const both = async (name) => {
    await heard(browser, `of ${name}`);
    const light = await shoot(`${name}-light`);
    await browser.appearance("dark");
    if (light.equals(await shoot(`${name}-dark`))) throw new Error(`${name} looks the same in dark`);
    await browser.appearance("light");
  };

  await both("controls");
  await ask("click", "button", "Press", 'text "The button was pressed."');
  await ask("click", "checkbox", "I agree", 'checkbox "I agree" checked=true focused=true');
  await ask("click", "switch", "Wireless", 'switch "Wireless" checked=false focused=true');
  await ask("click", "button", "Disabled", 'text "The button was pressed."');
  await ask("set", "slider", "Volume", "70", 'slider "Volume" value=70');
  await ask("focus", "slider", "Volume", 'slider "Volume" value=70 focused=true');
  await browser.press("ArrowRight", { keyCode: 39 });
  await hears(browser, 'slider "Volume" value=75 focused=true', "after an arrow key");
  await ask("click", "select", "Fruit", 'option "Cherry" selected=false');
  await both("select");
  await ask("click", "option", "Cherry", 'select "Fruit" value=Cherry expanded=false focused=true');
  await ask("click", "menu", "Actions", 'menuitem "Archive" disabled=true');
  await ask("click", "menuitem", "Archive", 'menu "Actions" expanded=true');
  await ask("click", "menuitem", "Rename", 'text "Rename was chosen."');
  await ask("click", "button", "Details", 'checkbox "I agree here too" checked=true');
  await both("popover");
  await browser.press("Escape", { keyCode: 27 });
  await hears(browser, 'button "Details" focused=true', "after Escape");
  if ((await heard(browser, "after Escape")).includes("dialog")) throw new Error("Escape left the popover open:\n" + (await heard(browser, "after Escape")));
  await ask("focus", "button", "Hint", 'button "Hint" focused=true');
  await ask("click", "menu", "Actions", 'menuitem "Remove…"');
  await ask("click", "menuitem", "Remove…", 'button "Cancel" focused=true');
  await both("dialog");
  await browser.press("Escape", { keyCode: 27 });

  await ask("click", "tab", "Text", 'textbox "Name"');
  await ask("set", "textbox", "Name", "Ada", 'text "Hello, Ada."');
  await ask("set", "textbox", "Fixed", "changed", 'textbox "Fixed" value=Read only read-only=true');
  await ask("focus", "textbox", "Name", 'textbox "Name" value=Ada focused=true');
  await browser.press("!", { text: "!", code: "Digit1", keyCode: 49 });
  await hears(browser, 'textbox "Name" value=Ada! focused=true', "after typing");
  // An input method composes beside the caret, and the program hears the end.
  const area = () => browser.evaluate("JSON.stringify(document.activeElement.getBoundingClientRect())");
  const before = JSON.parse(await area());
  await browser.send("Input.imeSetComposition", { text: "にほん", selectionStart: 3, selectionEnd: 3 });
  await drawn(browser);
  await drawn(browser);
  const during = JSON.parse(await area());
  if (!(before.x > 30 && during.x > before.x + 20 && during.y === before.y)) {
    throw new Error(`the text area is at ${before.x}, and at ${during.x} during a composition`);
  }
  await shoot("composing");
  await browser.send("Input.insertText", { text: "日本" });
  await hears(browser, 'textbox "Name" value=Ada!日本 focused=true', "after a composition");
  const control = (key, commands) => browser.press(key, { code: `Key${key.toUpperCase()}`, keyCode: key.toUpperCase().charCodeAt(0), modifiers: 2, commands });
  await browser.send("Browser.grantPermissions", { permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] });
  await control("a");
  await control("c");
  await browser.until("navigator.clipboard.readText().then((text) => text === 'Ada!日本')", "the copy", 10);
  await browser.press("End", { keyCode: 35 });
  await control("v", ["paste"]);
  await hears(browser, 'textbox "Name" value=Ada!日本Ada!日本 focused=true', "after a paste");
  await browser.press("Tab", { keyCode: 9 });
  await hears(browser, 'textbox "Fixed" value=Read only read-only=true focused=true', "after Tab");
  await both("text");

  await ask("click", "tab", "Containers", 'split "Panes" value=260');
  await both("containers");
  await ask("click", "button", "Close Second", 'tab "Pinned" selected=false');
  await ask("focus", "split", "Panes", 'split "Panes" value=260 focused=true');
  await browser.press("ArrowRight", { keyCode: 39 });
  await hears(browser, 'split "Panes" value=276 focused=true', "after an arrow key");
  await ask("focus", "list", "Rows", 'list "Rows" focused=true');
  await browser.press("End", { keyCode: 35 });
  const end = "(() => rocGui.spoken().includes('text \"Row 1000\"'))()";
  await browser.until(end, "the last row", 10);
  if ((await heard(browser, "at the end of the list")).includes('text "Row 1"\n')) {
    throw new Error("a row that is not mounted is in the accessibility tree");
  }
  await shoot("list-end");

  // Files from the computer: the browser drags them over the page, and gives a
  // paste to the page itself.
  const drops = mkdtempSync(join(tmpdir(), "roc-gui-drops-"));
  try {
    const files = ["sun.svg", "notes.txt", "folder"].map((name) => join(drops, name));
    writeFileSync(files[0], "<svg/>");
    writeFileSync(files[1], "Notes");
    mkdirSync(files[2]);
    const [x, y] = await middle(browser, "group", "Drop zone");
    const drag = (type) => browser.send("Input.dispatchDragEvent", { type, x, y, data: { items: [], files, dragOperationsMask: 1 } });
    await drag("dragEnter");
    await drag("dragOver");
    await drawn(browser);
    await both("files-over");
    await drag("drop");
    await hears(browser, 'text "Given: sun.svg, and 2 refused"', "after a drop");
  } finally {
    rmSync(drops, { recursive: true });
  }
  await browser.evaluate(`(() => {
    const clipboardData = new DataTransfer();
    clipboardData.items.add(new File(["x"], "moon.png", { type: "image/png" }));
    document.activeElement.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }));
  })()`);
  await hears(browser, 'text "Given: moon.png"', "after a paste of a file");

  await click("tab", "Drawing");
  await hears(browser, 'shape "Point"', "of the drawing");
  await both("drawing");
  await click("tab", "Controls");
  await heard(browser, "at the end");
  return { tree: await browser.evaluate("rocGui.tree()") };
}

const FLOWS = { Counter: counter, Gallery: gallery };

async function check(site, scale) {
  const { server, url } = await serve(site);
  const browser = await Browser.launch(process.env.CHROME, graphics, scale);
  try {
    const shoot = async (name) => {
      await drawn(browser);
      const shot = await browser.screenshot();
      if (values.shots) {
        mkdirSync(values.shots, { recursive: true });
        writeFileSync(join(values.shots, `${basename(resolve(site))}-${graphics}-${scale}x-${name}.png`), shot);
      }
      return shot;
    };
    await browser.appearance("light");
    await browser.send("Page.navigate", { url });
    await browser.until(
      `document.querySelector('[role="alert"]')?.textContent || globalThis.rocGui?.open || false`,
      "the window",
    );
    const alert = await browser.evaluate(`document.querySelector('[role="alert"]')?.textContent ?? ""`);
    if (alert) throw new Error(alert);
    if (graphics === "webgpu" && browser.console.some((line) => line.includes("falling back to WebGL2"))) {
      throw new Error("the browser has no WebGPU adapter");
    }
    await drawn(browser);
    const kind = await browser.evaluate("document.title");
    if (!FLOWS[kind]) throw new Error(`there is no check for an application titled ${JSON.stringify(kind)}`);
    const { tree } = await FLOWS[kind](browser, shoot);
    if (browser.errors.length) throw new Error(browser.errors.join("\n"));
    return { kind, tree, counters: await browser.evaluate("rocGui.counters()") };
  } finally {
    await browser.close();
    server.close();
  }
}

const first = {};
for (const site of sites) {
  for (const scale of [1, 2]) {
    const result = await check(site, scale);
    first[result.kind] ??= result;
    expect(`the tree of ${site}`, result.tree, first[result.kind].tree);
    // The frontends differ in how they make a page that changes its content.
    if (result.kind === "Counter") expect(`the counters of ${site}`, result.counters, first.Counter.counters);
    console.log(`ok ${site} ${graphics} scale ${scale}: ${result.counters}`);
  }
}
