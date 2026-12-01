import { test } from "node:test";
import assert from "node:assert/strict";
import { toRowObjects, missingKoreanChecks } from "./rows.ts";
import { KOREAN_CHECKS } from "./config.ts";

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
