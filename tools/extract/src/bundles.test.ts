import assert from "node:assert/strict";
import fs from "node:fs";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { syncBuiltinESMExports } from "node:module";
import os from "node:os";
import path from "node:path";
import { test, type TestContext } from "node:test";
import { markAsUntransferable } from "node:worker_threads";
import { sha256 } from "./schema.ts";
import { isGamePath, openExtraction, openPatch, parsePatch, rawPatchDir, releaseIndex, REPO_ROOT } from "./bundles.ts";

function bundle(...chunks: Buffer[]): Buffer {
  const header = Buffer.alloc(60 + 4 * chunks.length);
  const size = chunks.reduce((sum, chunk) => sum + chunk.length, 0);
  const compressed = size + 2 * chunks.length;
  header.writeUInt32LE(size, 0);
  header.writeUInt32LE(compressed, 4);
  header.writeUInt32LE(header.length - 12, 8);
  header.writeUInt32LE(size, 20);
  header.writeUInt32LE(compressed, 28);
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

const testFileKey = Buffer.from("8dcd66b69382cfe1", "hex");

function fileIndex({ name = "x", size = 5, bundleId = 0, offset = 0, length = 3, dirs = 0 } = {}) {
  return Buffer.concat([
    words(1, Buffer.byteLength(name)), Buffer.from(name), words(size),
    words(1), testFileKey, words(bundleId, offset, length),
    words(dirs),
  ]);
}

const index = bundle(fileIndex());
const data = bundle(Buffer.from("abc"), Buffer.from("de"));

async function cache(t: TestContext, download: Buffer) {
  const log = t.mock.method(console, "log", () => {});
  const warn = t.mock.method(console, "warn", () => {});
  const root = await mkdtemp(path.join(os.tmpdir(), "exile-bundles-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const patch = "3.99.1";
  const dir = path.join(root, patch);
  await mkdir(dir);
  const fetch = t.mock.method(globalThis, "fetch", async () => new Response(new Uint8Array(download)));
  t.mock.method(globalThis, "setTimeout", (callback: () => void) => queueMicrotask(callback));
  const open = (paths?: readonly string[]) => openPatch("poe1", patch, root, paths);
  const extract = (paths?: readonly string[]) => openExtraction("poe1", patch, paths, root);
  return { dir, open, extract, fetch, log, warn };
}

test("game paths reject empty and dot segments without rejecting embedded dots", () => {
  for (const part of ["", ".", "..", "\0", "\\", ":", "?", "#", "%", "\x1f"]) {
    for (const name of [part, part + "/x", "x/" + part, "x/" + part + "/y"]) {
      assert.equal(isGamePath(name), false, JSON.stringify(name));
    }
  }
  for (const name of ["...", ".images/2..", "한글/.../a@b.dds", "x/.hidden/a.b.c"]) {
    assert.equal(isGamePath(name), true, name);
  }
});

test("a truncated cached index is replaced once and the repaired cache is reused", async t => {
  const { dir, open, fetch, log, warn } = await cache(t, index);
  const file = path.join(dir, "_.index.bin");
  await writeFile(file, index.subarray(0, 12));
  await open();
  assert.deepEqual(await readFile(file), index);
  await open();
  assert.equal(fetch.mock.callCount(), 1);
  assert.equal(warn.mock.callCount(), 1);
  assert.ok(warn.mock.calls[0].arguments[0].includes(file));
  assert.equal(log.mock.callCount(), 1);
  assert.match(log.mock.calls[0].arguments[0], /\/3\.99\.1\/Bundles2\/_\.index\.bin/);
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
    await assert.rejects(openExtraction("poe2", patch, undefined, dir), /패치 번호/);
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

test("file lookup only matches keys at the start of a record", async t => {
  const { open, dir, fetch } = await cache(t, data);
  const bundleId = testFileKey[testFileKey.length - 1];
  const bundles = Array.from({ length: bundleId + 1 }, (_, i) => {
    const name = Buffer.from(String(i));
    return Buffer.concat([words(name.length), name, words(5)]);
  });
  const shifted = Buffer.concat([words(bundles.length), ...bundles, words(1),
    Buffer.of(0), testFileKey.subarray(0, -1), words(bundleId, 0, 3), words(0)]);
  await writeFile(path.join(dir, "_.index.bin"), bundle(shifted));
  const { readGameFile } = await open();
  assert.equal(await readGameFile("test"), null);
  assert.equal(fetch.mock.callCount(), 0);
});

test("the lookup preserves the compressed index and cached hash input", async t => {
  const padded = bundle(Buffer.concat([fileIndex({ dirs: 1 }), Buffer.alloc(20)]));
  const { open, dir } = await cache(t, data);
  const file = path.join(dir, "_.index.bin");
  await writeFile(file, padded);
  const { indexBin, readGameFile } = await open();
  assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("abc"));
  assert.equal(await readGameFile("absent"), null);
  assert.deepEqual(Buffer.from(indexBin), padded);
  assert.deepEqual(await readFile(file), padded);
});

test("releasing the downloaded index leaves lookups and the on-disk hash input intact", async t => {
  const { dir, open, fetch } = await cache(t, index);
  await writeFile(path.join(dir, "x.bundle.bin"), data);
  const { indexBin, readGameFile } = await open();
  assert.ok(index.equals(indexBin));
  releaseIndex(indexBin);
  assert.equal(indexBin.byteLength, 0);
  assert.equal(await readGameFile("unknown"), null);
  assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("abc"));
  assert.deepEqual(await readFile(path.join(dir, "_.index.bin")), index);
  const cached = await open();
  assert.ok(index.equals(cached.indexBin));
  releaseIndex(cached.indexBin);
  assert.deepEqual(await cached.readGameFile("test"), new TextEncoder().encode("abc"));
  assert.equal(fetch.mock.callCount(), 1);
});

test("releasing an index never detaches partial views, shared memory or marked buffers", () => {
  const marked = new Uint8Array(index);
  markAsUntransferable(marked.buffer);
  const shared = new Uint8Array(new SharedArrayBuffer(index.length));
  shared.set(index);
  const storage = new Uint8Array(index.length + 1);
  storage.set(index);
  storage[index.length] = 123;
  for (const view of [storage.subarray(0, index.length), shared, marked]) {
    releaseIndex(view);
    assert.ok(index.equals(view));
  }
  assert.equal(storage[index.length], 123);
});

test("a cached index with inconsistent header length or 64-bit sizes is refreshed", async t => {
  const { open, dir, fetch } = await cache(t, index);
  const file = path.join(dir, "_.index.bin");
  for (const offset of [8, 20, 24, 28, 32]) {
    const bytes = Buffer.from(index);
    bytes[offset] ^= 1;
    await writeFile(file, bytes);
    await open();
    assert.deepEqual(await readFile(file), index);
  }
  assert.equal(fetch.mock.callCount(), 5);
});

test("a streamed index preserves lookups and its compressed hash at every short chunk boundary", async t => {
  const { dir, extract, fetch } = await cache(t, index);
  await writeFile(path.join(dir, "x.bundle.bin"), data);
  const raw = Buffer.concat([fileIndex({ dirs: 1 }), Buffer.alloc(23, 1)]);
  for (let n = 1; n <= raw.length; n++) {
    const bytes = bundle(...Array.from({ length: Math.ceil(raw.length / n) }, (_, i) => raw.subarray(i * n, (i + 1) * n)));
    await writeFile(path.join(dir, "_.index.bin"), bytes);
    const { indexSha, readGameFile } = await extract(["test", "absent"]);
    assert.equal(indexSha, sha256(bytes));
    assert.equal(await readGameFile("absent"), null);
    assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("abc"));
    const assets = await extract();
    assert.equal(assets.indexSha, undefined);
    assert.deepEqual(await assets.readGameFile("test"), new TextEncoder().encode("abc"));
  }
  assert.equal(fetch.mock.callCount(), 0);
});

test("the CLI refreshes corrupt indexes but propagates local I/O errors", async t => {
  const { dir, extract, fetch } = await cache(t, index);
  const cached = path.join(dir, "_.index.bin");
  await mkdir(cached);
  await assert.rejects(extract(), /일반 파일|EISDIR|EPERM|EACCES/);
  assert.equal(fetch.mock.callCount(), 0);
  await rm(cached, { recursive: true });
  const broken = fileIndex();
  broken[8] = 0xff;
  const negative = Buffer.from(index);
  negative.writeInt32LE(-1, 36);
  for (const raw of [null, index.subarray(0, 28), index.subarray(0, -1), negative, bundle(broken)]) {
    if (raw) await writeFile(cached, raw);
    const { indexSha } = await extract(["test"]);
    assert.equal(indexSha, sha256(index));
    assert.deepEqual(await readFile(cached), index);
  }
  assert.equal(fetch.mock.callCount(), 5);
});

test("a failed CLI index refresh preserves the corrupt cache and retries without a stale digest", async t => {
  const { dir, extract, fetch } = await cache(t, bundle(fileIndex({ dirs: 2 })));
  const cached = path.join(dir, "_.index.bin");
  const previous = index.subarray(0, -1);
  await writeFile(cached, previous);
  await assert.rejects(extract(["test"]), /4번 시도/);
  assert.deepEqual(await readFile(cached), previous);
  fetch.mock.mockImplementation(async () => new Response(new Uint8Array(index)));
  const { indexSha } = await extract(["test"]);
  assert.equal(indexSha, sha256(index));
  assert.deepEqual(await readFile(cached), index);
  assert.equal(fetch.mock.callCount(), 5);
});

function chunked(bytes: Buffer) {
  const size = 256 * 1024;
  return bundle(...Array.from({ length: Math.ceil(bytes.length / size) },
    (_, i) => bytes.subarray(i * size, (i + 1) * size)));
}

test("a late file record survives multiple windows and a broken unused suffix is still rejected", async t => {
  const raw = Buffer.alloc(12 * 1024 * 1024);
  const count = 210_000;
  const head = Buffer.concat([words(1, 1), Buffer.from("x"), words(5, count)]);
  head.copy(raw);
  const last = head.length + 20 * (count - 1);
  Buffer.from("8dcd66b69382cfe1", "hex").copy(raw, last);
  words(0, 1, 3, 1).copy(raw, last + 8);
  const bytes = chunked(raw);
  const { open, extract, dir, fetch } = await cache(t, index);
  const cached = path.join(dir, "_.index.bin");
  await writeFile(cached, bytes);
  await writeFile(path.join(dir, "x.bundle.bin"), data);
  const { indexBin, readGameFile } = await open();
  assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("bcd"));
  assert.ok(bytes.equals(indexBin));
  assert.equal(fetch.mock.callCount(), 0);
  const selected = await open(["TEST", "absent"]);
  releaseIndex(selected.indexBin);
  assert.deepEqual(await selected.readGameFile("test"), new TextEncoder().encode("bcd"));
  assert.equal(await selected.readGameFile("absent"), null);
  await assert.rejects(selected.readGameFile("undeclared"), /undeclared/);
  const streamed = await extract(["test"]);
  assert.equal(streamed.indexSha, sha256(bytes));
  assert.deepEqual(await streamed.readGameFile("test"), new TextEncoder().encode("bcd"));
  bytes[bytes.length - 256 * 1024 - 2] = 0;
  for (const paths of [undefined, ["test"]]) {
    await writeFile(cached, bytes);
    await open(paths);
    assert.deepEqual(await readFile(cached), index);
    await writeFile(cached, bytes);
    await extract(paths);
    assert.deepEqual(await readFile(cached), index);
  }
  assert.equal(fetch.mock.callCount(), 4);
});

test("filtered lookup keeps the first match across windows and checks unrequested records", async t => {
  const count = 420_000;
  const head = Buffer.concat([words(1, 1), Buffer.from("x"), words(5, count)]);
  const raw = Buffer.alloc(head.length + 20 * count + 4);
  head.copy(raw);
  const key = Buffer.from("8dcd66b69382cfe1", "hex");
  const last = head.length + 20 * (count - 1);
  Buffer.concat([key, words(0, 1, 1)]).copy(raw, head.length);
  Buffer.concat([key, words(0, 4, 1)]).copy(raw, last);
  const { open, extract, dir, fetch } = await cache(t, index);
  const cached = path.join(dir, "_.index.bin");
  await writeFile(cached, chunked(raw));
  await writeFile(path.join(dir, "x.bundle.bin"), data);
  const { readGameFile } = await open(["test", "TEST"]);
  assert.deepEqual(await readGameFile("test"), Uint8Array.of(98));
  const streamed = await extract(["test"]);
  assert.deepEqual(await streamed.readGameFile("test"), Uint8Array.of(98));
  assert.equal(fetch.mock.callCount(), 0);
  raw.writeInt32LE(1, head.length + 20 * 210_000 + 8);
  await writeFile(cached, chunked(raw));
  await open(["test"]);
  assert.equal(fetch.mock.callCount(), 1);
  assert.deepEqual(await readFile(cached), index);
});

test("bundle names may cross the first 4 MiB of an index", async t => {
  const names = Array.from({ length: 32_768 }, (_, i) =>
    Buffer.concat([words(120), Buffer.from(String(i).padStart(120, "x")), words(5)]));
  const raw = Buffer.concat([
    words(names.length + 1), ...names, words(1), Buffer.from("x"), words(5, 1),
    Buffer.from("8dcd66b69382cfe1", "hex"), words(names.length, 0, 3, 0),
  ]);
  const { open, extract, dir, fetch } = await cache(t, data);
  await writeFile(path.join(dir, "_.index.bin"), chunked(raw));
  const { readGameFile } = await open();
  assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("abc"));
  const streamed = await extract(["test"]);
  assert.deepEqual(await streamed.readGameFile("test"), new TextEncoder().encode("abc"));
  assert.equal(fetch.mock.callCount(), 1);
});

