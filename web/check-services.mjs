// Asks a built `examples/service-check` for each service in a headless
// Chromium, and expects the same words as its specifications do:
//
//   CHROME=path/to/chrome-headless-shell node web/check-services.mjs SITE LACKING UNGRANTED
//
// LACKING is a built `examples/desktop-check`, which lists what no browser
// offers and must not start. UNGRANTED is a built `examples/no-grants`.
//
// The page talks to a server of this script on port 8123. Jobs are checked in
// each way that a browser lets them wait, and where it lets them wait in none.

import { mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Browser } from "./browser.mjs";
import { serve } from "./serve.mjs";

const [site, lacking, ungranted, ...rest] = process.argv.slice(2);
if (!ungranted || rest.length || !process.env.CHROME) {
  console.error("usage: CHROME=PATH node web/check-services.mjs SITE LACKING UNGRANTED");
  process.exit(2);
}

const PORT = 8123;
const files = mkdtempSync(join(tmpdir(), "roc-gui-services-"));
const file = (name, text) => {
  writeFileSync(join(files, name), text);
  return join(files, name);
};

/** What the server answers next: `(request, response) => ...`. */
let answer;
const heard = [];
const server = createServer((request, response) => {
  const pieces = [];
  request.on("data", (piece) => pieces.push(piece));
  request.on("end", () => {
    heard.push({ method: request.method, url: request.url, headers: request.headers, body: Buffer.concat(pieces).toString() });
    answer(request, response);
  });
});
const CORS = { "access-control-allow-origin": "*", "content-type": "text/plain" };
const says = (status, body, more) => (_, response) => response.writeHead(status, { ...CORS, ...more }).end(body);

class Page {
  static async open(directory, isolated) {
    const { server, url } = await serve(directory, 0, isolated);
    const browser = await Browser.launch(process.env.CHROME, "webgl", 1);
    await browser.appearance("light");
    const page = new Page();
    Object.assign(page, { server, browser });
    await browser.send("Page.navigate", { url });
    try {
      await page.ready();
    } catch (error) {
      await page.close();
      throw error;
    }
    return page;
  }

  async ready() {
    await this.browser.until(`globalThis.rocGui?.open || document.querySelector('[role="alert"]') !== null`, "the window");
    const alert = await this.browser.evaluate(`document.querySelector('[role="alert"]')?.textContent ?? ""`);
    if (alert) throw new Error(alert);
  }

  async close() {
    await this.browser.close();
    this.server.close();
  }

  async says(text) {
    const found = `rocGui.spoken().includes(${JSON.stringify(text)})`;
    for (const end = Date.now() + 10_000; !(await this.browser.evaluate(found)); ) {
      if (Date.now() > end) {
        const said = (await this.browser.evaluate("rocGui.spoken()")).split("\n").slice(1, 3);
        throw new Error(`waited for ${JSON.stringify(text)} at\n${[...said, ...this.browser.console].join("\n")}`);
      }
      await new Promise((done) => setTimeout(done, 20));
    }
  }

  /** Click a button with the mouse, and expect the words. */
  async press(name, words) {
    // The answer before may have moved the buttons, once it is drawn.
    await this.browser.evaluate("new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())))");
    const [x, y, width, height] = await this.browser.evaluate(`Array.from(rocGui.place("button", ${JSON.stringify(name)}))`);
    await this.browser.click(x + width / 2, y + height / 2);
    if (words) await this.says(words);
  }

  /** Answer the browser's dialog for files. None is a cancel. */
  async choose(paths, words) {
    const { browser } = this;
    await browser.send("Page.setInterceptFileChooserDialog", { enabled: true, cancel: paths.length === 0 });
    const opened = paths.length ? browser.event("Page.fileChooserOpened") : undefined;
    await this.press("Choose files");
    if (opened) {
      const { backendNodeId } = await opened;
      await browser.send("DOM.setFileInputFiles", { files: paths, backendNodeId });
    }
    await this.says(words);
  }

