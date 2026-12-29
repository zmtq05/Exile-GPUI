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

function simulatePlatform(t: TestContext, platform: NodeJS.Platform) {
  const original = Object.getOwnPropertyDescriptor(process, "platform")!;
  Object.defineProperty(process, "platform", { value: platform });
  t.after(() => { Object.defineProperty(process, "platform", original); });
}

test("Windows retries transient rename failures", async t => {
  const root = await fixture(t);
  const target = path.join(root, "pin.json");
  simulatePlatform(t, "win32");
  const rename = t.mock.method(fs, "rename");
  for (const [i, code] of ["EPERM", "EBUSY", "EACCES"].entries()) {
    rename.mock.mockImplementationOnce(async () => { throw Object.assign(new Error(code), { code }); }, i);
  }
  await atomicWriteFile(target, "complete");
  assert.equal(rename.mock.callCount(), 4);
  assert.equal(await readFile(target, "utf8"), "complete");
});

for (const [platform, code, attempts] of [
  ["win32", "EBUSY", 6], ["win32", "EXDEV", 1], ["linux", "EBUSY", 1],
] as const) {
  test(`${platform} stops after ${attempts} rename attempt(s) for ${code}`, async t => {
    const root = await fixture(t);
    const target = path.join(root, "pin.json");
    await writeFile(target, "old");
    simulatePlatform(t, platform);
    const rename = t.mock.method(fs, "rename", async () => { throw Object.assign(new Error(code), { code }); });
    await assert.rejects(atomicWriteFile(target, "new"), { code });
    assert.equal(rename.mock.callCount(), attempts);
    assert.equal(await readFile(target, "utf8"), "old");
    assert.deepEqual(await readdir(root), ["pin.json"]);
  });
}

test("an fsync failure closes and unlinks the temporary file before publication", async t => {
  const root = await fixture(t);
  const target = path.join(root, "pin.json");
  await writeFile(target, "old");
  const handle = await fs.open(target, "r");
  await handle.close();
  const sync = t.mock.method(Object.getPrototypeOf(handle), "sync", async () => { throw new Error("sync failed"); });
  const rename = t.mock.method(fs, "rename");
  await assert.rejects(atomicWriteFile(target, "new"), /sync failed/);
  assert.equal(sync.mock.callCount(), 1);
  assert.equal((sync.mock.calls[0].this as typeof handle).fd, -1);
  assert.equal(rename.mock.callCount(), 0);
  assert.equal(await readFile(target, "utf8"), "old");
  assert.deepEqual(await readdir(root), ["pin.json"]);
});

test("the fallback directory lock drops dead owners, excludes live owners and keeps unrelated files", async t => {
  const root = await fixture(t);
  const target = path.join(root, "icons");
  const unrelated = ".icons.lock-2147483647-backup";
  await writeFile(path.join(root, unrelated), "keep");
  await writeFile(path.join(root, `.icons.lock-2147483647-${randomUUID()}`), "");
  simulatePlatform(t, "darwin");
  await publishDirectory(target, async dir => {
    await assert.rejects(publishDirectory(target, async () => assert.fail()), /진행 중/);
    await writeFile(path.join(dir, "sheet"), "new");
  });
  assert.deepEqual((await readdir(root)).sort(), [unrelated, "icons"]);
  assert.equal(await readFile(path.join(target, "sheet"), "utf8"), "new");
});

test("a fallback lock requires a regular file and a PID that Node can query", async t => {
  const root = await fixture(t);
  const target = path.join(root, "icons");
  const other = path.join(root, `.icons.lock-4294967296-${randomUUID()}`);
  const directory = path.join(root, `.icons.lock-2147483647-${randomUUID()}`);
  await writeFile(other, "keep");
  await mkdir(directory);
  await writeFile(path.join(directory, "notes"), "keep");
  simulatePlatform(t, "darwin");
  await publishDirectory(target, async dir => writeFile(path.join(dir, "sheet"), "complete"));
  assert.equal(await readFile(path.join(target, "sheet"), "utf8"), "complete");
  assert.equal(await readFile(other, "utf8"), "keep");
  assert.equal(await readFile(path.join(directory, "notes"), "utf8"), "keep");
});

