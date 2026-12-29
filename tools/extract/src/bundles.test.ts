import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { test, type TestContext } from "node:test";
import { openPatch, parsePatch, rawPatchDir, REPO_ROOT } from "./bundles.ts";

function bundle(...chunks: Buffer[]): Buffer {
  const header = Buffer.alloc(60 + 4 * chunks.length);
  const size = chunks.reduce((sum, chunk) => sum + chunk.length, 0);
  const compressed = size + 2 * chunks.length;
  header.writeUInt32LE(size, 0);
  header.writeUInt32LE(compressed, 4);
  header.writeUInt32LE(header.length - 12, 8);
  header.writeUInt32LE(chunks.length, 36);
  header.writeUInt32LE(chunks.length === 1 ? 262144 : chunks[0].length, 40);
  chunks.forEach((chunk, i) => header.writeUInt32LE(chunk.length + 2, 60 + 4 * i));
  return Buffer.concat([header, ...chunks.flatMap(chunk => [Buffer.from([0xcc, 6]), chunk])]);
}

function words(...values: number[]) {
  const bytes = Buffer.alloc(values.length * 4);
  values.forEach((value, i) => bytes.writeUInt32LE(value, 4 * i));
  return bytes;
}

function fileIndex({ name = "x", size = 5, bundleId = 0, offset = 0, length = 3, dirs = 0 } = {}) {
  return Buffer.concat([
    words(1, Buffer.byteLength(name)), Buffer.from(name), words(size),
    words(1), Buffer.from("8dcd66b69382cfe1", "hex"), words(bundleId, offset, length),
    words(dirs),
  ]);
}

const index = bundle(fileIndex());
const data = bundle(Buffer.from("abc"), Buffer.from("de"));

