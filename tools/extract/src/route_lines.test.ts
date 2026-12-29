import assert from "node:assert/strict";
import { test } from "node:test";
import { lineConditions, mergeCombos, parseActSource, stripWaypointSource, type Line } from "./route_lines.ts";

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

test("malformed, stray and unclosed directives identify their original line", () => {
  for (const directive of ["#ifdef", "#ifndef ", "#ifdef A B", "#endif", "#endif A", "#else", "#ifdef A\nstep"]) {
    assert.throws(() => lineConditions(`#section Act 1\r\n${directive}`), /line 2/);
  }
});

test("an unknown negative condition cannot silently enable a whole block", () => {
  assert.throws(() => lineConditions("#ifndef LIBARY\nstep\n#endif", new Set(["LIBRARY"])), /LIBARY.*line 1/);
});

test("a section heading without steps cannot replace an act", () => {
  for (const end of ["", "\n# comments only\n", "\n#ifdef X\n#endif\n"]) {
    assert.throws(() => parseActSource(8, Buffer.from("#section Act 8" + end), new Set(["X"])), /act 8.*step/);
  }
});

test("both parsers see the same condition despite BOM, CRLF or trailing spaces", () => {
  const input = Buffer.from("\uFEFF#section Act 2\r\n#ifdef\tX   \r\n    step\r\n#endif\r\n");
  const source = parseActSource(2, input, new Set(["X"]));
  assert.equal(source.text, "#section Act 2\r\n#ifdef X\r\n    step\r\n#endif\r\n");
  assert.deepEqual(source.stepLines, [3]);
  assert.deepEqual(source.conds[2], { symbol: "X", negate: false });
  assert.throws(() => parseActSource(1, input, new Set(["X"])), /act 1.*header/);
  assert.throws(() => parseActSource(2, Buffer.concat([input, Buffer.of(0xed)]), new Set(["X"])), /act 2.*utf-8/i);
  assert.throws(() => parseActSource(2, input, new Set()), /act 2.*line 2/);
});

test("conflicting_line_fails", () => {
  assert.throws(() => mergeCombos(1, [[mk(3, "1_1_1")], [mk(3, "1_1_2")]], [], []), /differs/);
  assert.throws(() => mergeCombos(1, [[mk(3, "a", ["p"])], [mk(3, "a", ["q"])]], [], []), /differs/);
});

test("unevaluated line fails", () => {
  const { conds, stepLines } = lineConditions("a\r\n#ifdef X\r   \n  #sub step\n#endif");
  assert.throws(() => mergeCombos(2, [[mk(1, "a")]], conds, stepLines), /act 2 line 4 never evaluated/);
});

test("one successful combination cannot mask a dropped or duplicated step", () => {
  const { conds, stepLines } = lineConditions("a\n#ifndef X\nb\n#endif");
  const defs = [new Set<string>(), new Set(["X"])];
  const first = [mk(1, "a"), mk(3, "a")];
  assert.throws(() => mergeCombos(1, [first, []], conds, stepLines, defs), /line 1/);
  assert.throws(() => mergeCombos(1, [first, first], conds, stepLines, defs), /line 3/);
  assert.throws(() => mergeCombos(1, [first, [mk(1, "a"), mk(1, "a")]], conds, stepLines, defs), /line 1/);
  assert.throws(() => mergeCombos(1, [[...first, mk(2, "a")], [mk(1, "a")]], conds, stepLines, defs), /line 2/);
  assert.deepEqual(mergeCombos(1, [first, [mk(1, "a")]], conds, stepLines, defs).map(l => l.line), [1, 3]);
});

test("an input line cannot switch between step and substep", () => {
  assert.throws(() => mergeCombos(1, [[mk(1, "a")], [mk(1, "a", ["x"], "sub")]], [null], [1]), /differs/);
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
