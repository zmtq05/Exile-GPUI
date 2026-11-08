import assert from "node:assert/strict";
import { test } from "node:test";
import { alignWaypointSources, lineConditions, mergeCombos, type Line } from "./route_lines.ts";

const mk = (line: number, area_after: string, parts: unknown[] = ["x"], kind: "step" | "sub" = "step"): Line => ({
  line,
  kind,
  cond: null,
  parts,
  area_after,
});

test("top condition per line", () => {
  const c = lineConditions("a\n#ifdef LEAGUE_START\nb\n#endif\n#ifndef LIBRARY\nc\n#endif");
  assert.equal(c[0], null);
  assert.deepEqual(c[2], { symbol: "LEAGUE_START", negate: false });
  assert.deepEqual(c[5], { symbol: "LIBRARY", negate: true });
  assert.equal(c[3], null);
});

test("nested condition rejected", () => {
  assert.throws(() => lineConditions("#ifdef A\n    #ifdef B\nx\n#endif\n#endif"), /nested/);
});

test("conflicting_line_fails", () => {
  assert.throws(() => mergeCombos(1, [[mk(3, "1_1_1")], [mk(3, "1_1_2")]], [], []), /differs/);
  assert.throws(() => mergeCombos(1, [[mk(3, "a", ["p"])], [mk(3, "a", ["q"])]], [], []), /differs/);
});

test("unevaluated line fails", () => {
  assert.throws(() => mergeCombos(2, [[mk(1, "a")]], [], [1, 4]), /act 2 line 4 never evaluated/);
});

test("merge keeps line order", () => {
  const conds = lineConditions("a\n#ifdef X\nb\n#endif\nc");
  const out = mergeCombos(1, [[mk(4, "a"), mk(0, "a")], [mk(0, "a"), mk(2, "a"), mk(4, "a")]], conds, [0, 2, 4]);
  assert.deepEqual(out.map((l) => l.line), [0, 2, 4]);
  assert.deepEqual(out[1].cond, { symbol: "X", negate: false });
});

test("waypoint source aligned to baseline, destination still conflicts", () => {
  const wp = (src: string, dst: string) => [{ type: "waypoint_use", srcAreaId: src, dstAreaId: dst }];
  const base = [mk(1, "d", wp("a", "d"))];
  const same = [mk(1, "d", wp("town", "d"))];
  alignWaypointSources(base, same);
  assert.equal(mergeCombos(1, [base, same], [], [1]).length, 1);
  const other = [mk(1, "e", wp("town", "e"))];
  alignWaypointSources(base, other);
  assert.throws(() => mergeCombos(1, [base, other], [], []), /differs/);
});