async function cache(t: TestContext, download: Buffer) {
  const root = await mkdtemp(path.join(os.tmpdir(), "exile-bundles-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const patch = "3.99.1";
  const dir = path.join(root, patch);
  await mkdir(dir);
  const fetch = t.mock.method(globalThis, "fetch", async () => new Response(new Uint8Array(download)));
  t.mock.method(globalThis, "setTimeout", (callback: () => void) => queueMicrotask(callback));
  return { dir, open: () => openPatch("poe1", patch, root), fetch };
}

test("a truncated cached index is replaced once and the repaired cache is reused", async t => {
  const { dir, open, fetch } = await cache(t, index);
  const file = path.join(dir, "_.index.bin");
  await writeFile(file, index.subarray(0, 12));
  await open();
  assert.deepEqual(await readFile(file), index);
  await open();
  assert.equal(fetch.mock.callCount(), 1);
});

test("a cached bundle with a truncated unused tail is downloaded again", async t => {
  const { dir, open, fetch } = await cache(t, data);
  await writeFile(path.join(dir, "_.index.bin"), index);
  const file = path.join(dir, "x.bundle.bin");
  await writeFile(file, data.subarray(0, -1));
  const { readGameFile } = await open();
  assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("abc"));
  assert.equal(fetch.mock.callCount(), 1);
  assert.deepEqual(await readFile(file), data);
});

test("a truncated HTTP 200 is retried before caching the valid response", async t => {
  const { dir, open, fetch } = await cache(t, index);
  fetch.mock.mockImplementationOnce(async () => new Response(new Uint8Array(index.subarray(0, -1))));
  fetch.mock.mockImplementationOnce(async () => {
    assert.deepEqual(await readdir(dir), []);
    return new Response(new Uint8Array(index));
  }, 1);
  await open();
  assert.equal(fetch.mock.callCount(), 2);
  assert.deepEqual(await readFile(path.join(dir, "_.index.bin")), index);
});

test("a downloaded bundle with a truncated unused tail is never cached", async t => {
  const { dir, open, fetch } = await cache(t, data.subarray(0, -1));
  await writeFile(path.join(dir, "_.index.bin"), index);
  const { readGameFile } = await open();
  await assert.rejects(readGameFile("test"), /x\.bundle\.bin/);
  assert.equal(fetch.mock.callCount(), 4);
  assert.deepEqual(await readdir(dir), ["_.index.bin"]);
});

test("a complete download that fails index parsing is never cached", async t => {
  const { dir, open } = await cache(t, bundle(Buffer.alloc(4)));
  await assert.rejects(open());
  assert.deepEqual(await readdir(dir), []);
});

test("a replacement that fails to decode leaves the previous cache untouched", async t => {
  const broken = Buffer.from(data);
  broken[68] = 0;
  const { dir, open } = await cache(t, broken);
  await writeFile(path.join(dir, "_.index.bin"), index);
  const file = path.join(dir, "x.bundle.bin");
  const previous = data.subarray(0, -1);
  await writeFile(file, previous);
  const { readGameFile } = await open();
  await assert.rejects(readGameFile("test"), /Failed to decode/);
  assert.deepEqual(await readFile(file), previous);
});

test("patches use separate game roots and fit the Rust patch parser", () => {
  assert.deepEqual(parsePatch("assets", ["--patch=3.30.0.9"]), { game: "poe1", patch: "3.30.0.9" });
  assert.deepEqual(parsePatch("tables", ["--game", "poe2", "--patch", "1.0.1"]), { game: "poe2", patch: "1.0.1" });
  assert.equal(rawPatchDir("poe1", "3.30"), path.join(REPO_ROOT, "build", "raw", "3.30"));
  assert.equal(rawPatchDir("poe2", "0.5.5"), path.join(REPO_ROOT, "build", "poe2", "raw", "0.5.5"));
  for (const args of [[], ["--patch"], ["--game=bad", "--patch=3.30"], ["--unknown"]]) {
    assert.throws(() => parsePatch("tables", args), /npm run tables/);
  }
  for (const patch of ["3", "0.1", "3..4", "3.0/path", "3.2?x", "3.4294967296"]) {
    assert.throws(() => parsePatch("assets", ["--patch", patch]), /패치 번호/);
  }
});

test("direct cache and output paths reject invalid patch components before I/O", async t => {
  const { dir, fetch } = await cache(t, index);
  for (const patch of ["../escape", "..\\escape", "0.1#fragment", "1.2.3/..", "1.2\0"]) {
    assert.throws(() => rawPatchDir("poe2", patch), /패치 번호/);
    await assert.rejects(openPatch("poe2", patch, dir), /패치 번호/);
  }
  assert.equal(fetch.mock.callCount(), 0);
  assert.deepEqual(await readdir(dir), []);
});

test("a slice spanning a full final chunk includes its bytes, including on a cache hit", async t => {
  const bytes = bundle(Buffer.from("abc"), Buffer.from("def"));
  const { dir, fetch, open } = await cache(t, bytes);
  await writeFile(path.join(dir, "_.index.bin"), bundle(fileIndex({ size: 6, offset: 2, length: 4 })));
  const { readGameFile } = await open();
  assert.equal(await readGameFile("absent"), null);
  for (const name of ["test", "TEST"]) {
    assert.deepEqual(await readGameFile(name), new TextEncoder().encode("cdef"));
  }
  assert.equal(fetch.mock.callCount(), 1);
  assert.deepEqual(await readFile(path.join(dir, "x.bundle.bin")), bytes);
});

test("an index ending on a chunk boundary can be decoded", async t => {
  const raw = fileIndex();
  const compressed = bundle(raw);
  compressed.writeUInt32LE(raw.length, 40);
  const { open, dir } = await cache(t, compressed);
  const { readGameFile } = await open();
  await writeFile(path.join(dir, "x.bundle.bin"), data);
  assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("abc"));
});

