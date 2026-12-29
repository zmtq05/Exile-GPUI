import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { test, type TestContext } from "node:test";
import { ensureSchema, parseSchemaSource } from "./schema.ts";

const url = "https://example.test/latest/schema.min.json";
const bytes = Buffer.from("abc");
const sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const sourceBody = JSON.stringify({ url, sha256 });

async function schemaPaths(t: TestContext): Promise<{ schemaPath: string; sourcePath: string }> {
  const dir = await mkdtemp(path.join(os.tmpdir(), "exile-schema-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const sourcePath = path.join(dir, "source.json");
  await writeFile(sourcePath, sourceBody);
  return { schemaPath: path.join(dir, "schema.min.json"), sourcePath };
}

const unexpectedFetch: typeof fetch = async () => assert.fail("fetch called with a local schema present");

test("reads the URL and SHA-256 from source.json", () => {
  assert.deepEqual(parseSchemaSource(sourceBody), { url, sha256 });
});

test("rejects missing or invalid source.json fields", () => {
  assert.throws(() => parseSchemaSource(JSON.stringify({ sha256 })), /source\.json.*url/);
  assert.throws(() => parseSchemaSource(JSON.stringify({ url: "file:///schema.min.json", sha256 })), /source\.json.*url/);
  assert.throws(() => parseSchemaSource(JSON.stringify({ url })), /source\.json.*sha256/);
  assert.throws(() => parseSchemaSource(JSON.stringify({ url, sha256: "a".repeat(63) })), /source\.json.*sha256/);
  assert.throws(() => parseSchemaSource(JSON.stringify({ url, sha256: sha256.toUpperCase() })), /source\.json.*sha256/);
});

test("returns the verified local schema without downloading it", async (t) => {
  const paths = await schemaPaths(t);
  await writeFile(paths.schemaPath, bytes);

  assert.deepEqual(await ensureSchema({ ...paths, fetchImpl: unexpectedFetch }), { bytes, sha256 });
});

test("rejects a local hash mismatch and preserves the existing file", async (t) => {
  const paths = await schemaPaths(t);
  const edited = Buffer.from("edited");
  await writeFile(paths.schemaPath, edited);

  await assert.rejects(ensureSchema({ ...paths, fetchImpl: unexpectedFetch }), /SHA-256.*source\.json.*수동 수정/);
  assert.deepEqual(await readFile(paths.schemaPath), edited);
});

test("downloads a missing schema from the source.json URL and saves verified bytes", async (t) => {
  const paths = await schemaPaths(t);
  const abandoned = path.join(path.dirname(paths.schemaPath), ".schema-aB12Cd");
  await mkdir(abandoned);
  await writeFile(path.join(abandoned, "schema"), "a");
  const fetchImpl: typeof fetch = async (input) => {
    assert.equal(input, url);
    return new Response("abc");
  };

  assert.deepEqual(await ensureSchema({ ...paths, fetchImpl }), { bytes, sha256 });
  assert.deepEqual(await readFile(paths.schemaPath), bytes);
  assert.equal(await readFile(paths.sourcePath, "utf8"), sourceBody);
  assert.deepEqual((await readdir(path.dirname(paths.schemaPath))).sort(), ["schema.min.json", "source.json"]);
});

test("rejects a download hash mismatch and leaves the schema absent", async (t) => {
  const paths = await schemaPaths(t);
  const fetchImpl: typeof fetch = async () => new Response("upstream changed");

  await assert.rejects(ensureSchema({ ...paths, fetchImpl }), /SHA-256.*latest.*source\.json을 갱신/);
  assert.deepEqual(await readdir(path.dirname(paths.schemaPath)), ["source.json"]);
});
