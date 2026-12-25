/** 고정 스키마의 열 하나. 이름과 형식 이름은 `schema.min.json` 그대로다. */
export interface ColumnSpec {
  name: string;
  type: string;
  array?: boolean;
}

export function rowWidthError(file: string, schemaWidth: number, rowLength: number, rowCount: number): string | null {
  if (rowCount > 0 && schemaWidth !== rowLength) {
    return `${file}: 스키마 행 너비 ${schemaWidth}바이트와 파일 행 너비 ${rowLength}바이트가 다르다. schema.min.json을 새로 받고 source.json의 sha256을 갱신하라.`;
  }
  return null;
}

export function missingColumns(wanted: readonly string[], found: readonly string[]): string[] {
  return wanted.filter((name) => !found.includes(name));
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
export function missingKoreanChecks(korean: Record<string, Record<string, unknown>[]>, checks: readonly string[]): string[] {
  const wanted: ReadonlySet<string> = new Set(checks);
  const found = new Set<string>();
  for (const rows of Object.values(korean)) {
    for (const row of rows) {
      for (const value of Object.values(row)) containsString(value, wanted, found);
      if (found.size === wanted.size) return [];
    }
  }
  return checks.filter((check) => !found.has(check));
}