test("a different bundle with a valid prefix cannot satisfy the indexed size", async t => {
  const { open, dir } = await cache(t, bundle(Buffer.from("abc")));
  await writeFile(path.join(dir, "_.index.bin"), index);
  const { readGameFile } = await open();
  await assert.rejects(readGameFile("test"), /x\.bundle\.bin.*크기/);
  assert.deepEqual(await readdir(dir), ["_.index.bin"]);
});

test("bad index references, directory lengths and unsafe paths are replaced before use", async t => {
  const { open, dir, fetch } = await cache(t, index);
  const file = path.join(dir, "_.index.bin");
  const bad = [
    fileIndex({ bundleId: 1 }), fileIndex({ bundleId: 0xffffffff }),
    fileIndex({ offset: 4, length: 2 }), fileIndex({ length: 0xffffffff }),
    fileIndex({ dirs: 1 }), fileIndex({ dirs: 0xffffffff }),
    ...["../x", "a//b", "a/./b", "x\\y", "x?y", "x#y", "x\0y", "%2e%2e/x"].map(name => fileIndex({ name })),
  ];
  for (const corrupt of bad) {
    await writeFile(file, bundle(corrupt));
    await open();
    assert.deepEqual(await readFile(file), index);
  }
  assert.equal(fetch.mock.callCount(), bad.length);
});

test("nested bundles use the PoE2 CDN and one flat cache entry", async t => {
  const { dir, fetch } = await cache(t, data);
  fetch.mock.mockImplementationOnce(async () => new Response(new Uint8Array(bundle(fileIndex({ name: "art/x" })))));
  const { readGameFile } = await openPatch("poe2", "1.0", dir);
  assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("abc"));
  assert.deepEqual(fetch.mock.calls.map(call => call.arguments[0]), [
    "https://patch-poe2.poecdn.com/1.0/Bundles2/_.index.bin",
    "https://patch-poe2.poecdn.com/1.0/Bundles2/art/x.bundle.bin",
  ]);
  assert.deepEqual(await readFile(path.join(dir, "poe2", "1.0", "art@x.bundle.bin")), data);
});

test("a permanent client error stops immediately and does not cache its body", async t => {
  const { dir, open, fetch } = await cache(t, index);
  fetch.mock.mockImplementationOnce(async () => new Response("denied", { status: 403 }));
  await assert.rejects(open(), /403/);
  assert.equal(fetch.mock.callCount(), 1);
  assert.deepEqual(await readdir(dir), []);
});

test("a literal @ in a bundle name cannot reuse a nested bundle's cache key", async t => {
  const { dir, open, fetch } = await cache(t, data);
  await writeFile(path.join(dir, "_.index.bin"), bundle(fileIndex({ name: "art@x" })));
  const nested = path.join(dir, "art@x.bundle.bin");
  const other = bundle(Buffer.from("other"));
  await writeFile(nested, other);
  const { readGameFile } = await open();
  assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("abc"));
  assert.deepEqual(await readFile(nested), other);
  assert.equal(fetch.mock.callCount(), 1);
});

test("network, 404 and 5xx failures retry without publishing the failed responses", async t => {
  const { dir, open, fetch } = await cache(t, index);
  fetch.mock.mockImplementationOnce(async () => { throw new TypeError("network"); });
  fetch.mock.mockImplementationOnce(async () => new Response("missing", { status: 404 }), 1);
  fetch.mock.mockImplementationOnce(async () => new Response("offline", { status: 503 }), 2);
  await open();
  assert.equal(fetch.mock.callCount(), 4);
  assert.deepEqual(await readFile(path.join(dir, "_.index.bin")), index);
});

test("a partial HTTP response is retried even if the fragment looks like a complete index", async t => {
  const { dir, open, fetch } = await cache(t, index);
  const partial = bundle(fileIndex({ name: "partial" }));
  fetch.mock.mockImplementationOnce(async () => new Response(new Uint8Array(partial), { status: 206 }));
  await open();
  assert.deepEqual(await readFile(path.join(dir, "_.index.bin")), index);
  assert.equal(fetch.mock.callCount(), 2);
});