test("permission denied when probing another owner does not make its lock stale", async t => {
  const root = await fixture(t);
  const owner = `.icons.lock-123-${randomUUID()}`;
  await writeFile(path.join(root, owner), "");
  simulatePlatform(t, "darwin");
  const probe = t.mock.method(process, "kill", () => { throw Object.assign(new Error("denied"), { code: "EPERM" }); });
  await assert.rejects(publishDirectory(path.join(root, "icons"), async () => assert.fail()), /진행 중/);
  assert.deepEqual(probe.mock.calls.map(call => call.arguments), [[123, 0]]);
  assert.deepEqual(await readdir(root), [owner]);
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

test("cleanup ignores unrelated files that resemble an abandoned temp", async t => {
  const root = await fixture(t);
  const unrelated = path.join(root, `.pin.tmp-2147483647-${"a".repeat(36)}`);
  await writeFile(unrelated, "keep");
  await atomicWriteFile(path.join(root, "pin"), "new");
  assert.equal(await readFile(unrelated, "utf8"), "keep");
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

test("failure to install the staged directory restores both previous outputs", async t => {
  const root = await fixture(t);
  const target = path.join(root, "tables");
  await atomicWriteFile(path.join(target, "table"), "old");
  await writeFile(path.join(root, meta.name), "old metadata");
  const rename = fs.rename;
  t.mock.method(fs, "rename", async (from: string, to: string) => {
    if (from === path.join(root, ".tables.stage", "next")) throw new Error("install failed");
    return rename(from, to);
  });
  await assert.rejects(publishDirectory(target, async dir => {
    await writeFile(path.join(dir, "table"), "new");
    return meta;
  }), /install failed/);
  assert.equal(await readFile(path.join(target, "table"), "utf8"), "old");
  assert.equal(await readFile(path.join(root, meta.name), "utf8"), "old metadata");
  assert.deepEqual((await readdir(root)).sort(), [meta.name, "tables"]);
});

test("a metadata path cannot escape the output directory", async t => {
  const root = await fixture(t);
  const target = path.join(root, "patch", "tables");
  const other = path.join(root, "keep.json");
  await atomicWriteFile(path.join(target, "table"), "old");
  await writeFile(other, "keep");
  for (const name of ["../keep.json", "..\\keep.json", "tables/new.json", "C:relative"]) {
    await assert.rejects(publishDirectory(target, async () => ({ ...meta, name })), /메타데이터/);
    assert.equal(await readFile(other, "utf8"), "keep");
    assert.equal(await readFile(path.join(target, "table"), "utf8"), "old");
  }
});

test("a conflicting file at the directory target is left intact", async t => {
  const root = await fixture(t);
  const target = path.join(root, "icons");
  await writeFile(target, "keep");
  await assert.rejects(publishDirectory(target, async () => {}), /디렉터리/);
  assert.equal(await readFile(target, "utf8"), "keep");
  assert.deepEqual(await readdir(root), ["icons"]);
});

test("recovery does not move live data into a linked staging directory", async t => {
  const root = await fixture(t);
  const target = path.join(root, "tables");
  const other = path.join(root, "other");
  await atomicWriteFile(path.join(target, "table"), "old");
  await atomicWriteFile(path.join(other, "metadata"), "unrelated");
  await fs.symlink(other, path.join(root, ".tables.stage"), "junction");
  await assert.rejects(publishDirectory(target, async () => meta), /디렉터리/);
  assert.equal(await readFile(path.join(target, "table"), "utf8"), "old");
  assert.deepEqual(await readdir(other), ["metadata"]);
});

test("legacy recovery ignores a link named like an old tables build", async t => {
  const root = await fixture(t);
  const target = path.join(root, "tables");
  const other = path.join(root, "other");
  await atomicWriteFile(path.join(target, "table"), "old");
  await atomicWriteFile(path.join(other, meta.name), "unrelated");
  await fs.symlink(other, path.join(root, ".tables-aB1234"), "junction");
  await assert.rejects(publishDirectory(target, async () => { throw new Error("offline"); }), /offline/);
  assert.equal(await readFile(path.join(target, "table"), "utf8"), "old");
  assert.deepEqual(await readdir(other), [meta.name]);
});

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

test("legacy recovery restores the previous tables if metadata was still pending", async t => {
  const root = await fixture(t);
  const target = path.join(root, "tables");
  await atomicWriteFile(path.join(root, meta.name), "old metadata");
  await atomicWriteFile(path.join(root, ".tables-aB1234-previous", "table"), "old");
  await atomicWriteFile(path.join(root, ".tables-aB1234", meta.name), "pending");
  await atomicWriteFile(path.join(target, "table"), "unpublished");
  await assert.rejects(publishDirectory(target, async () => { throw new Error("offline"); }), /offline/);
  assert.equal(await readFile(path.join(target, "table"), "utf8"), "old");
  assert.equal(await readFile(path.join(root, meta.name), "utf8"), "old metadata");
  assert.deepEqual((await readdir(root)).sort(), [meta.name, "tables"]);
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
