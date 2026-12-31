// Loads the two modules and the fonts, and starts the application.

import { App } from "./app.mjs";
import { Edges } from "./edges.mjs";
import { Jobs } from "./jobs.mjs";
import init, { start } from "./host.js";

const FONTS = [
  "IBMPlexSans-Regular.ttf",
  "IBMPlexSans-Italic.ttf",
  "IBMPlexSans-SemiBold.ttf",
  "IBMPlexSans-SemiBoldItalic.ttf",
  "Lilex-Regular.ttf",
  "Lilex-Italic.ttf",
  "Lilex-Bold.ttf",
  "Lilex-BoldItalic.ttf",
];

async function font(name) {
  const response = await fetch(`fonts/${name}`);
  if (!response.ok) throw new Error(`can't fetch ${name}: ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}

try {
  const [app, fonts] = await Promise.all([App.load("app.wasm"), Promise.all(FONTS.map(font)), init()]);
  // The check in `web/check.mjs` reads the tree through this.
  const name = new URL(".", import.meta.url).pathname;
  globalThis.rocGui = start(app, new Edges(name), new Jobs(app.module), fonts);
} catch (error) {
  const notice = document.createElement("div");
  notice.setAttribute("role", "alert");
  notice.textContent = `The application can't start. ${error}`;
  document.body.append(notice);
  console.error(error);
}
