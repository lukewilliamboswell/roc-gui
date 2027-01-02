// Loads the two modules and the fonts, and starts the application.

import { App } from "./app.mjs";
import { Edges } from "./edges.mjs";
import { Jobs } from "./jobs.mjs";
import init, { mediaType, start } from "./host.js";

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

/** The files that the application ships: their paths. */
async function shipped() {
  const response = await fetch("assets.json");
  if (!response.ok) throw new Error(`can't fetch assets.json: ${response.status}`);
  return response.json();
}

try {
  const [app, paths, fonts] = await Promise.all([App.load("app.wasm"), shipped(), Promise.all(FONTS.map(font)), init()]);
  const assets = new Map(paths.map((path) => [path, mediaType(path)]));
  // The check in `web/check.mjs` reads the tree through this.
  globalThis.rocGui = start(app, new Edges(assets), new Jobs(app.module, assets), fonts);
} catch (error) {
  const notice = document.createElement("div");
  notice.setAttribute("role", "alert");
  notice.textContent = `The application can't start. ${error}`;
  document.body.append(notice);
  console.error(error);
}
