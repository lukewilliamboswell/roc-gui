// Builds the files of a page from this checkout, and an application into them:
//
//   node web/build.mjs [--release] examples/counter-tea/main.roc OUT_DIR
//
// It needs `cargo` with the wasm32-unknown-unknown target, `roc`, and the
// `wasm-bindgen` whose version Cargo.lock names. `--release` also needs
// `wasm-opt`. The environment variables CARGO, ROC, WASM_BINDGEN and WASM_OPT
// name others than those on PATH.
//
// A release makes only the page's files, from the host that Cargo has built:
//
//   node web/build.mjs --page roc_gui_web.wasm OUT_DIR

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const web = dirname(fileURLToPath(import.meta.url));
const root = dirname(web);
const TARGET = "wasm32-unknown-unknown";
// What Rust and Roc emit. With more, wasm-opt writes encodings that browsers
// still keep behind a flag.
const FEATURES = [
  "bulk-memory",
  "bulk-memory-opt",
  "multivalue",
  "mutable-globals",
  "nontrapping-float-to-int",
  "reference-types",
  "sign-ext",
  "simd",
].map((feature) => `--enable-${feature}`);

const words = process.argv.slice(2);
const only = words.includes("--page");
const release = only || words.includes("--release");
const [given, out, ...rest] = words.filter((word) => !["--page", "--release"].includes(word));
if (!out || rest.length || given.startsWith("-") || (only && words.includes("--release"))) {
  console.error("usage: node web/build.mjs [--release] APP.roc OUT_DIR | --page HOST.wasm OUT_DIR");
  process.exit(2);
}

const tool = (name) => process.env[name.toUpperCase().replace("-", "_")] ?? name;

function run(name, args, options = {}) {
  try {
    return execFileSync(tool(name), args, { cwd: root, stdio: "inherit", ...options });
  } catch (error) {
    console.error(error.code === "ENOENT" ? `can't find ${name}` : `${name} failed`);
    process.exit(1);
  }
}

const metadata = JSON.parse(
  run("cargo", ["metadata", "--locked", "--format-version=1"], {
    stdio: ["ignore", "pipe", "inherit"],
    maxBuffer: 1 << 28,
  }),
);
const optimize = (module) => run("wasm-opt", ["-Oz", ...FEATURES, "--strip-debug", "--strip-producers", module, "-o", module]);

/** Writes everything of a page that belongs to no application. */
function page(host, site) {
  mkdirSync(join(site, "fonts"), { recursive: true });
  run("wasm-bindgen", ["--target=web", "--no-typescript", "--out-name=host", `--out-dir=${site}`, host]);
  if (release) optimize(join(site, "host_bg.wasm"));
  for (const file of ["index.html", "page.mjs", "app.mjs", "assets.mjs", "edges.mjs", "jobs.mjs", "job.mjs"]) copyFileSync(join(web, file), join(site, file));
  writeFileSync(join(site, "assets.json"), "[]");
  // The fonts are GPUI's own, from the pinned source that Cargo fetched.
  const gpui = metadata.packages.find((candidate) => candidate.name === "gpui");
  const fonts = join(dirname(gpui.manifest_path), "..", "..", "assets", "fonts");
  for (const [folder, file, name = file] of [
    ["ibm-plex-sans", "IBMPlexSans-Regular.ttf"],
    ["ibm-plex-sans", "IBMPlexSans-Italic.ttf"],
    ["ibm-plex-sans", "IBMPlexSans-SemiBold.ttf"],
    ["ibm-plex-sans", "IBMPlexSans-SemiBoldItalic.ttf"],
    ["ibm-plex-sans", "license.txt", "IBMPlexSans-license.txt"],
    ["lilex", "Lilex-Regular.ttf"],
    ["lilex", "Lilex-Italic.ttf"],
    ["lilex", "Lilex-Bold.ttf"],
    ["lilex", "Lilex-BoldItalic.ttf"],
    ["lilex", "OFL.txt", "Lilex-license.txt"],
  ]) {
    copyFileSync(join(fonts, folder, file), join(site, "fonts", name));
  }
}

const site = resolve(out);
if (only) {
  page(resolve(given), site);
  process.exit();
}
const profile = release ? ["--profile", "web"] : [];
run("cargo", ["build", "--locked", "--target", TARGET, "-p", "roc-gui-web", "-p", "roc-gui-web-app", ...profile]);
const built = join(metadata.target_directory, TARGET, release ? "web" : "debug");
const staged = join(root, "platform", "targets", "wasm32");
mkdirSync(staged, { recursive: true });
copyFileSync(join(built, "libwebapp.a"), join(staged, "libwebapp.a"));
page(join(built, "roc_gui_web.wasm"), site);
// The tool puts the application in, as it does for a page from a release.
run("roc", ["cli/main.roc", "build", resolve(given), "--web", site, "--opt", release ? "size" : "dev"]);
if (release) optimize(join(site, "app.wasm"));
