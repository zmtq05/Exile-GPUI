// 사용: npm run tables [-- --patch <패치|latest>]
// CDN 색인과 번들에서 표를 읽어 build/raw/<patch>/tables/{English,Korean}/<표>.json 을 쓴다.
import { createHash } from "node:crypto";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { getHeaderLength, readColumn, readDatFile, type DatFile, type Header } from "pathofexile-dat/dat.js";
import { EXTRACT_DIR, REPO_ROOT, openPatch, parsePatch, reportExtractionError } from "./bundles.ts";
import { KOREAN_CHECKS, LANGUAGES, TABLES } from "./config.ts";
import { missingKoreanChecks, toRowObjects, type ColumnSpec } from "./rows.ts";

const TOOL = "pathofexile-dat@16.0.1";
const SCHEMA_VERSION = 7; // pathofexile-dat@16.0.1이 읽는 스키마 형식 번호
const VALID_FOR_POE1 = 1;
const SCHEMA_PATH = path.join(EXTRACT_DIR, "schema", "schema.min.json");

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

function sha256(data: Uint8Array): string {
  return createHash("sha256").update(data).digest("hex");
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
  const patch = await parsePatch("tables");

  const schemaBytes = new Uint8Array(await readFile(SCHEMA_PATH));
  const schema = JSON.parse(Buffer.from(schemaBytes).toString("utf8")) as SchemaFile;
  if (schema.version !== SCHEMA_VERSION) throw new Error(`스키마 형식 ${schema.version}은 ${TOOL}이 읽는 ${SCHEMA_VERSION}과 다르다.`);
  const schemaSha = sha256(schemaBytes);

  const { indexBin, readGameFile } = await openPatch(patch);
  const indexSha = sha256(indexBin);

  const outRoot = path.join(REPO_ROOT, "build", "raw", patch);
  await rm(path.join(outRoot, "tables"), { recursive: true, force: true });

  const korean: Record<string, Record<string, unknown>[]> = {};
  for (const language of LANGUAGES) {
    const outDir = path.join(outRoot, "tables", language);
    await mkdir(outDir, { recursive: true });
    for (const name of TABLES) {
      const candidates = schema.tables.filter((t) => t.name === name);
      const table = candidates.find((t) => t.validFor & VALID_FOR_POE1);
      if (!table) throw new Error(`스키마에 PoE1용 표 ${name}이 없다.`);

      let file = await readGameFile(`${LANGUAGE_DIR[language]}/${name}.datc64`);
      if (!file) {
        // 번역할 열이 없는 표만 영어 파일을 그대로 쓴다. 번역할 열이 있는데 한국어 파일이 없으면 조용히 영어로 대체하지 않고 멈춘다.
        if (language !== "English" && !table.columns.some((c) => c.localized)) {
          console.log(`${language}/${name}: 번역 열이 없어 영어 파일을 쓴다.`);
          file = await readGameFile(`${LANGUAGE_DIR.English}/${name}.datc64`);
        }
        if (!file) throw new Error(`${LANGUAGE_DIR[language]}/${name}.datc64 파일이 색인에 없다.`);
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
  if (missing.length > 0) throw new Error(`한국어 표에서 확인용 값을 찾지 못했다: ${missing.join(", ")} (확인 대상: ${KOREAN_CHECKS.join(", ")})`);
  console.log("한국어 확인용 값 세 개를 모두 찾았다.");
}

await main().catch(reportExtractionError);
