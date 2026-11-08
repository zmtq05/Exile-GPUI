// 경로 원문 줄별 조건과 조합별 결과 병합. 해석기(vendor)에 의존하지 않는 순수 함수다.
// `Line.line`과 `stepLines`는 1부터(편집기에 보이는 번호, 막 파일의 첫 줄 `#section`이 1번)다.
// `lineConditions`와 `conds`는 배열이라 0부터(줄 번호 - 1)다.

export type Cond = { symbol: string; negate: boolean } | null;

export type Line = {
  line: number;
  kind: "step" | "sub";
  cond: Cond;
  parts: unknown[];
  area_after: string;
};

/** 원문 각 줄의 맨 위 `#ifdef/#ifndef` 조건. 지시어 줄은 바깥 조건을 가진다. 중첩은 오류. */
export function lineConditions(text: string): Cond[] {
  const lines = text.split(/\r\n|\r|\n/g);
  const result: Cond[] = [];
  let top: Cond = null;
  let open = false;
  for (let i = 0; i < lines.length; i++) {
    const trimmed = lines[i].trimStart();
    const m = /^#(ifdef|ifndef)\b *(.*)$/.exec(trimmed);
    if (m) {
      if (open) throw new Error(`nested condition at line ${i + 1}`);
      result.push(null);
      const symbol = m[2].trim();
      if (symbol) {
        open = true;
        top = { symbol, negate: m[1] === "ifndef" };
      }
      continue;
    }
    if (/^#endif\b/.test(trimmed)) {
      result.push(null);
      open = false;
      top = null;
      continue;
    }
    result.push(top);
  }
  return result;
}

/**
 * 설계 §2.1의 `waypoint_use` 필드 목록과 다르다: `srcAreaId`는 바로 앞 지역이라 선택 구간에 따라
 * 조합마다 달라지고 읽는 곳도 없어서 내보내지 않는다. 다른 필드 차이는 병합에서 그대로 실패한다.
 */
export function stripWaypointSource(parts: unknown[]): unknown[] {
  return parts.map((p) => {
    if (typeof p === "object" && p !== null && "type" in p && p.type === "waypoint_use") {
      const { srcAreaId: _omitted, ...rest } = p as Record<string, unknown>;
      return rest;
    }
    return p;
  });
}

/** 조합별 결과를 원문 줄 번호로 모아 줄 번호 순으로 돌려준다. */
export function mergeCombos(act: number, perCombo: Line[][], conds: Cond[], stepLines: number[]): Line[] {
  const merged = new Map<number, Line>();
  const keys = new Map<number, string>();
  for (const combo of perCombo) {
    for (const l of combo) {
      const key = JSON.stringify([l.kind, l.parts, l.area_after]);
      const seen = keys.get(l.line);
      if (seen === undefined) {
        keys.set(l.line, key);
        merged.set(l.line, {
          line: l.line,
          kind: l.kind,
          cond: conds[l.line - 1] ?? null,
          parts: l.parts,
          area_after: l.area_after,
        });
      } else if (seen !== key) {
        throw new Error(`act ${act} line ${l.line} differs between combinations`);
      }
    }
  }
  for (const line of stepLines) {
    if (!merged.has(line)) throw new Error(`act ${act} line ${line} never evaluated`);
  }
  return [...merged.values()].sort((a, b) => a.line - b.line);
}
