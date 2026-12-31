// A headless Chromium over its DevTools protocol, which sends real input and
// reads the accessibility tree. It needs no package.

import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// Software graphics, so that a machine without a GPU draws the same.
const GRAPHICS = {
  webgpu: [
    "--enable-unsafe-webgpu",
    "--enable-features=Vulkan",
    "--use-webgpu-adapter=swiftshader",
    // The compositor needs the same Vulkan, or the canvas shows blank.
    "--use-vulkan=swiftshader",
    "--use-angle=swiftshader",
  ],
  webgl: ["--disable-features=WebGPU", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"],
};

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

export class Browser {
  static async launch(executable, graphics = "webgpu", scale = 1) {
    const profile = mkdtempSync(join(tmpdir(), "roc-gui-web-"));
    // Many Linux systems refuse Chromium's own sandbox to a browser that is not
    // installed. This one opens nothing but the page under check.
    const args = ["--headless", "--no-sandbox", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run"];
    // Emulating the scale over the protocol would not reach a canvas's own pixels.
    args.push(`--force-device-scale-factor=${scale}`, "--window-size=900,700");
    // A check asks no server but those on this machine.
    args.push("--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1");
    const child = spawn(executable, [...args, ...GRAPHICS[graphics], "about:blank"], {
      stdio: ["ignore", "ignore", "pipe"],
    });
    let said = "";
    const address = await new Promise((done, fail) => {
      child.on("error", fail);
      child.on("exit", () => fail(new Error(`the browser did not start:\n${said}`)));
      child.stderr.on("data", (chunk) => {
        said += chunk;
        const found = /DevTools listening on ws:\/\/([^/]+)/.exec(said);
        if (found) done(found[1]);
      });
    });
    const pages = await (await fetch(`http://${address}/json/list`)).json();
    const page = pages.find((target) => target.type === "page");
    const browser = new Browser(child, profile, new WebSocket(page.webSocketDebuggerUrl));
    await once(browser.socket, "open");
    for (const domain of ["Page", "Runtime", "Log", "DOM"]) await browser.send(`${domain}.enable`);
    // A page in a window that nobody has pressed hears of no focus.
    await browser.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    return browser;
  }

  constructor(child, profile, socket) {
    Object.assign(this, { child, profile, socket, next: 0, waiting: new Map(), expected: new Map(), console: [], errors: [] });
    socket.addEventListener("message", ({ data }) => this.receive(JSON.parse(data)));
  }

  receive({ id, result, error, method, params }) {
    if (id) {
      const { done, fail } = this.waiting.get(id);
      this.waiting.delete(id);
      if (error) fail(new Error(error.message));
      else done(result);
    } else if (this.expected.has(method)) {
      this.expected.get(method)(params);
      this.expected.delete(method);
    } else if (method === "Runtime.consoleAPICalled") {
      const text = params.args.map((arg) => arg.value ?? arg.description).join(" ");
      this.console.push(`${params.type}: ${text}`);
      if (params.type === "error") this.errors.push(text);
    } else if (method === "Runtime.exceptionThrown") {
      this.errors.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
    } else if (method === "Log.entryAdded") {
      const { level, source, text, url = "" } = params.entry;
      this.console.push(`${level}: ${text} ${url}`);
      // The page's own come as calls of the console.
      if (level === "error" && source === "worker") this.errors.push(text);
    }
  }

  send(method, params = {}) {
    const id = ++this.next;
    return new Promise((done, fail) => {
      this.waiting.set(id, { done, fail });
      this.socket.send(JSON.stringify({ id, method, params }));
    });
  }

  /** The next event of a kind. */
  event(method) {
    return new Promise((done) => this.expected.set(method, done));
  }

  async evaluate(expression) {
    const { result, exceptionDetails } = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? String(exceptionDetails.exception?.value));
    return result.value;
  }

  /** Wait until `expression` is true. */
  async until(expression, what, seconds = 60) {
    for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(20)) {
      if (this.errors.length) throw new Error(this.errors.join("\n"));
      if (await this.evaluate(expression)) return;
    }
    throw new Error(`waited ${seconds} seconds for ${what}\n${this.console.join("\n")}`);
  }

  /** Move to the point and click it. */
  async click(x, y) {
    const mouse = (type, more) => this.send("Input.dispatchMouseEvent", { type, x, y, ...more });
    await mouse("mouseMoved");
    await mouse("mousePressed", { button: "left", buttons: 1, clickCount: 1 });
    await mouse("mouseReleased", { button: "left", buttons: 0, clickCount: 1 });
  }

  /**
   * Press and release a key. `text` is what the key types, if it types, and
   * `commands` are what the browser makes of it in a field.
   */
  async press(key, { code = key, keyCode = 0, text, modifiers = 0, commands } = {}) {
    const event = { key, code, windowsVirtualKeyCode: keyCode, modifiers };
    await this.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", text, commands, ...event });
    await this.send("Input.dispatchKeyEvent", { type: "keyUp", ...event });
  }

  /** Call a function on an element that the accessibility tree names. */
  async callOn(node, declaration, ...args) {
    const { object } = await this.send("DOM.resolveNode", { backendNodeId: node.backendDOMNodeId });
    const { exceptionDetails } = await this.send("Runtime.callFunctionOn", {
      objectId: object.objectId,
      functionDeclaration: declaration,
      arguments: args.map((value) => ({ value })),
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  }

  /** Be dark, or light. */
  async appearance(value) {
    await this.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value }] });
  }

  async screenshot() {
    return Buffer.from((await this.send("Page.captureScreenshot")).data, "base64");
  }

  async close() {
    const gone = once(this.child, "exit");
    this.socket.close();
    this.child.kill();
    await gone;
    rmSync(this.profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
  }
}