  /** Forget errors that belong to what was just checked, and no others. */
  async complains(pattern) {
    const { errors } = this.browser;
    for (let tries = 0; tries < 50 && !errors.some((error) => pattern.test(error)); tries++) {
      await new Promise((done) => setTimeout(done, 20));
    }
    const at = errors.findIndex((error) => pattern.test(error));
    if (at < 0) throw new Error(`the console has no error like ${pattern}: ${errors.join("\n")}`);
    errors.splice(at, 1);
  }
}

async function facts(page) {
  const { browser } = page;
  await page.press("Read the note", "Not done: Missing");
  await page.press("Keep a note", "Kept");
  await page.press("Read the note", "The note is a note");
  await browser.send("Page.reload");
  await page.browser.until("!globalThis.rocGui?.open", "the reload").catch(() => {});
  await page.ready();
  await page.says("The last launch left a note");
  await page.press("Forget the note", "Forgotten");
  await page.press("Read the note", "Not done: Missing");
  await page.press("Draft", "The draft is a draft");
  await page.press("Refresh", "It is 1");
  const said = await browser.evaluate("rocGui.spoken().match(/It is ([0-9]+), in ([^\"]*)/).slice(1)");
  const now = Date.now();
  if (Math.abs(now - said[0]) > 10_000) throw new Error(`the clock says ${said[0]} at ${now}`);
  const languages = await browser.evaluate("navigator.languages.join(', ')");
  if (said[1] !== languages) throw new Error(`the languages are ${said[1]} and not ${languages}`);
  await page.says("Started for nobody, light");
  await browser.appearance("dark");
  await page.says("Started for nobody, dark");
  await browser.appearance("light");
  await page.says("Started for nobody, light");
}

async function time(page) {
  const before = Date.now();
  await page.press("Wait a second", "It rang at");
  const took = Date.now() - before;
  if (took < 1000) throw new Error(`a second took ${took} ms`);
  await page.press("Tick", "0 ticks");
  await page.says("2 ticks");
  await page.press("Tick");
}

async function web(page) {
  const { browser } = page;
  answer = says(200, "a note");
  await page.press("Fetch", "200 note: a note");
  if (heard.at(-1).headers.cookie || heard.at(-1).headers.referer) throw new Error("a request says more than the application did");
  answer = says(404, "gone");
  await page.press("Fetch", "404 note: gone");
  await page.press("Fetch elsewhere", "No answer: NotGranted");
  await page.press("Fetch badly", "No answer: RefusedHeader(");
  answer = says(302, "", { location: "http://elsewhere.test/note" });
  await page.press("Fetch", "No answer: NotGranted");
  answer = (request, response) => (request.url === "/more" ? says(200, "more") : says(302, "", { location: "/more" }))(request, response);
  await page.press("Fetch", "200 note: more");
  // The application's headers go as they are, and to nobody else.
  const allowed = { "access-control-allow-headers": "*" };
  answer = says(200, "posted", allowed);
  await page.press("Post", "200 note: posted");
  const { method, headers, body } = heard.at(-1);
  if (method !== "POST" || body !== "{}" || headers["content-type"] !== "application/json" || headers["x-note"] !== "mine") {
    throw new Error(`the server got ${method} ${headers["content-type"]} ${headers["x-note"]} ${body}`);
  }
  answer = (request, response) =>
    (request.method === "POST" ? says(307, "", { location: "/elsewhere" }) : says(200, "", allowed))(request, response);
  await page.press("Post", 'No answer: Unavailable({ code: 1, domain: "browser" })');
  if (heard.some(({ url }) => url === "/elsewhere")) throw new Error("the browser sent the headers on");
  answer = says(200, "This body has more bytes than the application said that it would take.");
  await page.press("Fetch more", "No answer: TooLarge");
  answer = (_, response) => {
    response.writeHead(200, { ...CORS, "content-length": 50 });
    response.write("short");
    setTimeout(() => response.destroy(), 50);
  };
  await page.press("Fetch more", "No answer: ConnectionLost");
  // This one lets no other origin read its answer.
  answer = (_, response) => response.writeHead(200).end("a secret");
  await page.press("Fetch more", 'No answer: Unavailable({ code: 1, domain: "browser" })');
  let closed;
  answer = (_, response) => (closed = new Promise((done) => response.on("close", done)));
  const count = heard.length;
  await page.press("Fetch", "Asking the server");
  while (heard.length === count) await new Promise((done) => setTimeout(done, 10));
  await page.press("Stop", "Stopped");
  await closed;
  answer = () => {};
  await page.press("Fetch", "No answer: Timeout");
  return browser;
}

