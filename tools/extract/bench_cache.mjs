// Local CDN replay for bench_pipelines.py --cold.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";

const { GAME, PATCH, SOURCE } = process.env;
const prefix = `https://${GAME === "poe1" ? "patch" : "patch-poe2"}.poecdn.com/${PATCH}/Bundles2/`;
const seen = new Set();
globalThis.fetch = async url => {
  assert(typeof url === "string" && url.startsWith(prefix), url);
  const file = url.slice(prefix.length).replaceAll("@", "%40").replaceAll("/", "@");
  assert(file.endsWith(".bin") && !file.includes("\\") && !seen.has(file), file);
  seen.add(file);
  return { ok: true, status: 200, async arrayBuffer() {
    const bytes = await readFile(path.join(SOURCE, file));
    assert.equal(bytes.byteLength, bytes.buffer.byteLength);
    return bytes.buffer;
  }};
};
