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
  // 형식 이름은 고정 스키마의 것이다(`foreignrow`, `u32` 등). 배열은 `array` 플래그로 나타난다.
  const cols = [
    { name: "Id", type: "string" },
    { name: "Quest", type: "foreignrow" },
    { name: "Gems", type: "foreignrow", array: true },
    { name: "Hash", type: "u32" },
  ];
  const rows = toRowObjects(cols, [["a1q1", 3, [], 18446744073709551615n], ["a1q2", null, [1, 2], 5n]]);
  assert.deepEqual(rows[0], { _index: 0, Id: "a1q1", Quest: 3, Gems: [], Hash: "18446744073709551615" });
  assert.deepEqual(rows[1], { _index: 1, Id: "a1q2", Quest: null, Gems: [1, 2], Hash: "5" });
});

test("missing Korean check values are reported", () => {
  const ko = { BaseItemTypes: [{ Name: "화염구" }], ClientStrings: [{ Text: "아이템 종류" }], WorldAreas: [{ Name: "Lioneye's Watch" }] };
  assert.deepEqual(missingKoreanChecks(ko, KOREAN_CHECKS.poe1), ["라이온아이 초소"]);
});