async function desktop(page) {
  const { browser } = page;
  await browser.send("Browser.grantPermissions", { permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] });
  await page.press("Copy", "Copied");
  const copied = await browser.evaluate("navigator.clipboard.readText()");
  if (copied !== "a copied note") throw new Error(`the clipboard has ${copied}`);
  await browser.send("Browser.setPermission", { permission: { name: "clipboard-write" }, setting: "denied" });
  await page.press("Copy", "Not done: Unavailable");
  const pages = async () => (await browser.send("Target.getTargets")).targetInfos.filter(({ type }) => type === "page");
  const { length } = await pages();
  await page.press("Open the site", "Opened the site");
  for (let tries = 0; (await pages()).length === length; tries++) {
    if (tries === 100) throw new Error("the site did not open");
    await new Promise((done) => setTimeout(done, 20));
  }
  const site = (await pages()).find(({ url }) => url === "https://example.com/");
  await browser.send("Target.closeTarget", { targetId: site.targetId });
  await browser.send("Page.bringToFront");
  await page.press("Write a mail", "Not done: NotGranted");
  await page.press("Open badly", "Not done: InvalidUrl");
}

async function given(page) {
  await page.press("Read", "Choose a file first");
  await page.choose([], "Chose no file");
  await page.choose([file("notes.txt", "first"), file("picture.png", "no text")], "Chose 1 and refused 1");
  await page.press("Read", "notes.txt: first");
  await page.press("Digest", "The digest starts with 167 147");
  answer = says(201, "taken", { "access-control-allow-headers": "*" });
  await page.press("Upload", "201 files: taken");
  const { method, headers, body } = heard.at(-1);
  if (method !== "POST" || body !== "first" || headers["content-type"] !== "text/plain") {
    throw new Error(`the server got ${method} ${headers["content-type"]} ${body}`);
  }
  await page.press("Show the file", "Not done: Unavailable");
  // The answers' bodies are let go of, and the chosen file is held.
  await page.choose([file("notes.txt", "first")], "Chose 1 and refused 0");
  const open = await page.browser.evaluate("rocGui.handles()");
  if (open !== 1) throw new Error(`${open} handles are open`);
  // The person's file changes behind the application's back.
  file("notes.txt", "a second text");
  await page.press("Read", "notes.txt can't be read: Unreadable");
}

/** The application's own files, for the page and for a job. */
async function assets(page) {
  const { browser } = page;
  await page.press("Asset", "Have the shipped words.txt");
  await page.press("Read", "words.txt: one");
  await page.press("Asset in a job", 'The job read words.txt, text/plain: Ok(');
  await browser.send("Network.enable");
  await browser.send("Network.setBlockedURLs", { urls: ["*/assets/*"] });
  await page.press("Asset", "Not done: Unavailable");
  await browser.send("Network.setBlockedURLs", { urls: [] });
}

/** What a browser does not offer is said to be unavailable. */
async function refused(page) {
  await page.choose([file("kept.txt", "kept")], "Chose 1 and refused 0");
  for (const name of ["Store", "Stored", "Remove", "Remember", "Remembered", "Forget the file", "Save a copy"]) {
    await page.press("Draft", "The draft is a draft");
    await page.press(name, "Not done: Unavailable");
  }
  await page.press("Choose a folder", "No panel: Unavailable");
  await page.press("Watch", "The file can't be watched: Unavailable");
  await page.press("Draft", "The draft is a draft");
  await page.press("Store in a job", "The job broke");
  await page.complains(/this host has no service for/);
}

async function counting(page) {
  await page.press("Count", "Counted to 1");
  await page.says("Counted to the end");
  await page.press("Count", "Counted to 2");
  // A job in the same place of the page takes over from the first.
  await page.press("Store in a job", "The job broke");
  await page.complains(/this host has no service for/);
}

