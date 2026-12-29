import { test } from "node:test";
import assert from "node:assert/strict";
import { missingColumns, missingKoreanChecks, rowWidthError, toRowObjects } from "./rows.ts";
import { KOREAN_CHECKS, POE2_COLUMNS } from "./config.ts";

test("matching row widths pass", () => {
  assert.equal(rowWidthError("English/SkillGems", 40, 40, 3), null);
});

test("mismatched row widths report the file, widths, and schema update instructions", () => {
  const error = rowWidthError("English/SkillGems", 40, 42, 3);
  assert.ok(error);
  assert.match(error, /English\/SkillGems/);
  assert.match(error, /40바이트.*42바이트/);
  assert.match(error, /schema\.min\.json.*source\.json.*갱신/);
});

test("empty tables skip the row width check", () => {
  assert.equal(rowWidthError("English/SkillGems", 40, 0, 0), null);
});

test("missing columns are reported in the requested order", () => {
  assert.deepEqual(missingColumns(["Name", "Id", "Act"], ["Id", "IsTown"]), ["Name", "Act"]);
});

test("no missing columns returns an empty array", () => {
  assert.deepEqual(missingColumns(["Name", "Id"], ["Id", "Name", "IsTown"]), []);
});

test("PoE2 gem cutting needs the tier as well as the required level", () => {
  assert.deepEqual(missingColumns(["MinLevelReq", "Tier"], POE2_COLUMNS.SkillGems), []);
});

test("rows carry _index, refs, nulls, bigints", () => {
  const rows = toRowObjects([
    { name: "Id", read: i => ["a1q1", "a1q2"][i] },
    { name: "Quest", read: i => [3, null][i] },
    { name: "Gems", read: i => [[], [1, 2]][i] },
    { name: "Hash", read: i => [18446744073709551615n, 5n][i] },
  ], 2);
  assert.deepEqual(rows[0], { _index: 0, Id: "a1q1", Quest: 3, Gems: [], Hash: "18446744073709551615" });
  assert.deepEqual(rows[1], { _index: 1, Id: "a1q2", Quest: null, Gems: [1, 2], Hash: "5" });
});

test("a missing value stays null in a nested array but corrupt numbers do not become null", () => {
  const rows = toRowObjects([{ name: "Values", read: () => [[undefined, 42n], null] }], 1);
  assert.deepEqual(rows, [{ _index: 0, Values: [[null, "42"], null] }]);
  for (const value of [Infinity, -Infinity, NaN]) {
    assert.throws(() => toRowObjects([{ name: "Value", read: () => [value] }], 1), /Value.*0/);
  }
});

test("missing Korean check values are reported", () => {
  const missing = missingKoreanChecks([{ Name: "화염구" }], KOREAN_CHECKS.poe1);
  assert.deepEqual(missingKoreanChecks([{ Text: [["아이템 종류"], null] }, { Name: "Lioneye's Watch" }], missing), ["라이온아이 초소"]);
  assert.deepEqual(missingKoreanChecks([{ Text: "화염구" }], ["화염", "화염구", "화염"]), ["화염", "화염"]);
});
