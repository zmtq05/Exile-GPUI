import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";
import { test } from "node:test";
import { REPO_ROOT, poe2ConfigPatch } from "./bundles.ts";

test("poe2ConfigPatch reads the top-level patch value", () => {
  assert.equal(poe2ConfigPatch('patch = "1.2.3.4"\n\nclient_strings = ["Level"]\n'), "1.2.3.4");
});

test("poe2ConfigPatch allows a trailing TOML comment", () => {
  assert.equal(poe2ConfigPatch('patch = "1.2.3.4" # CDN\n'), "1.2.3.4");
  assert.equal(poe2ConfigPatch('patch = "1.2.3.4" # CDN\r\nclient_strings = []\r\n'), "1.2.3.4");
});

test("poe2ConfigPatch rejects a config without patch", () => {
  assert.throws(() => poe2ConfigPatch('client_strings = ["Level"]\n'), /patch/);
});

test("poe2ConfigPatch ignores a patch inside a table", () => {
  assert.throws(() => poe2ConfigPatch('[other]\npatch = "1.2.3.4"\n'), /patch/);
});

test("build-poe2.toml has a patch the extractor accepts", async () => {
  const text = await readFile(path.join(REPO_ROOT, "tools", "datapack", "build-poe2.toml"), "utf8");
  assert.match(poe2ConfigPatch(text), /^(?:0|[1-9]\d*)(\.\d+)+$/);
});