async function leaving(page) {
  const { browser } = page;
  await page.press("Unsaved", "light, not saved");
  const asked = browser.event("Page.javascriptDialogOpening");
  const reload = browser.send("Page.reload");
  const { type } = await asked;
  if (type !== "beforeunload") throw new Error(`the browser asked with ${type}`);
  await browser.send("Page.handleJavaScriptDialog", { accept: false });
  await reload;
  await page.press("Quit now");
  await page.press("Draft", "The draft is a draft");
  await page.complains(/lets a page close only a window/);
  await page.press("Unsaved", "light");
}

/** The same site for a browser without promise integration. No option of
 * Chromium takes it away, so its web workers do. */
const without = mkdtempSync(join(tmpdir(), "roc-gui-services-"));
for (const name of readdirSync(site)) {
  if (name !== "job.mjs") symlinkSync(resolve(site, name), join(without, name));
}
writeFileSync(join(without, "job.mjs"), `delete WebAssembly.Suspending;\n${readFileSync(join(site, "job.mjs"))}`);

/** The same site after two thousand million updates and bytes of a job. */
const late = mkdtempSync(join(tmpdir(), "roc-gui-services-"));
for (const name of readdirSync(site)) {
  if (name !== "job.mjs") symlinkSync(resolve(site, name), join(late, name));
}
const LATE = 2 ** 31 - 2;
const aged = readFileSync(join(site, "job.mjs"), "utf8")
  .replace(/let (updates|size) = 0;/g, `let $1 = ${LATE};`)
  .replace(/  const { use, \.\.\.host } = imports\(job\);/, `  read.fill(${LATE});\n$&`);
if (aged.split(LATE).length !== 4) throw new Error("job.mjs counts in another way");
writeFileSync(join(late, "job.mjs"), aged);

async function streaming(page) {
  await page.press("Count", "Counted to 1");
  await page.says("Counted to the end");
}

const RUNS = [
  ["everything", site, false, [facts, time, web, desktop, given, assets, refused, counting, leaving]],
  ["jobs that sleep in an isolated page", without, true, [counting, given, assets]],
  ["a job that has sent much", late, false, [streaming]],
  ["a job that has sent much, in an isolated page", late, true, [streaming]],
  [
    "jobs that can't wait",
    without,
    false,
    [
      given,
      async function broken(page) {
        await page.press("Count", "The count broke:");
        await page.complains(/this host has no service for/);
      },
    ],
  ],
];

/** An application that lists what no browser offers says so and stays closed. */
async function lacks() {
  const why = "the application lists Grants.sqlite and Grants.open_files, which a browser does not offer";
  const page = await Page.open(lacking, false).catch((error) => error);
  if (!(page instanceof Error)) throw new Error("the application started without what it lists");
  if (!page.message.includes(why)) throw new Error(`expected ${JSON.stringify(why)}, and it says ${JSON.stringify(page.message)}`);
  console.log("ok an application that lists what no browser offers");
}

/** What is not granted is refused as on a desktop. */
async function notGranted(page) {
  await page.says("asset words.txt");
  for (const [name, what] of [["Choose", "files"], ["Copy", "copy"], ["Open a site", "site"], ["Fetch", "fetch"], ["Database", "database"]]) {
    await page.press(name, `${what} NotGranted`);
  }
}
RUNS.push(["what is not granted", ungranted, false, [notGranted]]);

await new Promise((done) => server.listen(PORT, "localhost", done));
try {
  await lacks();
  for (const [name, directory, isolated, steps] of RUNS) {
    const page = await Page.open(directory, isolated);
    try {
      for (const step of steps) {
        await step(page);
        if (page.browser.errors.length) throw new Error(page.browser.errors.join("\n"));
        if (process.env.VERBOSE) console.log(`  ${step.name}`);
      }
      const [asked, open] = await page.browser.evaluate("Array.from(rocGui.requests())");
      console.log(`ok ${name}: ${asked} requests, ${open} open, ${await page.browser.evaluate("rocGui.handles()")} handles`);
    } finally {
      await page.close();
    }
  }
} finally {
  server.closeAllConnections();
  server.close();
  for (const made of [files, without, late]) rmSync(made, { recursive: true });
}
