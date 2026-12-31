// `node --test web/build.test.mjs`: a build never takes the place of the files that
// it copies.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const build = join(dirname(fileURLToPath(import.meta.url)), "build.mjs");

test("a site in the place of the application's assets is refused", () => {
  const folder = mkdtempSync(join(tmpdir(), "roc-gui-build-"));
  try {
    const kept = join(folder, "app", "assets", "kept.txt");
    mkdirSync(dirname(kept), { recursive: true });
    writeFileSync(kept, "kept");
    writeFileSync(join(folder, "app", "main.roc"), "");
    symlinkSync(join(folder, "app"), join(folder, "link"));
    mkdirSync(join(folder, "linked"));
    symlinkSync(join(folder, "app", "assets"), join(folder, "linked", "assets"));
    // An application whose folder is inside of the site's assets.
    const inside = join(folder, "site", "assets", "app");
    mkdirSync(join(inside, "assets"), { recursive: true });
    writeFileSync(join(inside, "main.roc"), "");
    for (const [app, out] of [
      ["app", "app"],
      ["app", "app/assets/site"],
      ["app", "link"],
      ["link", "app"],
      ["app", "linked"],
      ["site/assets/app", "site"],
    ]) {
      // No tool runs before the refusal.
      const env = { ...process.env, CARGO: "false" };
      const { status, stderr } = spawnSync(process.execPath, [build, join(folder, app, "main.roc"), join(folder, out)], { env });
      assert.equal(status, 2, `${app} to ${out}: ${stderr}`);
      assert.match(String(stderr), /name another OUT_DIR/);
      assert.equal(readFileSync(kept, "utf8"), "kept");
    }
    const { status } = spawnSync(process.execPath, [build, join(folder, "app", "main.roc"), join(folder, "app", "site")], { env: { ...process.env, CARGO: "false" } });
    assert.equal(status, 1, "a folder beside the assets is fine");
  } finally {
    rmSync(folder, { recursive: true });
  }
});
