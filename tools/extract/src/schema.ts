import { createHash } from "node:crypto";
import { mkdir, readdir, readFile, rm, rmdir } from "node:fs/promises";
import path from "node:path";
import { atomicWriteFile, isMissing, warnCleanup } from "./atomic.ts";

export const TOOL = "pathofexile-dat@16.0.1";
const SCHEMA_VERSION = 7;
const COLUMN_TYPES = new Set(["bool", "string", "i16", "u16", "i32", "u32", "f32", "array", "row", "foreignrow", "enumrow"]);

export interface SchemaTable {
  validFor: number;
  name: string;
  columns: {
    name: string | null;
    type: string;
    array: boolean;
    localized: boolean;
    interval: boolean;
  }[];
}
export interface SchemaFile {
  version: number;
  tables: SchemaTable[];
}

function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function parseObject(file: string, source: string | Uint8Array): Record<string, unknown> {
  try {
    const text = typeof source === "string" ? source : new TextDecoder("utf-8", { fatal: true }).decode(source);
    const parsed: unknown = JSON.parse(text);
    if (record(parsed)) return parsed;
  } catch (error) {
    throw new Error(`${file}의 JSON을 읽을 수 없습니다.`, { cause: error });
  }
  throw new Error(`${file}에 JSON 객체가 필요합니다.`);
}

export function parseSchemaSource(source: string | Uint8Array): { url: string; sha256: string } {
  const { url, sha256 } = parseObject("source.json", source);
  const parsed = typeof url === "string" && URL.canParse(url) ? new URL(url) : null;
  if (typeof url !== "string" || !/^https?:\/\/[^/\\\s?#][^\\\s]*$/i.test(url) || !parsed || parsed.username || parsed.password) {
    throw new Error("source.json의 url에 HTTP(S) 주소를 지정하세요.");
  }
  if (typeof sha256 !== "string" || !/^[a-f0-9]{64}$/.test(sha256)) {
    throw new Error("source.json의 sha256에 소문자 16진수 64자리를 지정하세요.");
  }
  return { url, sha256 };
}

export function parseSchema(bytes: Uint8Array): SchemaFile {
  const { version, tables } = parseObject("schema.min.json", bytes);
  if (version !== SCHEMA_VERSION) throw new Error(`schema.min.json 형식 ${version}은 ${TOOL}이 읽는 ${SCHEMA_VERSION}과 다르다.`);
  if (!Array.isArray(tables) || !tables.length) throw new Error("schema.min.json에 tables 배열이 필요합니다.");
  const games = new Map<string, number>();
  const checked = tables.map((table, index): SchemaTable => {
    if (!record(table) || typeof table.name !== "string" || !table.name.trim()
      || (table.validFor !== 1 && table.validFor !== 2 && table.validFor !== 3)
      || !Array.isArray(table.columns) || !table.columns.length) {
      throw new Error(`schema.min.json의 tables[${index}] 형식이 잘못됐습니다.`);
    }
    const { name, validFor } = table;
    const previous = games.get(name) ?? 0;
    if (previous & validFor) throw new Error(`schema.min.json에 ${name} 표가 중복됩니다.`);
    games.set(name, previous | validFor);
    const names = new Set(["_index", "__proto__"]);
    const columns = table.columns.map((column, i) => {
      if (!record(column) || typeof column.type !== "string" || !COLUMN_TYPES.has(column.type)
        || typeof column.array !== "boolean" || typeof column.interval !== "boolean" || typeof column.localized !== "boolean"
        || (column.type === "array" && !column.array)
        || (column.interval && (column.array || !["i16", "u16", "i32", "u32", "f32", "enumrow"].includes(column.type)))
        || (column.name !== null && (typeof column.name !== "string" || !column.name.trim() || names.has(column.name)))) {
        throw new Error(`schema.min.json의 ${name}.columns[${i}] 형식이나 이름이 잘못됐습니다.`);
      }
      if (column.name !== null) names.add(column.name);
      return { name: column.name, type: column.type, array: column.array, localized: column.localized, interval: column.interval };
    });
    return { name, validFor, columns };
  });
  return { version, tables: checked };
}

export function sha256(bytes: Uint8Array): string {
  return createHash("sha256").update(bytes).digest("hex");
}

export async function ensureSchema({ schemaPath, sourcePath, fetchImpl = fetch }: {
  schemaPath: string;
  sourcePath: string;
  fetchImpl?: typeof fetch;
}): Promise<{ schema: SchemaFile; sha256: string }> {
  const source = parseSchemaSource(await readFile(sourcePath));
  const cached = await readFile(schemaPath).catch((error: unknown) => {
    if (!isMissing(error)) throw error;
    return undefined;
  });
  if (cached !== undefined) {
    const actual = sha256(cached);
    if (actual !== source.sha256) {
      throw new Error(`${schemaPath}의 SHA-256이 source.json과 일치하지 않습니다. 수동 수정 여부를 확인하세요. 기대값 ${source.sha256}, 실제값 ${actual}.`);
    }
    return { schema: parseSchema(cached), sha256: actual };
  }

  const response = await fetchImpl(source.url);
  if (response.status !== 200) {
    await response.body?.cancel();
    throw new Error(`스키마를 받지 못했습니다. ${source.url}의 응답은 HTTP ${response.status}입니다.`);
  }
  const bytes = Buffer.from(await response.arrayBuffer());
  const actual = sha256(bytes);
  if (actual !== source.sha256) {
    throw new Error(`내려받은 스키마의 SHA-256이 source.json과 일치하지 않습니다. 업스트림 latest가 바뀌었다면 새 스키마를 확인한 뒤 source.json을 갱신하세요. 기대값 ${source.sha256}, 실제값 ${actual}.`);
  }

  const schema = parseSchema(bytes);
  const dir = path.dirname(schemaPath);
  await mkdir(dir, { recursive: true });
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    if (!entry.isDirectory() || !/^\.schema-[a-zA-Z0-9]{6}$/.test(entry.name)) continue;
    const abandoned = path.join(dir, entry.name);
    await rm(path.join(abandoned, "schema"), { force: true }).catch(warnCleanup);
    await rmdir(abandoned).catch(warnCleanup);
  }
  await atomicWriteFile(schemaPath, bytes);
  return { schema, sha256: actual };
}
