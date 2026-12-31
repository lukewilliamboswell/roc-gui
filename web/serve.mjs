// Serves a built application on this machine: node web/serve.mjs [--isolated] DIR [PORT]
//
// An isolated page shares nothing with the pages of other sites, and so may let
// a worker job wait without WebAssembly's promise integration.

import { createReadStream, statSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, normalize, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".mjs": "text/javascript",
  ".ttf": "font/ttf",
  ".txt": "text/plain; charset=utf-8",
  ".wasm": "application/wasm",
};

const ISOLATED = {
  "cross-origin-opener-policy": "same-origin",
  "cross-origin-embedder-policy": "require-corp",
};

/** Listen on `port`, or on a free one, and answer the server and its address. */
export function serve(directory, port = 0, isolated = false) {
  const root = resolve(directory);
  const server = createServer((request, response) => {
    // `normalize` of an absolute path can't climb above it.
    const path = normalize(decodeURIComponent(new URL(request.url, "http://localhost").pathname));
    const file = join(root, path.endsWith("/") ? join(path, "index.html") : path);
    if (!statSync(file, { throwIfNoEntry: false })?.isFile()) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, {
      "content-type": TYPES[extname(file)] ?? "application/octet-stream",
      "cache-control": "no-store",
      ...(isolated && ISOLATED),
    });
    createReadStream(file).pipe(response);
  });
  return new Promise((done) =>
    server.listen(port, "127.0.0.1", () => done({ server, url: `http://127.0.0.1:${server.address().port}/` })),
  );
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { values, positionals } = parseArgs({ allowPositionals: true, options: { isolated: { type: "boolean" } } });
  const [directory, port] = positionals;
  if (!directory) {
    console.error("usage: node web/serve.mjs [--isolated] DIR [PORT]");
    process.exit(2);
  }
  console.log((await serve(directory, Number(port ?? 8080), values.isolated)).url);
}
