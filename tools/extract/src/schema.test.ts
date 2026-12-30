import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { test, type TestContext } from "node:test";
import { ensureSchema, parseSchema, parseSchemaSource } from "./schema.ts";

const url = "https://example.test/latest/schema.min.json";
const column = { name: "Name", type: "string", array: false, interval: false, localized: true };
const table = { name: "Words", validFor: 1, columns: [column] };
const schema = { version: 7, tables: [table] };
const bytes = Buffer.from(JSON.stringify(schema));
const digest = (data: Buffer) => createHash("sha256").update(data).digest("hex");
const sha256 = digest(bytes);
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
  for (const text of ["{", "null", "[]", "false", ""]) {
    assert.throws(() => parseSchemaSource(text), /source\.json/);
  }
  for (const bad of ["http:///x", "https://example.test\\x", "http://name@example.test/x"]) {
    assert.throws(() => parseSchemaSource(JSON.stringify({ url: bad, sha256 })), /source\.json.*url/);
  }
});

test("returns the verified local schema without downloading it", async (t) => {
  const paths = await schemaPaths(t);
  await writeFile(paths.schemaPath, bytes);

  assert.deepEqual(await ensureSchema({ ...paths, fetchImpl: unexpectedFetch }), { schema, sha256 });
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
    return new Response(new Uint8Array(bytes));
  };

  assert.deepEqual(await ensureSchema({ ...paths, fetchImpl }), { schema, sha256 });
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

test("malformed schema data is not cached even if source.json pins those bytes", async t => {
  const paths = await schemaPaths(t);
  for (const raw of [Buffer.from("{"), Buffer.of(0xed), Buffer.from("null"), Buffer.from('{"version":7}'), Buffer.from('{"version":8,"tables":[]}')]) {
    await writeFile(paths.sourcePath, JSON.stringify({ url, sha256: digest(raw) }));
    const fetchImpl = async () => new Response(new Uint8Array(raw));
    await assert.rejects(ensureSchema({ ...paths, fetchImpl }), /schema\.min\.json/);
    assert.deepEqual(await readdir(path.dirname(paths.schemaPath)), ["source.json"]);
  }
});

test("a failed or partial response never replaces the missing schema", async t => {
  const paths = await schemaPaths(t);
  for (const status of [206, 404, 503]) {
    const fetchImpl = async () => new Response(new Uint8Array(bytes), { status });
    await assert.rejects(ensureSchema({ ...paths, fetchImpl }), new RegExp(`HTTP ${status}`));
    assert.deepEqual(await readdir(path.dirname(paths.schemaPath)), ["source.json"]);
  }
});

test("schema tables may share a name only for disjoint games", () => {
  const parse = (...tables: unknown[]) => parseSchema(Buffer.from(JSON.stringify({ version: 7, tables })));
  assert.equal(parse(table, { ...table, validFor: 2 }).tables.length, 2);
  for (const invalid of [null, {}, { ...table, columns: [] }, { ...table, name: null }, { ...table, validFor: 4 }]) {
    assert.throws(() => parse(invalid), /schema\.min\.json/);
  }
  assert.throws(() => parse(table, { ...table, validFor: 3 }), /Words/);
});

test("column shape, flags and names must preserve a unique row object", () => {
  const parse = (...columns: unknown[]) => parseSchema(Buffer.from(JSON.stringify({ version: 7, tables: [{ ...table, columns }] })));
  const anonymous = { ...column, name: null };
  assert.equal(parse(anonymous, anonymous, column).tables[0].columns.length, 3);
  for (const bad of [null, {}, column, { ...column, name: "_index" }, { ...column, name: "__proto__" },
    { ...anonymous, type: "u128" }, { ...anonymous, type: "array" }, { ...anonymous, array: 1 },
    { ...anonymous, localized: undefined }, { ...anonymous, interval: true }, { ...anonymous, interval: "false" }]) {
    assert.throws(() => parse(column, bad), /schema\.min\.json.*Words/);
  }
});
