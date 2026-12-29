import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { test, type TestContext } from "node:test";
import { openPatch } from "./bundles.ts";

// Oodle의 비압축 블록으로 실제 번들 디코더를 거친다.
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

// "test" 파일은 x.bundle.bin의 첫 청크에만 걸친다.
const index = bundle(Buffer.concat([
  words(1, 1), Buffer.from("x"), words(5),
  words(1), Buffer.from("8dcd66b69382cfe1", "hex"), words(0, 0, 3),
  words(0),
]));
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
  broken[68] = 0; // 첫 청크의 Oodle 헤더
  const { dir, open } = await cache(t, broken);
  await writeFile(path.join(dir, "_.index.bin"), index);
  const file = path.join(dir, "x.bundle.bin");
  const previous = data.subarray(0, -1);
  await writeFile(file, previous);
  const { readGameFile } = await open();
  await assert.rejects(readGameFile("test"), /Failed to decode/);
  assert.deepEqual(await readFile(file), previous);
});
