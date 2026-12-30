import assert from "node:assert/strict";
import { mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { test, type TestContext } from "node:test";
import { extractStatDescriptions, extractTables, readTableBatches, tableSources, writeTable } from "./table_data.ts";
import { publishDirectory } from "./publish.ts";
import { KOREAN_CHECKS, POE1_COLUMNS, POE2_COLUMNS, STAT_DESCRIPTIONS, TABLES } from "./config.ts";
import type { SchemaTable } from "./schema.ts";

function column(name: string | null, type: string, array = false) {
  return { name, type, array, interval: false, localized: false };
}

function table(...columns: SchemaTable["columns"]): SchemaTable {
  return { name: "Probe", columns, validFor: 1 };
}

function u32(...words: number[]) {
  const bytes = Buffer.alloc(words.length * 4);
  words.forEach((n, i) => bytes.writeUInt32LE(n, i * 4));
  return bytes;
}

function dat(count: number, fixed: Buffer, variable = Buffer.alloc(0)) {
  return Buffer.concat([u32(count), fixed, Buffer.alloc(8, 0xbb), variable]);
}

function readTable(...args: Parameters<typeof readTableBatches>) {
  return Array.from(readTableBatches(...args)).flat();
}

async function fixture(t: TestContext) {
  const root = await mkdtemp(path.join(os.tmpdir(), "extract-tables-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  return root;
}

test("DAT rows preserve offsets across unnamed, array, interval and key columns", () => {
  const schema = table(column(null, "bool"), column("Unknown", "array", true),
    { ...column("Range", "i32"), interval: true }, column("Ref", "foreignrow"),
    column("Stats", "i32", true), column("Names", "string", true));
  const fixed = Buffer.concat([Buffer.of(1), Buffer.alloc(16), u32(0xffffffff, 2), Buffer.alloc(16, 0xfe),
    u32(2, 0, 8, 0), u32(2, 0, 16, 0)]);
  const variable = Buffer.concat([u32(3, 9, 32, 0, 38, 0), Buffer.from("차\0\0A\0\0", "utf16le")]);
  assert.deepEqual(readTable("poe1", schema, dat(1, fixed, variable)), [
    { _index: 0, Range: [-1, 2], Ref: null, Stats: [3, 9], Names: ["차", "A"] },
  ]);
});

test("empty DATs need a real variable section and a matching row layout when nonempty", () => {
  const schema = table(column("N", "i32"));
  assert.deepEqual(readTable("poe1", schema, dat(0, Buffer.alloc(0))), []);
  for (const bytes of [Buffer.alloc(0), Buffer.alloc(20), dat(0, u32(3)), dat(2, u32(7))]) {
    assert.throws(() => readTable("poe1", schema, bytes), /Probe/);
  }
  assert.throws(() => readTable("poe1", { ...schema, name: "Mods" }, dat(1, u32(1))), /Mods.*Id.*StatsKey1/);
});

test("empty strings still require both UTF-16 terminators and leave the next BOM independent", () => {
  const schema = table(column("Name", "string"));
  const values = Buffer.from("\0\0\ufeff한글🎯\0\0", "utf16le");
  const rows = readTable("poe1", schema, dat(3, u32(8, 0, 12, 0, 8, 0), values));
  assert.deepEqual(rows.map(row => row.Name), ["", "한글🎯", ""]);
  assert.throws(() => readTable("poe1", schema, dat(1, u32(8, 0), Buffer.alloc(2))), /Name\[0\]/);
});

test("out-of-bounds pointers, invalid UTF-16 and unterminated strings stop at the offending row", () => {
  const schema = table(column("Name", "string"));
  for (const bytes of [
    dat(1, u32(8, 0), Buffer.from("abc", "utf16le")),
    dat(1, u32(8, 0), Buffer.from("ABC\0", "utf16le")),
    dat(1, u32(8, 0), Buffer.of(0, 0xd8, 0, 0, 0, 0)),
    dat(1, u32(9, 0), Buffer.alloc(4)), dat(1, u32(0xffffffff, 0)),
  ]) {
    assert.throws(() => readTable("poe1", schema, bytes), /Probe.*Name.*0/);
  }
  const strings = table(column("Names", "string", true));
  assert.throws(() => readTable("poe1", strings, dat(1, u32(2, 0, 8, 0), u32(16, 0))), /Names.*0/);
  const ints = table(column("Stats", "i32", true));
  assert.throws(() => readTable("poe1", ints, dat(1, u32(2, 0, 8, 0), u32(5))), /Stats.*0/);
  assert.deepEqual(readTable("poe1", ints, dat(1, u32(0, 0, 0xffffffff, 0))), [{ _index: 0, Stats: [] }]);
});

test("64-bit lengths and offsets cannot wrap to existing cells in a short DAT", () => {
  const strings = Buffer.from("valid\0\0", "utf16le");
  const other = table(column("Values", "u32", true));
  for (const fixed of [u32(0, 1, 8, 0), u32(1, 1, 8, 0), u32(1, 0, 8, 1)]) {
    assert.throws(() => readTable("poe2", other, dat(1, fixed, u32(42))), /Probe.*Values\[0\]/);
  }
  const scalar = table(column("Title", "string"));
  assert.throws(() => readTable("poe1", scalar, dat(2, u32(8, 0, 8, 1), strings)), /Title\[1\]/);
  const array = table(column("Names", "string", true));
  const data = Buffer.concat([u32(16, 1), strings]);
  assert.throws(() => readTable("poe1", array, dat(1, u32(1, 0, 8, 0), data)), /Names\[0\]/);
});

test("self references stay within the table while foreign keys and nulls have their own ranges", () => {
  const schema = table(column("Self", "row"), column("Parent", "foreignrow"));
  const fixed = Buffer.concat([u32(0, 0, 999, 0, 0, 0), Buffer.alloc(24, 0xfe)]);
  assert.deepEqual(readTable("poe1", schema, dat(2, fixed)), [
    { _index: 0, Self: 0, Parent: 999 }, { _index: 1, Self: null, Parent: null },
  ]);
  for (const invalid of [u32(1, 0), u32(0, 1)]) {
    assert.throws(() => readTable("poe1", table(column("Ref", "row")), dat(1, invalid)), /Ref\[0\]/);
    assert.throws(() => readTable("poe1", table(column("Ids", "row", true)),
      dat(1, u32(1, 0, 8, 0), invalid)), /Ids\[0\]/);
  }
  assert.throws(() => readTable("poe1", table(column("Ref", "foreignrow")), dat(1, u32(0, 1, 0, 0))), /Ref\[0\]/);
});

test("boolean readers reject bytes other than zero and one, including array cells", () => {
  const scalar = table(column("Enabled", "bool"));
  assert.throws(() => readTable("poe2", scalar, dat(2, Buffer.of(1, 2))), /Enabled\[1\]/);
  const array = table(column("Flags", "bool", true));
  assert.throws(() => readTable("poe1", array, dat(1, u32(2, 0, 8, 0), Buffer.of(0, 255))), /Flags\[0\]/);
  assert.deepEqual(readTable("poe2", array, dat(1, u32(2, 0, 8, 0), Buffer.of(0, 1))), [
    { _index: 0, Flags: [false, true] },
  ]);
});

test("batch boundaries preserve the complete JSON, global indexes and Korean checks", async t => {
  const root = await fixture(t);
  const target = path.join(root, "table.json");
  const schema = table(column("Title", "string"), column("N", "u32"));
  const first = "별빛 🧪\r\n\"따옴표\"";
  const last = "마지막";
  const prefix = Buffer.from(first + "\0\0", "utf16le");
  const values = Buffer.concat([prefix, Buffer.from(last + "\0\0", "utf16le")]);
  for (const count of [0, 1, 1023, 1024, 1025, 2050]) {
    const rows = Array.from({ length: count }, (_, i) => ({
      _index: i, Title: i === count - 1 ? last : first, N: i + 5,
    }));
    const fixed = Buffer.concat(rows.map(row => u32(row.Title === last ? 8 + prefix.length : 8, 0, row.N)));
    const result = await writeTable("poe1", schema, dat(count, fixed, values), "Probe.datc64", target, [first, last, "없음"]);
    assert.equal(await readFile(target, "utf8"), JSON.stringify(rows, null, 2));
    assert.equal(result.count, count);
    assert.deepEqual(result.missing, count === 0 ? [first, last, "없음"] : count === 1 ? [first, "없음"] : ["없음"]);
  }
});

test("a corrupt final batch leaves the previous file and identifies the absolute row", async t => {
  const root = await fixture(t);
  const target = path.join(root, "table.json");
  await writeFile(target, "valid");
  const fixed = Buffer.alloc(2050);
  fixed[2049] = 2;
  await assert.rejects(writeTable("poe1", table(column("Flag", "bool")), dat(2050, fixed),
    "Probe.datc64", target, []), /Probe\.datc64.*Flag\[2049\]/);
  assert.equal(await readFile(target, "utf8"), "valid");
  assert.deepEqual(await readdir(root), ["table.json"]);
});

test("the unnamed PoE2 spirit gate is inferred only from a single boolean at index 33", () => {
  const columns = POE2_COLUMNS.SkillGems.filter(n => n !== "IsSpiritGem").map(n => column(n, "bool"));
  while (columns.length < 33) columns.push(column(null, "bool"));
  const schema = { name: "SkillGems", validFor: 2, columns: [...columns, column(null, "bool")] };
  const fixed = Buffer.alloc(34);
  fixed[33] = 1;
  assert.equal(readTable("poe2", schema, dat(1, fixed))[0].IsSpiritGem, true);
  const named = { ...schema, columns: [...schema.columns, column("IsSpiritGem", "bool")] };
  assert.equal(readTable("poe2", named, dat(1, Buffer.concat([fixed, Buffer.of(0)])))[0].IsSpiritGem, false);
  for (const bad of [column("Other", "bool"), column(null, "i32"), column(null, "bool", true)]) {
    assert.throws(() => readTable("poe2", { ...schema, columns: [...columns, bad] }, dat(0, Buffer.alloc(0))), /IsSpiritGem.*\n.*33/);
  }
});

for (const game of ["poe1", "poe2"] as const) {
  test(`${game} tables reuse English output only when the missing file has no localized columns`, async t => {
    t.mock.method(console, "log", () => {});
    const root = await fixture(t);
    const names = game === "poe1" ? TABLES : Object.keys(POE2_COLUMNS);
    const config = game === "poe1" ? POE1_COLUMNS : POE2_COLUMNS;
    const checks = KOREAN_CHECKS[game];
    const fields = names.map(name => config[name] ?? ["Name"]);
    const tables = names.map((name, i) => ({
      name, validFor: game === "poe1" ? 1 : 2,
      columns: fields[i].map(key => ({ ...column(key, "string"), localized: i < checks.length })),
    }));
    const calls = new Set<string>();
    const dataDir = game === "poe1" ? "Data" : "Data/Balance";
    await assert.rejects(extractTables(game, root, { version: 7, tables: tables.slice(0, -1) },
      async () => assert.fail("schema validation must precede reads")), new RegExp(names[names.length - 1]));
    await extractTables(game, root, { version: 7, tables }, async file => {
      assert.ok(file.startsWith(dataDir + "/"));
      assert.ok(!calls.has(file), file);
      calls.add(file);
      const i = tables.findIndex(t => t.name === path.basename(file, ".datc64"));
      const korean = file.includes("/Korean/");
      if (korean && i >= checks.length) return null;
      const english = Buffer.from("English\0\0", "utf16le");
      const value = korean ? Buffer.from(checks[i] + "\0\0", "utf16le") : Buffer.alloc(0);
      const offsets = tables[i].columns.map(c => u32(korean && c.name !== "Id" ? 8 + english.length : 8, 0));
      return dat(1, Buffer.concat(offsets), Buffer.concat([english, value]));
    });
    assert.equal(calls.size, names.length * 2);
    await extractStatDescriptions(game, root, async file => {
      calls.add(file);
      return Buffer.from("stat", "utf16le");
    });
    assert.deepEqual(tableSources(game), [...calls]);
    assert.equal((await readdir(path.join(root, "Korean"))).length, names.length);
    for (const [i, name] of names.entries()) {
      const en = await readFile(path.join(root, "English", `${name}.json`), "utf8");
      const ko = await readFile(path.join(root, "Korean", `${name}.json`), "utf8");
      assert.equal(JSON.parse(en)[0][fields[i][0]], "English");
      if (i >= checks.length) {
        assert.equal(ko, en);
        continue;
      }
      const localized = fields[i].find(key => key !== "Id");
      assert.ok(localized, name);
      assert.equal(JSON.parse(ko)[0][localized], checks[i]);
    }
    await assert.rejects(extractTables(game, root, { version: 7, tables }, async file =>
      file.includes("/Korean/") ? null : dat(0, Buffer.alloc(0))), /Korean.*datc64/);
    await assert.rejects(extractTables(game, root, { version: 7, tables }, async () => dat(0, Buffer.alloc(0))), /화염구.*아이템 종류/);
  });
}

test("publication rejects mismatched localized counts, IDs and original unique names", async t => {
  t.mock.method(console, "log", () => {});
  const root = await fixture(t);
  const target = path.join(root, "tables");
  const schema = {
    version: 7,
    tables: TABLES.map(name => ({
      name, validFor: 1,
      columns: name === "Words" ? [column("Wordlist", "u32"), column("Text", "string")]
        : name === "ClientStrings" ? [column("Id", "string"), column("Text", "string")]
        : (POE1_COLUMNS[name] ?? ["Name"]).map(key => column(key, "string")),
    })),
  };
  const empty = dat(0, Buffer.alloc(0));
  function words(list: number, text: string) {
    return dat(1, u32(list, 8, 0), Buffer.from(text + "\0\0", "utf16le"));
  }
  function strings(lastId: string, localized: boolean, length = 1025) {
    const pool: Buffer[] = [];
    let offset = 8;
    function add(s: string) {
      const pos = offset;
      const bytes = Buffer.from(s + "\0\0", "utf16le");
      offset += bytes.length;
      pool.push(bytes);
      return u32(pos, 0);
    }
    const rows = Array.from({ length }, (_, i) =>
      Buffer.concat([add(i === 1024 ? lastId : String(i)), add(localized ? KOREAN_CHECKS.poe1[i % 3] : "English")]));
    return dat(rows.length, Buffer.concat(rows), Buffer.concat(pool));
  }
  const english = strings("last", false);
  const korean = strings("last", true);
  const original = words(6, "Unique");
  function publish(text: Buffer, names: Buffer) {
    return publishDirectory(target, stage => extractTables("poe1", stage, schema, async (file, reuse) => {
      const ko = file.includes("/Korean/");
      if (file.endsWith("/Words.datc64")) return ko ? names : original;
      if (file.endsWith("/ClientStrings.datc64")) {
        if (!ko) {
          const file = new Uint8Array(english.length + text.length);
          file.set(english);
          return file;
        }
        assert.ok(reuse);
        reuse.fill(0);
        reuse.set(text);
        return reuse.subarray(0, text.length);
      }
      return empty;
    }));
  }
  await publish(korean, original);
  const pathKo = path.join(target, "Korean", "ClientStrings.json");
  const before = await readFile(pathKo);
  assert.equal(JSON.parse(before.toString()).length, 1025);
  const en = JSON.parse(await readFile(path.join(target, "English", "ClientStrings.json"), "utf8"));
  assert.equal(en[1024].Id, "last");
  await assert.rejects(publish(strings("last", true, 1024), original), /ClientStrings.*1025.*1024/);
  await assert.rejects(publish(strings("changed", true), original), /ClientStrings.*1024.*Id/);
  await assert.rejects(publish(korean, words(6, "다른 이름")), /Words.*0.*Text/);
  await assert.rejects(publish(korean, words(7, "Unique")), /Words.*0.*Wordlist/);
  assert.deepEqual(await readFile(pathKo), before);
  assert.deepEqual(await readdir(root), ["tables"]);
});

test("stat descriptions preserve UTF-16 text and reject empty or partial input", async t => {
  const root = await fixture(t);
  const text = "description\r\n한국어";
  await extractStatDescriptions("poe2", root, async file => {
    assert.ok(file.startsWith("Data/StatDescriptions/"));
    return Buffer.from("\uFEFF" + text, "utf16le");
  });
  for (const name of STAT_DESCRIPTIONS) {
    assert.equal(await readFile(path.join(root, "StatDescriptions", name + ".csd"), "utf8"), text);
  }
  for (const invalid of [null, Buffer.alloc(0), Buffer.of(1, 2, 3)]) {
    await assert.rejects(extractStatDescriptions("poe1", root, async () => invalid), /Metadata\/StatDescriptions/);
  }
});

test("stat descriptions use bounded decoding and roll back invalid UTF-16 in the last chunk", async t => {
  const root = await fixture(t);
  const chunk = 1024 * 1024;
  const text = " ".repeat(chunk / 2 - 2) + "🧪" + "한".repeat(chunk / 2 - 1) + "\r\n본문\uFEFF끝";
  const bytes = Buffer.from("\uFEFF" + text, "utf16le");
  const decode = t.mock.method(TextDecoder.prototype, "decode");
  await extractStatDescriptions("poe1", root, async () => bytes);
  assert.ok(decode.mock.calls.every(call => (call.arguments[0]?.byteLength ?? 0) <= chunk));
  const dir = path.join(root, "StatDescriptions");
  const target = path.join(dir, STAT_DESCRIPTIONS[0] + ".csd");
  assert.equal(await readFile(target, "utf8"), text);
  for (const invalid of [
    Buffer.concat([bytes, Buffer.of(0x41)]), Buffer.concat([bytes, Buffer.of(0, 0xd8)]),
    Buffer.from(" ".repeat(chunk / 2 + 2), "utf16le"),
  ]) {
    await assert.rejects(extractStatDescriptions("poe1", root, async () => invalid), /Metadata\/StatDescriptions/);
    assert.equal(await readFile(target, "utf8"), text);
    assert.deepEqual((await readdir(dir)).sort(), STAT_DESCRIPTIONS.map(name => name + ".csd").sort());
  }
});
