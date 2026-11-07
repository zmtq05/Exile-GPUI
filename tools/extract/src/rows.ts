import { KOREAN_CHECKS } from "./config.ts";

/** 고정 스키마의 열 하나. 이름과 형식 이름은 `schema.min.json` 그대로다. */
export interface ColumnSpec {
  name: string;
  type: string;
  array?: boolean;
}

function normalize(value: unknown): unknown {
  if (value === undefined || value === null) return null;
  if (typeof value === "bigint") return value.toString(10);
  if (Array.isArray(value)) return value.map(normalize);
  return value;
}

/** 열 순서대로 읽은 행 값(`values[행][열]`)을 `_index`가 붙은 행 객체로 만든다. */
export function toRowObjects(columns: ColumnSpec[], values: unknown[][]): Record<string, unknown>[] {
  return values.map((row, index) => {
    const obj: Record<string, unknown> = { _index: index };
    columns.forEach((column, i) => {
      obj[column.name] = normalize(row[i]);
    });
    return obj;
  });
}

function containsString(value: unknown, wanted: ReadonlySet<string>, found: Set<string>): void {
  if (typeof value === "string") {
    if (wanted.has(value)) found.add(value);
  } else if (Array.isArray(value)) {
    for (const item of value) containsString(item, wanted, found);
  }
}

/** 한국어 표 어디에도 값이 없는 확인용 문자열 목록. */
export function missingKoreanChecks(korean: Record<string, Record<string, unknown>[]>): string[] {
  const wanted: ReadonlySet<string> = new Set(KOREAN_CHECKS);
  const found = new Set<string>();
  for (const rows of Object.values(korean)) {
    for (const row of rows) {
      for (const value of Object.values(row)) containsString(value, wanted, found);
      if (found.size === wanted.size) return [];
    }
  }
  return KOREAN_CHECKS.filter((check) => !found.has(check));
}
