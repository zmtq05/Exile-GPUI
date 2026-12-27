import assert from "node:assert/strict";
import { test } from "node:test";
import { lineConditions, mergeCombos, stripWaypointSource, type Line } from "./route_lines.ts";

const mk = (line: number, area_after: string, parts: unknown[] = ["x"], kind: "step" | "sub" = "step"): Line => ({
  line,
  kind,
  cond: null,
  parts,
  area_after,
});

test("top condition per line", () => {
  const { conds } = lineConditions("a\n#ifdef LEAGUE_START\nb\n#endif\n#ifndef LIBRARY\nc\n#endif");
  assert.equal(conds[0], null);
  assert.deepEqual(conds[2], { symbol: "LEAGUE_START", negate: false });
  assert.deepEqual(conds[5], { symbol: "LIBRARY", negate: true });
  assert.equal(conds[3], null);
});

test("nested condition rejected", () => {
  assert.throws(() => lineConditions("#ifdef A\n    #ifdef B\nx\n#endif\n#endif"), /nested/);
});

test("conflicting_line_fails", () => {
  assert.throws(() => mergeCombos(1, [[mk(3, "1_1_1")], [mk(3, "1_1_2")]], [], []), /differs/);
  assert.throws(() => mergeCombos(1, [[mk(3, "a", ["p"])], [mk(3, "a", ["q"])]], [], []), /differs/);
});

test("unevaluated line fails", () => {
  const { conds, stepLines } = lineConditions("a\r\n#ifdef\r   \n  #substep");
  assert.throws(() => mergeCombos(2, [[mk(1, "a")]], conds, stepLines), /act 2 line 4 never evaluated/);
});

test("merge keeps line order", () => {
  const { conds, stepLines } = lineConditions("a\n#ifdef X\nb\n#endif\nc");
  const out = mergeCombos(1, [[mk(5, "a"), mk(1, "a")], [mk(1, "a"), mk(3, "a"), mk(5, "a")]], conds, stepLines);
  assert.deepEqual(out.map((l) => l.line), [1, 3, 5]);
  assert.deepEqual(out[1].cond, { symbol: "X", negate: false });
});

test("waypoint srcAreaId stripped, destination still conflicts", () => {
  const wp = (src: string, dst: string) => stripWaypointSource([{ type: "waypoint_use", srcAreaId: src, dstAreaId: dst }]);
  assert.deepEqual(wp("a", "d"), [{ type: "waypoint_use", dstAreaId: "d" }]);
  assert.equal(mergeCombos(1, [[mk(1, "d", wp("a", "d"))], [mk(1, "d", wp("town", "d"))]], [], [1]).length, 1);
  assert.throws(() => mergeCombos(1, [[mk(1, "d", wp("a", "d"))], [mk(1, "e", wp("a", "e"))]], [], []), /differs/);
});
