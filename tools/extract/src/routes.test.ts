import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cp, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { getRouteFiles, initializeRouteState, parseRoute } from "../vendor/exile-leveling/common/src/route-processing/index.ts";
import type { Line } from "./route_lines.ts";

function parseStep(fragment: string, state = initializeRouteState()) {
  const files = getRouteFiles([`#section Act 1\nGo {${fragment}}`]);
  const step = parseRoute(files, state).sections[0].steps[0];
  assert.equal(step.type, "fragment_step");
  return step.parts[1];
}

test("each specified offer belongs to the quest and appears only once", t => {
  t.mock.method(console, "warn", () => {});
  const quest = { type: "quest", questId: "a1q2" };
  assert.deepEqual(parseStep("quest|a1q2"), { ...quest, rewardOffers: ["a1q2b", "a1q2"] });
  assert.deepEqual(parseStep("quest|a1q2|a1q2|a1q2b"), { ...quest, rewardOffers: ["a1q2", "a1q2b"] });
  for (const ids of ["a1q1", "a1q2b|missing", "a1q2b|a1q2b"]) {
    assert.throws(() => parseStep("quest|a1q2|" + ids), /Act 1, line 2.*offer.*a1q2/, ids);
  }
});

test("an unknown labyrinth version cannot send the next step to town", t => {
  t.mock.method(console, "warn", () => {});
  for (const version of ["normal", "cruel", "merciless", "eternal"]) {
    assert.deepEqual(parseStep("ascend|" + version), { type: "ascend", version });
  }
  const state = initializeRouteState();
  const area = state.currentAreaId;
  assert.throws(() => parseStep("ascend|nromal", state), /Act 1, line 2.*ascend/);
  assert.equal(state.currentAreaId, area);
});

test("a rounded or underflowed direction must not become a valid arrow", t => {
  t.mock.method(console, "warn", () => {});
  for (const value of ["1e-999", "270.00000000000000001", "0x2d", "900719925474099300", "89"]) {
    assert.throws(() => parseStep("dir|" + value), /Act 1, line 2.*dir/, value);
  }
  assert.deepEqual(parseStep("dir|+405.0"), { type: "dir", dirIndex: 1 });
});

test("an inactive opening section keeps negative directions valid in the next act", t => {
  t.mock.method(console, "warn", () => {});
  const files = getRouteFiles(["#section Act 1\n#ifdef LIBRARY\n    Optional\n#endif", "#section Act 2\nGo {dir|-45}"]);
  const route = parseRoute(files, initializeRouteState());
  assert.deepEqual(route.sections[0].steps, []);
  const step = route.sections[1].steps[0];
  assert.equal(step.type, "fragment_step");
  assert.deepEqual(step.parts, ["Go ", { type: "dir", dirIndex: 7 }]);
});

test("the route CLI preserves all ten acts when a fragment fails inside a sentence", async t => {
  const root = await mkdtemp(path.join(os.tmpdir(), "exile routes-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const cwd = path.join(root, "tools", "extract");
  const out = path.join(root, "build", "routes");
  for (const name of ["package.json", "src", "vendor"]) {
    await cp(path.join(import.meta.dirname, "..", name), path.join(cwd, name), { recursive: true });
  }
  const run = () => spawnSync(process.execPath, ["--import", import.meta.resolve("tsx"), "src/routes.ts"], {
    cwd, encoding: "utf8", timeout: 30_000,
  });
  const good = run();
  assert.ifError(good.error);
  assert.equal(good.status, 0, good.stderr);
  assert.match(good.stdout, /total: step 540, sub 168/);
  const files = (await readdir(out)).sort();
  assert.equal(files.length, 10);
  const contents = () => Promise.all(files.map(name => readFile(path.join(out, name), "utf8")));
  const original = await contents();
  for (const [i, json] of original.entries()) {
    const { act, lines }: { act: number; lines: Line[] } = JSON.parse(json);
    assert.equal(files[i], `act-${act}.json`);
    assert.ok(lines.length > 0);
    assert.ok(lines.every((l, j) => l.parts.length && (j === 0 || l.line > lines[j - 1].line)));
    assert.ok(!json.includes("srcAreaId"));
  }
  const act1 = path.join(cwd, "vendor/exile-leveling/common/data/routes/act-1.txt");
  const source = await readFile(act1, "utf8");
  for (const [before, after, error] of [
    ["{quest|a1q1}", "{quest|missing}", /Act 1, line 4.*invalid quest id/i],
    ["{dir|270}", "{dir|270oops}", /Act 1, line \d+.*dir/i],
    ["{kill|Hillock}", "{kil|Hillock}", /Act 1, line 2.*unknown fragment.*kil/i],
    ["{kill|Hillock}", "{kill| }", /Act 1, line 2.*empty/i],
    ["{kill|Hillock}", "{kill|Hillock", /Act 1, line 2.*syntax/i],
  ] as const) {
    assert.ok(source.includes(before));
    await writeFile(act1, source.replace(before, after));
    const bad = run();
    assert.ifError(bad.error);
    assert.equal(bad.status, 1, after);
    assert.match(bad.stderr, error);
    assert.deepEqual(await contents(), original);
  }
});
