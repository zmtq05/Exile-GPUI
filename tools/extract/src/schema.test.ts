import assert from "node:assert/strict";
import { mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { test, type TestContext } from "node:test";
import { ensureSchema, parseSchemaSource } from "./schema.ts";

const url = "https://example.test/latest/schema.min.json";
const bytes = Buffer.from("abc");
const sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const sourceBody = `# schema.min.json 출처\n\n- 주소: ${url}\n- SHA-256: \`${sha256}\`\n`;

async function schemaPaths(t: TestContext): Promise<{ schemaPath: string; sourceMdPath: string }> {
  const dir = await mkdtemp(path.join(os.tmpdir(), "exile-schema-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const sourceMdPath = path.join(dir, "SOURCE.md");
  await writeFile(sourceMdPath, sourceBody);
  return { schemaPath: path.join(dir, "schema.min.json"), sourceMdPath };
}

const unexpectedFetch: typeof fetch = async () => assert.fail("fetch called with a local schema present");

test("parses the SOURCE.md URL and normalizes the SHA-256 from CRLF lines", () => {
  const source = sourceBody.replace(sha256, sha256.toUpperCase()).replaceAll("\n", "\r\n");
  assert.deepEqual(parseSchemaSource(source), { url, sha256 });
});

test("rejects missing, invalid, or duplicated SOURCE.md fields", () => {
  assert.throws(() => parseSchemaSource(`- SHA-256: \`${sha256}\``), /SOURCE\.md.*주소/);
  assert.throws(() => parseSchemaSource(sourceBody.replace(url, "file:///schema.min.json")), /SOURCE\.md.*주소/);
  assert.throws(() => parseSchemaSource(`- 주소: ${url}`), /SOURCE\.md.*SHA-256/);
  assert.throws(() => parseSchemaSource(sourceBody.replace(sha256, "a".repeat(63))), /SOURCE\.md.*SHA-256/);
  assert.throws(() => parseSchemaSource(`${sourceBody}- SHA-256: \`${sha256}\`\n`), /SOURCE\.md.*SHA-256/);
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

  await assert.rejects(ensureSchema({ ...paths, fetchImpl: unexpectedFetch }), /SHA-256.*SOURCE\.md.*수동 수정/);
  assert.deepEqual(await readFile(paths.schemaPath), edited);
});

test("downloads a missing schema from the SOURCE.md URL and saves verified bytes", async (t) => {
  const paths = await schemaPaths(t);
  const fetchImpl: typeof fetch = async (input) => {
    assert.equal(input, url);
    return new Response("abc");
  };

  assert.deepEqual(await ensureSchema({ ...paths, fetchImpl }), { bytes, sha256 });
  assert.deepEqual(await readFile(paths.schemaPath), bytes);
  assert.deepEqual((await readdir(path.dirname(paths.schemaPath))).sort(), ["SOURCE.md", "schema.min.json"]);
});

test("rejects a download hash mismatch and leaves the schema absent", async (t) => {
  const paths = await schemaPaths(t);
  const fetchImpl: typeof fetch = async () => new Response("upstream changed");

  await assert.rejects(ensureSchema({ ...paths, fetchImpl }), /SHA-256.*latest.*SOURCE\.md를 갱신/);
  assert.deepEqual(await readdir(path.dirname(paths.schemaPath)), ["SOURCE.md"]);
});
