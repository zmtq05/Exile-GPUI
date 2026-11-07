// 사용: npm run tables -- --patch <패치>
// CDN 색인과 번들에서 표를 읽어 build/raw/<patch>/tables/{English,Korean}/<표>.json 을 쓴다.
import { parseArgs } from "node:util";
import { createHash } from "node:crypto";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { decompressSliceInBundle, decompressedBundleSize, getFileInfo, readIndexBundle, toCdnUrl, type IndexBundle } from "pathofexile-dat/bundles.js";
import { getHeaderLength, readColumn, readDatFile, type DatFile, type Header } from "pathofexile-dat/dat.js";
import { KOREAN_CHECKS, LANGUAGES, TABLES } from "./config.ts";
import { missingKoreanChecks, toRowObjects, type ColumnSpec } from "./rows.ts";

const TOOL = "pathofexile-dat@16.0.1";
const SCHEMA_VERSION = 7; // pathofexile-dat@16.0.1이 읽는 스키마 형식 번호
const VALID_FOR_POE1 = 1;
const EXTRACT_DIR = path.resolve(import.meta.dirname, "..");
const REPO_ROOT = path.resolve(EXTRACT_DIR, "..", "..");
const SCHEMA_PATH = path.join(EXTRACT_DIR, "schema", "schema.min.json");
const CACHE_ROOT = path.join(EXTRACT_DIR, ".cache");

// 3.x(PoE1) 경로. 영어는 Data, 한국어는 Data/Korean 아래에 있다.
const LANGUAGE_DIR: Record<(typeof LANGUAGES)[number], string> = {
  English: "Data",
  Korean: "Data/Korean",
};

interface SchemaColumn {
  name: string | null;
  array: boolean;
  type: string;
  localized: boolean;
  interval: boolean;
}
interface SchemaTable {
  validFor: number;
  name: string;
  columns: SchemaColumn[];
}
interface SchemaFile {
  version: number;
  tables: SchemaTable[];
}

function fail(message: string): never {
  console.error(`오류: ${message}`);
  process.exit(1);
}

function sha256(data: Uint8Array): string {
  return createHash("sha256").update(data).digest("hex");
}

function parsePatch(): string {
  let patch: string | undefined;
  try {
    patch = parseArgs({ options: { patch: { type: "string" } }, strict: true }).values.patch;
  } catch (error) {
    fail(`${(error as Error).message}\n사용법: npm run tables -- --patch <패치>`);
  }
  if (!patch) fail("--patch <패치> 인자가 필요하다. 예: npm run tables -- --patch 3.29.3.4");
  // 경로와 URL에 그대로 쓰므로 3.x 패치 번호 모양만 받는다.
  if (!/^3(\.\d+)+$/.test(patch)) fail(`패치 번호 모양이 맞지 않는다: ${patch} (예: 3.29.3.4)`);
  return patch;
}

