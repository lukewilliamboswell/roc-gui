// Drives built counters in a headless Chromium with real input:
//
//   CHROME=path/to/chrome-headless-shell node web/check.mjs [--webgl] [--shots DIR] SITE...
//
// Each SITE is an output of web/build.mjs for a counter example. They must all
// end with the same tree and the same counters, because the host can't tell
// one frontend from another.

import { mkdirSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { parseArgs } from "node:util";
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

async function check(site, scale) {
  const { server, url } = await serve(site);
  const browser = await Browser.launch(process.env.CHROME, graphics, scale);
  try {
    // Two frames, so that the screenshot has what the last turn changed.
    const drawn = () => browser.evaluate("new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))");
    let shots = 0;
    const look = async (count) => {
      await drawn();
      const shot = await browser.screenshot();
      if (values.shots) {
        mkdirSync(values.shots, { recursive: true });
        const name = `${basename(resolve(site))}-${graphics}-${scale}x-${shots++}.png`;
        writeFileSync(join(values.shots, name), shot);
      }
      const { paper, ink } = await pixels(browser, count, shot);
      expect("the paper", paper, PAPER);
      if (ink < 100) throw new Error(`the count ${count} is not drawn: ${ink} pixels of ink`);
      return shot;
    };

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
    await drawn();
    const initial = await browser.evaluate("rocGui.tree()");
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
    await browser.click(...(await middle(browser, "button", "Reset")));
    await shows(browser, 0);
    expect("the tree after Reset", await browser.evaluate("rocGui.tree()"), initial);
    if (browser.errors.length) throw new Error(browser.errors.join("\n"));
    return { tree: initial, counters: await browser.evaluate("rocGui.counters()") };
  } finally {
    await browser.close();
    server.close();
  }
}

let first;
for (const site of sites) {
  for (const scale of [1, 2]) {
    const result = await check(site, scale);
    first ??= result;
    expect(`the tree of ${site}`, result.tree, first.tree);
    expect(`the counters of ${site}`, result.counters, first.counters);
    console.log(`ok ${site} ${graphics} scale ${scale}: ${result.counters}`);
  }
}
