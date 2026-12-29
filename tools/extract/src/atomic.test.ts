import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import fs from "node:fs/promises";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { test, type TestContext } from "node:test";
import { atomicWriteFile } from "./atomic.ts";
import { publishDirectory } from "./publish.ts";

async function fixture(t: TestContext): Promise<string> {
  const root = await mkdtemp(path.join(os.tmpdir(), "extract-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  return root;
}

test("Windows retries transient rename failures", { skip: process.platform !== "win32" }, async t => {
  const root = await fixture(t);
  const target = path.join(root, "pin.json");
  const rename = t.mock.method(fs, "rename");
  for (const [i, code] of ["EPERM", "EBUSY", "EACCES"].entries()) {
    rename.mock.mockImplementationOnce(async () => { throw Object.assign(new Error(code), { code }); }, i);
  }
  await atomicWriteFile(target, "complete");
  assert.equal(rename.mock.callCount(), 4);
  assert.equal(await readFile(target, "utf8"), "complete");
});

test("replacement stays invisible until the last chunk and preserves a concurrent writer's temp", async (t) => {
  const root = await fixture(t);
  const target = path.join(root, "pin.json");
  await writeFile(target, "old");
  async function* chunks() {
    yield Buffer.from("first");
    assert.equal(await readFile(target, "utf8"), "old");
    await atomicWriteFile(target, "other");
    assert.equal(await readFile(target, "utf8"), "other");
    yield Buffer.from("second");
  }
  await atomicWriteFile(target, chunks());
  assert.equal(await readFile(target, "utf8"), "firstsecond");
  assert.deepEqual(await readdir(root), ["pin.json"]);
});

test("a failed write preserves the old file and a retry clears orphaned bytes", async (t) => {
  const root = await fixture(t);
  const target = path.join(root, "index.bin");
  await writeFile(target, "old");
  async function* interrupted() {
    yield Buffer.from("partial");
    throw new Error("interrupted");
  }
  await assert.rejects(atomicWriteFile(target, interrupted()), /interrupted/);
  assert.equal(await readFile(target, "utf8"), "old");
  assert.deepEqual(await readdir(root), ["index.bin"]);
  await writeFile(path.join(root, `.index.bin.tmp-2147483647-${randomUUID()}`), "partial");
  await atomicWriteFile(target, Buffer.from("complete"));
  assert.equal(await readFile(target, "utf8"), "complete");
  assert.deepEqual(await readdir(root), ["index.bin"]);
});

test("a failed rename cleans the temp and leaves the conflicting directory intact", async (t) => {
  const root = await fixture(t);
  const target = path.join(root, "occupied");
  await mkdir(target);
  await writeFile(path.join(target, "keep"), "old");
  await assert.rejects(atomicWriteFile(target, "new"));
  assert.equal(await readFile(path.join(target, "keep"), "utf8"), "old");
  assert.deepEqual(await readdir(root), ["occupied"]);
});

test("partial icon builds and competing publishers leave the live set intact", async (t) => {
  const root = await fixture(t);
  const target = path.join(root, "icons");
  await atomicWriteFile(path.join(target, "old.dds"), "old");
  await assert.rejects(publishDirectory(target, async (dir) => {
    await atomicWriteFile(path.join(dir, "new.dds"), "partial");
    await assert.rejects(publishDirectory(target, async () => assert.fail()), /진행 중/);
    throw new Error("interrupted");
  }), /interrupted/);
  assert.deepEqual(await readdir(target), ["old.dds"]);
  await publishDirectory(target, (dir) => atomicWriteFile(path.join(dir, "new.dds"), "complete"));
  assert.deepEqual(await readdir(target), ["new.dds"]);
  assert.deepEqual(await readdir(root), ["icons"]);
});

const meta = { name: "extract-meta.json", contents: "new" };

test("failed recovery reports the staging path and preserves the build error", async t => {
  const root = await fixture(t);
  const stage = path.join(root, ".icons.stage");
  const original = new Error("build interrupted");
  await assert.rejects(publishDirectory(path.join(root, "icons"), async () => {
    await mkdir(path.join(stage, "metadata"));
    throw original;
  }), (error: unknown) => {
    assert.ok(error instanceof Error);
    assert.equal(error.cause, original);
    assert.match(error.message, /build interrupted/);
    assert.match(error.message, /EISDIR|ERR_FS_EISDIR/);
    assert.ok(error.message.includes(stage));
    return true;
  });
});

test("a process exiting mid-build releases its lock and the retry discards its staging tree", async (t) => {
  const root = await fixture(t);
  const target = path.join(root, "icons");
  await atomicWriteFile(path.join(target, "sheet"), "old");
  const child = spawnSync(process.execPath, [...process.execArgv.filter(arg => arg !== "--test"), "--input-type=module", "-e", `
    import { publishDirectory } from "${new URL("./publish.ts", import.meta.url).href}";
    import { writeFile } from "node:fs/promises";
    await publishDirectory(process.argv[1], async dir => {
      await writeFile(dir + "/partial", "incomplete");
      process.exit(42);
    });
  `, target], { encoding: "utf8", windowsHide: true });
  assert.equal(child.status, 42, child.stderr);
  await publishDirectory(target, async (dir) => {
    assert.deepEqual(await readdir(dir), []);
    assert.equal(await readFile(path.join(target, "sheet"), "utf8"), "old");
    await atomicWriteFile(path.join(dir, "sheet"), "new");
  });
  assert.deepEqual(await readdir(root), ["icons"]);
});

test("a legacy first install interrupted before metadata is not exposed after a failed retry", async (t) => {
  const root = await fixture(t);
  const target = path.join(root, "tables");
  await mkdir(path.join(root, ".tables-publish"));
  await atomicWriteFile(path.join(root, ".tables-aB1234", meta.name), "pending");
  await atomicWriteFile(path.join(target, "table"), "unpublished");
  await assert.rejects(publishDirectory(target, async () => { throw new Error("offline"); }), /offline/);
  assert.deepEqual(await readdir(root), []);
});

test("a metadata rename failure rolls back the installed tables", async (t) => {
  const root = await fixture(t);
  const target = path.join(root, "tables");
  await atomicWriteFile(path.join(target, "table"), "old");
  await mkdir(path.join(root, meta.name));
  await assert.rejects(publishDirectory(target, async (dir) => {
    await atomicWriteFile(path.join(dir, "table"), "new");
    return meta;
  }));
  assert.equal(await readFile(path.join(target, "table"), "utf8"), "old");
  assert.deepEqual((await readdir(root)).sort(), [meta.name, "tables"]);
});

for (const phase of ["moved", "installed", "committed"]) {
  test(`retry reconciles tables and metadata after crash: ${phase}`, async (t) => {
    const root = await fixture(t);
    const target = path.join(root, "tables");
    const stage = path.join(root, ".tables.stage");
    await atomicWriteFile(path.join(stage, "previous", "table"), "old");
    await atomicWriteFile(path.join(phase === "moved" ? path.join(stage, "next") : target, "table"), "new");
    const expected = phase === "committed" ? "new" : "old";
    await writeFile(path.join(root, meta.name), expected);
    if (phase !== "committed") await writeFile(path.join(stage, "metadata"), "new");
    await publishDirectory(target, async (dir) => {
      assert.equal(await readFile(path.join(target, "table"), "utf8"), expected);
      assert.equal(await readFile(path.join(root, meta.name), "utf8"), expected);
      await atomicWriteFile(path.join(dir, "table"), "retry");
      return { ...meta, contents: "retry" };
    });
    assert.equal(await readFile(path.join(target, "table"), "utf8"), "retry");
    assert.equal(await readFile(path.join(root, meta.name), "utf8"), "retry");
    assert.deepEqual((await readdir(root)).sort(), [meta.name, "tables"]);
  });
}

test("the previous extractor's abandoned lock and backup do not block retry", async (t) => {
  const root = await fixture(t);
  const target = path.join(root, "tables");
  await mkdir(path.join(root, ".tables-publish"));
  await atomicWriteFile(path.join(root, ".tables-aB1234-previous", "table"), "old");
  await atomicWriteFile(path.join(root, ".tables-aB1234", "tables", "table"), "partial");
  await publishDirectory(target, async (dir) => {
    assert.equal(await readFile(path.join(target, "table"), "utf8"), "old");
    await atomicWriteFile(path.join(dir, "table"), "new");
    return meta;
  });
  assert.deepEqual((await readdir(root)).sort(), [meta.name, "tables"]);
});