/** 번들을 CDN에서 받는다. 같은 패치의 번들은 .cache 에 보관한다. */
async function fetchBundle(patch: string, name: string): Promise<Uint8Array> {
  const cached = path.join(CACHE_ROOT, patch, name.replace(/\//g, "@"));
  try {
    return new Uint8Array(await readFile(cached));
  } catch {
    // 캐시에 없으면 받는다.
  }
  const url = toCdnUrl(patch, name);
  console.log(`받는 중: ${url}`);
  const response = await fetch(url);
  if (!response.ok) fail(`${url} 응답이 ${response.status}이다.`);
  const bytes = new Uint8Array(await response.arrayBuffer());
  await mkdir(path.dirname(cached), { recursive: true });
  await writeFile(cached, bytes);
  return bytes;
}

async function readGameFile(patch: string, index: IndexBundle, fullPath: string): Promise<Uint8Array | null> {
  const info = getFileInfo(fullPath, index.bundlesInfo, index.filesInfo);
  if (!info) return null;
  const bundle = await fetchBundle(patch, info.bundle);
  const contents = new Uint8Array(info.size);
  decompressSliceInBundle(bundle, info.offset, contents);
  return contents;
}

/** 스키마 열로 헤더를 만들고 읽을 수 있는 열만 `{spec, header}`로 돌려준다. */
function buildColumns(table: SchemaTable, datFile: DatFile): { spec: ColumnSpec; header: Header }[] {
  const out: { spec: ColumnSpec; header: Header }[] = [];
  let offset = 0;
  for (const column of table.columns) {
    const header: Header = {
      offset,
      type: {
        array: column.array,
        interval: column.interval,
        integer:
          column.type === "u16" ? { unsigned: true, size: 2 }
          : column.type === "u32" ? { unsigned: true, size: 4 }
          : column.type === "i16" ? { unsigned: false, size: 2 }
          : column.type === "i32" ? { unsigned: false, size: 4 }
          : column.type === "enumrow" ? { unsigned: false, size: 4 }
          : undefined,
        decimal: column.type === "f32" ? { size: 4 } : undefined,
        string: column.type === "string" ? {} : undefined,
        boolean: column.type === "bool" ? {} : undefined,
        key: column.type === "row" || column.type === "foreignrow" ? { foreign: column.type === "foreignrow" } : undefined,
      },
    };
    // 원소 형식을 모르는 `array` 열과 이름 없는 열은 자리만 건너뛴다.
    if (column.name && column.type !== "array") {
      out.push({ spec: { name: column.name, type: column.type, array: column.array }, header });
    }
    offset += getHeaderLength(header, datFile);
  }
  return out;
}

async function main(): Promise<void> {
  const patch = parsePatch();

  const schemaBytes = new Uint8Array(await readFile(SCHEMA_PATH));
  const schema = JSON.parse(Buffer.from(schemaBytes).toString("utf8")) as SchemaFile;
  if (schema.version !== SCHEMA_VERSION) fail(`스키마 형식 ${schema.version}은 ${TOOL}이 읽는 ${SCHEMA_VERSION}과 다르다.`);
  const schemaSha = sha256(schemaBytes);

  const indexBin = await fetchBundle(patch, "_.index.bin");
  const indexSha = sha256(indexBin);
  const indexBundle = new Uint8Array(decompressedBundleSize(indexBin));
  decompressSliceInBundle(indexBin, 0, indexBundle);
  const index = readIndexBundle(indexBundle);

  const outRoot = path.join(REPO_ROOT, "build", "raw", patch);
  await rm(path.join(outRoot, "tables"), { recursive: true, force: true });

  const korean: Record<string, Record<string, unknown>[]> = {};
  for (const language of LANGUAGES) {
    const outDir = path.join(outRoot, "tables", language);
    await mkdir(outDir, { recursive: true });
    for (const name of TABLES) {
      const candidates = schema.tables.filter((t) => t.name === name);
      const table = candidates.find((t) => t.validFor & VALID_FOR_POE1);
      if (!table) fail(`스키마에 PoE1용 표 ${name}이 없다.`);

      let file = await readGameFile(patch, index, `${LANGUAGE_DIR[language]}/${name}.datc64`);
      if (!file) {
        // 번역할 열이 없는 표만 영어 파일을 그대로 쓴다. 번역할 열이 있는데 한국어 파일이 없으면 조용히 영어로 대체하지 않고 멈춘다.
        if (language !== "English" && !table.columns.some((c) => c.localized)) {
          console.log(`${language}/${name}: 번역 열이 없어 영어 파일을 쓴다.`);
          file = await readGameFile(patch, index, `${LANGUAGE_DIR.English}/${name}.datc64`);
        }
        if (!file) fail(`${LANGUAGE_DIR[language]}/${name}.datc64 파일이 색인에 없다.`);
      }
      const datFile = readDatFile(".datc64", file);
      const columns = buildColumns(table, datFile);
      const values: unknown[][] = Array.from({ length: datFile.rowCount }, () => []);
      for (const { header } of columns) {
        readColumn(header, datFile).forEach((value, row) => values[row]!.push(value));
      }
      const rows = toRowObjects(columns.map((c) => c.spec), values);
      if (language === "Korean") korean[name] = rows;
      await writeFile(path.join(outDir, `${name}.json`), JSON.stringify(rows, null, 2));
      console.log(`${language}/${name}: ${rows.length}행`);
    }
  }

  await writeFile(
    path.join(outRoot, "extract-meta.json"),
    JSON.stringify({ patch, tool: TOOL, schema_sha256: schemaSha, index_sha256: indexSha, fetched_at: new Date().toISOString() }, null, 2),
  );

  const missing = missingKoreanChecks(korean);
  if (missing.length > 0) fail(`한국어 표에서 확인용 값을 찾지 못했다: ${missing.join(", ")} (확인 대상: ${KOREAN_CHECKS.join(", ")})`);
  console.log("한국어 확인용 값 세 개를 모두 찾았다.");
}

await main();
