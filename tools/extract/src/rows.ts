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
  if (typeof value === "number" && !Number.isFinite(value)) throw new Error("유한한 숫자가 아닙니다.");
  if (typeof value === "bigint") return value.toString(10);
  if (Array.isArray(value)) return value.map(normalize);
  return value;
}

/** 중간 행렬 없이 표의 열을 원본에서 읽어 바로 행 객체에 쓴다. */
export function toRowObjects(columns: { name: string; read: (index: number) => unknown }[], count: number, start = 0): Record<string, unknown>[] {
  const rows = new Array<Record<string, unknown>>(count);
  // 큰 표에서 열을 하나씩 추가하면 V8이 각 행을 사전으로 바꾼다.
  // 열 순서와 _index 자리를 미리 잡고 값만 채운다. 좁은 표는 복사 비용이 더 크다.
  const template = columns.length >= 16
    ? Object.fromEntries([["_index", 0], ...columns.map(({ name }) => [name, null])])
    : undefined;
  for (let offset = 0; offset < count; offset++) {
    const index = start + offset;
    const obj: Record<string, unknown> = template ? { ...template, _index: index } : { _index: index };
    for (const { name, read } of columns) {
      try {
        obj[name] = normalize(read(index));
      } catch (error) {
        throw new Error(`${name}[${index}]: ${String(error)}`, { cause: error });
      }
    }
    rows[offset] = obj;
  }
  return rows;
}

function containsString(value: unknown, wanted: ReadonlySet<string>, found: Set<string>): void {
  if (typeof value === "string") {
    if (wanted.has(value)) found.add(value);
  } else if (Array.isArray(value)) {
    for (const item of value) containsString(item, wanted, found);
  }
}

/** 이 표에서도 찾지 못한 문자열만 다음 한국어 표로 넘긴다. */
export function missingKoreanChecks(rows: Record<string, unknown>[], checks: readonly string[]): string[] {
  const wanted: ReadonlySet<string> = new Set(checks);
  const found = new Set<string>();
  for (const row of rows) {
    for (const value of Object.values(row)) containsString(value, wanted, found);
    if (found.size === wanted.size) return [];
  }
  return checks.filter((check) => !found.has(check));
}
