// 경로 원문 줄별 조건과 조합별 결과 병합. 해석기(vendor)에 의존하지 않는 순수 함수다.
// 줄 번호는 모두 0부터다(막 파일의 첫 줄 `#section`이 0번).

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
      if (open) throw new Error(`nested condition at line ${i}`);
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
 * `waypoint_use.srcAreaId`는 바로 앞 지역이라 선택 구간(`#ifdef`)을 지나면 조합마다 달라진다.
 * 같은 줄·같은 위치의 `waypoint_use`가 기준 조합(첫 조합)에도 있으면 그 `srcAreaId`로 맞춘다.
 * `dstAreaId`와 다른 필드는 건드리지 않으므로 목적지가 달라지는 줄은 병합에서 여전히 실패한다.
 */
export function alignWaypointSources(baseline: Line[], other: Line[]): void {
  const byLine = new Map(baseline.map((l) => [l.line, l]));
  for (const l of other) {
    const base = byLine.get(l.line);
    if (!base || base.parts.length !== l.parts.length) continue;
    l.parts.forEach((part, k) => {
      const basePart = base.parts[k];
      if (!isWaypointUse(part) || !isWaypointUse(basePart)) return;
      part.srcAreaId = basePart.srcAreaId;
    });
  }
}

function isWaypointUse(p: unknown): p is { type: "waypoint_use"; srcAreaId: unknown } {
  return typeof p === "object" && p !== null && "type" in p && p.type === "waypoint_use" && "srcAreaId" in p;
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
          cond: conds[l.line] ?? null,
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