test("lookup matches all eight key bytes for UTF-8 paths and variable-length tails", async t => {
  // Known little-endian keys from pathofexile-dat 16.0.1.
  const paths = [
    ["1", "e182c2383664211e"], ["ab", "91ad1a9bc6888fbf"], ["abc", "689452dabe790bb5"],
    ["test", "8dcd66b69382cfe1"], ["12345", "160dccfc0d7359b5"], ["poeone", "77a3193b72285c4a"],
    ["strings", "9d9cf9d23bcf2ced"], ["path/dat", "b0bac541bdb4438b"],
    ["Data/Balance/Korean/WorldAreas.datc64", "a01f480c44321ae8"], ["Data/한글.datc64", "5616c56205397440"],
  ];
  const records = paths.map(([, key], i) => Buffer.concat([Buffer.from(key, "hex"), words(1, i, 1)]));
  const collision = Buffer.concat([Buffer.from("8dcd66b600000000", "hex"), words(0, 0, 1)]);
  const raw = Buffer.concat([
    words(2, 1), Buffer.from("x"), words(5, 1), Buffer.from("y"), words(paths.length),
    words(records.length + 1), ...records, collision, words(0),
  ]);
  const { open, dir, fetch } = await cache(t, data);
  await writeFile(path.join(dir, "_.index.bin"), bundle(raw));
  await writeFile(path.join(dir, "y.bundle.bin"), bundle(Buffer.from(paths.map((_, i) => i))));
  for (const selection of [undefined, [...paths.map(([name]) => name), "not present"]]) {
    const { readGameFile } = await open(selection);
    for (const [i, [name]] of paths.entries()) {
      assert.deepEqual(await readGameFile(name.toUpperCase()), Uint8Array.of(i));
    }
    assert.equal(await readGameFile("not present"), null);
  }
  assert.equal(fetch.mock.callCount(), 0);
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
    Buffer.concat([words(1, 1), Buffer.from("x"), words(5, 0, 0)]),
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

test("a cached slice starts inside a later chunk and ends on or across its boundary", async t => {
  const chunks = ["1234", "abcd", "wxyz", "한"].map(text => Buffer.from(text));
  const raw = Buffer.concat(chunks);
  const { dir, extract, fetch } = await cache(t, bundle(...chunks));
  const cached = path.join(dir, "x.bundle.bin");
  for (const [offset, length] of [[6, 2], [5, 7], [7, 8], [8, 4], [12, 3], [15, 0]]) {
    await writeFile(path.join(dir, "_.index.bin"), bundle(fileIndex({ size: raw.length, offset, length })));
    for (const paths of [undefined, ["test"]]) {
      const { readGameFile } = await extract(paths);
      assert.deepEqual(await readGameFile("test"), new Uint8Array(raw.subarray(offset, offset + length)));
    }
  }
  assert.deepEqual(await readFile(cached), bundle(...chunks));
  assert.equal(fetch.mock.callCount(), 1);
});

test("a bad size outside the requested span triggers repair before returning the slice", async t => {
  const packed = bundle(Buffer.from("abc"), Buffer.from("def"), Buffer.from("g"));
  const { dir, extract, fetch } = await cache(t, packed);
  await writeFile(path.join(dir, "_.index.bin"), bundle(fileIndex({ size: 7, offset: 3, length: 3 })));
  const file = path.join(dir, "x.bundle.bin");
  const { readGameFile } = await extract();
  for (const pos of [60, 68]) {
    const bad = Buffer.from(packed);
    bad.writeInt32LE(0, pos);
    await writeFile(file, bad);
    assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("def"));
    assert.deepEqual(await readFile(file), packed);
  }
  assert.equal(fetch.mock.callCount(), 2);
});

test("reuse writes only the supplied window, clips the result and leaves small views alone", async t => {
  const { dir, extract, fetch } = await cache(t, data);
  for (const length of [2, 3]) {
    await writeFile(path.join(dir, "_.index.bin"), bundle(fileIndex({ offset: 2, length })));
    const { readGameFile } = await extract(["test", "missing"]);
    const storage = new Uint8Array(8).fill(9);
    const view = storage.subarray(2, 7);
    const expected = storage.slice();
    assert.equal(await readGameFile("missing", view), null);
    assert.deepEqual(storage, expected);
    const bytes = new TextEncoder().encode("cde".slice(0, length));
    expected.set(bytes, 2);
    const out = await readGameFile("test", view);
    assert.ok(out);
    assert.equal(out.buffer, storage.buffer);
    assert.deepEqual(out, bytes);
    assert.deepEqual(storage, expected);
    const separate = await readGameFile("test", storage.subarray(1, length));
    assert.ok(separate);
    assert.notEqual(separate.buffer, storage.buffer);
    assert.deepEqual(separate, bytes);
    assert.deepEqual(storage, expected);
  }
  assert.equal(fetch.mock.callCount(), 1);
});

test("partial bundle reads handle short reads, skip unrelated chunks and propagate disk errors", async t => {
  const chunks = [Buffer.from("abc"), Buffer.from("def"), Buffer.from("ghi")];
  const packed = bundle(...chunks);
  const { dir, extract, fetch } = await cache(t, packed);
  await writeFile(path.join(dir, "_.index.bin"), bundle(fileIndex({ size: 9, offset: 4, length: 1 })));
  await writeFile(path.join(dir, "x.bundle.bin"), packed);
  const { readGameFile } = await extract();
  const read = fs.readSync;
  let total = 0;
  let fail = false;
  const short = t.mock.method(fs, "readSync", (fd: number, out: Uint8Array, pos: number, len: number, at: number) => {
    if (fail) throw Object.assign(new Error("disk error"), { code: "EIO", syscall: "read" });
    const n = read(fd, out, pos, Math.min(2, len), at);
    total += n;
    return n;
  });
  syncBuiltinESMExports();
  try {
    assert.deepEqual(await readGameFile("test"), new TextEncoder().encode("e"));
    const headerBytes = 60 + chunks.length * 4;
    const compressedMiddleBytes = 2 + chunks[1].length;
    assert.equal(total, headerBytes + compressedMiddleBytes);
    fail = true;
    await assert.rejects(readGameFile("test"), /disk error/);
    assert.equal(fetch.mock.callCount(), 0);
  } finally {
    short.mock.restore();
    syncBuiltinESMExports();
  }
});
