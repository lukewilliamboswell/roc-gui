// Builds an application for the browser:
//
//   node web/build.mjs [--release] examples/counter-tea/main.roc OUT_DIR
//
// It needs `cargo` with the wasm32-unknown-unknown target, `roc`, and the
// `wasm-bindgen` whose version Cargo.lock names. `--release` also needs
// `wasm-opt`. The environment variables CARGO, ROC, WASM_BINDGEN and WASM_OPT
// name others than those on PATH. Any web server that sends `.wasm` files as
// `application/wasm` can serve OUT_DIR, which holds only files.

import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve, sep } from "node:path";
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
const release = words.includes("--release");
const [main, out, ...rest] = words.filter((word) => word !== "--release");
if (!out || rest.length || main.startsWith("-")) {
  console.error("usage: node web/build.mjs [--release] APP.roc OUT_DIR");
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

/** The path without links. What does not exist yet has none. */
function real(path) {
  if (existsSync(path)) return realpathSync.native(path);
  const folder = dirname(path);
  return folder === path ? path : join(real(folder), basename(path));
}

const source = resolve(main);
const site = resolve(out);
// The build empties the site's own `assets`, which must not be the application's.
const [shipped, copied] = [join(dirname(source), "assets"), join(site, "assets")].map(real);
const holds = (folder, path) => `${path}${sep}`.startsWith(folder.endsWith(sep) ? folder : `${folder}${sep}`);
if (holds(shipped, copied) || holds(copied, shipped)) {
  console.error("the site's assets would be in the place of the application's; name another OUT_DIR");
  process.exit(2);
}
mkdirSync(join(site, "fonts"), { recursive: true });

const profile = release ? ["--profile", "web"] : [];
run("cargo", ["build", "--locked", "--target", TARGET, "-p", "roc-gui-web", "-p", "roc-gui-web-app", ...profile]);
const metadata = JSON.parse(
  run("cargo", ["metadata", "--locked", "--format-version=1"], {
    stdio: ["ignore", "pipe", "inherit"],
    maxBuffer: 1 << 28,
  }),
);
const built = join(metadata.target_directory, TARGET, release ? "web" : "debug");

const staged = join(root, "platform", "targets", "wasm32");
mkdirSync(staged, { recursive: true });
copyFileSync(join(built, "libwebapp.a"), join(staged, "libwebapp.a"));
const app = join(site, "app.wasm");
run("roc", ["build", "--target=wasm32", `--opt=${release ? "size" : "dev"}`, `--output=${app}`, source]);

run("wasm-bindgen", [
  "--target=web",
  "--no-typescript",
  "--out-name=host",
  `--out-dir=${site}`,
  join(built, "roc_gui_web.wasm"),
]);
if (release) {
  for (const module of [app, join(site, "host_bg.wasm")]) {
    run("wasm-opt", ["-Oz", ...FEATURES, "--strip-debug", "--strip-producers", module, "-o", module]);
  }
}

for (const file of ["index.html", "page.mjs", "app.mjs", "assets.mjs", "edges.mjs", "jobs.mjs", "job.mjs"]) copyFileSync(join(web, file), join(site, file));

// The page knows the application's files by a list, so a path that leads to none
// is the same mistake as on a desktop, whatever the server answers for it.
const assets = [];
function ship(folder) {
  const from = join(dirname(source), "assets", folder);
  mkdirSync(join(site, "assets", folder), { recursive: true });
  for (const entry of readdirSync(from, { withFileTypes: true })) {
    const path = folder ? `${folder}/${entry.name}` : entry.name;
    if (entry.isDirectory()) ship(path);
    else if (entry.isFile()) {
      copyFileSync(join(from, entry.name), join(site, "assets", path));
      assets.push(path);
    } else {
      console.error(`the asset ${path} is a link, which can lead elsewhere`);
      process.exit(1);
    }
  }
}
rmSync(join(site, "assets"), { recursive: true, force: true });
if (existsSync(join(dirname(source), "assets"))) ship("");
writeFileSync(join(site, "assets.json"), JSON.stringify(assets.sort()));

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
console.log(`built ${site}`);
