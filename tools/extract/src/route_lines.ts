// 경로 원문 줄별 조건과 조합별 결과 병합. 해석기(vendor)에 의존하지 않는 순수 함수다.
// `Line.line`과 `stepLines`는 1부터(편집기에 보이는 번호, 막 파일의 첫 줄 `#section`이 1번)다.

export type Cond = { symbol: string; negate: boolean } | null;

export type Line = {
  line: number;
  kind: "step" | "sub";
  cond: Cond;
  parts: unknown[];
  area_after: string;
};

/** 원문 각 줄의 맨 위 `#ifdef/#ifndef` 조건. 지시어 줄은 바깥 조건을 가진다. 중첩은 오류. */
export function lineConditions(text: string, symbols?: ReadonlySet<string>): { conds: Cond[]; stepLines: number[] } {
  const stepLines: number[] = [];
  let top: Cond = null;
  let openedAt = 0;
  const conds = text.split(/\r\n|\r|\n/g).map((raw, i): Cond => {
    const trimmed = raw.trim();
    const m = /^#(ifdef|ifndef)\s+([A-Za-z_]\w*)$/.exec(trimmed);
    if (m) {
      if (top !== null) throw new Error(`nested condition at line ${i + 1}`);
      const symbol = m[2];
      if (symbols && !symbols.has(symbol)) throw new Error(`unknown condition ${symbol} at line ${i + 1}`);
      top = { symbol, negate: m[1] === "ifndef" };
      openedAt = i + 1;
      return null;
    }
    if (trimmed === "#endif") {
      if (!top) throw new Error(`unexpected #endif at line ${i + 1}`);
      top = null;
      openedAt = 0;
    } else if (trimmed && (!trimmed.startsWith("#") || /^#sub\s+/.test(trimmed))) {
      stepLines.push(i + 1);
    } else if (/^#\S/.test(trimmed) && !/^#section\b/.test(trimmed)) {
      throw new Error(`invalid directive at line ${i + 1}: ${trimmed}`);
    }
    return top;
  });
  if (openedAt) throw new Error(`missing #endif for line ${openedAt}`);
  return { conds, stepLines };
}

export function parseActSource(act: number, bytes: Uint8Array, symbols: ReadonlySet<string>) {
  try {
    // vendor는 조건 이름 뒤 공백도 심볼로 읽는다. 두 해석기에 같은 원문을 넘긴다.
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes)
      .replace(/^[ \t]*#(?:ifdef|ifndef|endif)\b.*/gm, line => line.trim().replace(/[ \t]+/g, " "));
    if (text.split(/[\r\n]/, 1)[0].trimEnd() !== `#section Act ${act}`) throw new Error("wrong section header");
    const { conds, stepLines } = lineConditions(text, symbols);
    if (!stepLines.length) throw new Error("section has no steps");
    return { text, conds, stepLines };
  } catch (error) {
    throw new Error(`act ${act}: ${String(error)}`, { cause: error });
  }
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
export function mergeCombos(
  act: number, perCombo: Line[][], conds: Cond[], stepLines: number[], definitions?: ReadonlySet<string>[],
): Line[] {
  if (definitions && definitions.length !== perCombo.length) throw new Error(`act ${act}: missing combination`);
  const merged = new Map<number, Line>();
  const keys = new Map<number, string>();
  for (const [i, combo] of perCombo.entries()) {
    const defs = definitions?.[i];
    const emitted = new Set<number>();
    for (const l of combo) {
      if (emitted.has(l.line)) throw new Error(`act ${act} line ${l.line} repeated in combination ${i + 1}`);
      emitted.add(l.line);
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
    if (defs) {
      for (const line of stepLines) {
        const cond = conds[line - 1];
        const enabled = !cond || defs.has(cond.symbol) !== cond.negate;
        if (emitted.has(line) !== enabled) throw new Error(`act ${act} line ${line} disagrees with combination ${i + 1}`);
      }
    }
  }
  const expected = new Set(stepLines);
  for (const line of merged.keys()) {
    if (!expected.has(line)) throw new Error(`act ${act} line ${line} is not a source step`);
  }
  for (const line of stepLines) {
    if (!merged.has(line)) throw new Error(`act ${act} line ${line} never evaluated`);
  }
  return [...merged.values()].sort((a, b) => a.line - b.line);
}
