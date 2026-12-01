// 사용: npm run tables [-- --game <poe1|poe2> --patch <패치|latest>]
import { createHash } from "node:crypto";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { getHeaderLength, readColumn, readDatFile, type DatFile, type Header } from "pathofexile-dat/dat.js";
import { EXTRACT_DIR, openPatch, parsePatch, rawPatchDir, reportExtractionError } from "./bundles.ts";
import { KOREAN_CHECKS, LANGUAGES, POE2_COLUMNS, TABLES } from "./config.ts";
import { missingKoreanChecks, toRowObjects, type ColumnSpec } from "./rows.ts";

const TOOL = "pathofexile-dat@16.0.1";
const SCHEMA_VERSION = 7; // pathofexile-dat@16.0.1이 읽는 스키마 형식 번호
const SCHEMA_PATH = path.join(EXTRACT_DIR, "schema", "schema.min.json");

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
  for (const [index, column] of table.columns.entries()) {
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
    // 0.5.5.10 PoE2 SkillGems의 34번째 열은 정신력 미가공 젬 대상 플래그다.
    // 세공 가능 행에서 true는 4/8/14단계, false인 비보조는 1/3/5/7/9/11/13단계다.
    // 정신력을 점유하되 스킬 미가공 젬으로 세공하는 해골 궁수와 야수 길들이기는 false다.
    const spiritFlag = table.name === "SkillGems" && (table.validFor & 0x02) !== 0
      && index === 33 && column.name === null && column.type === "bool" && !column.array;
    const name = spiritFlag ? "IsSpiritGem" : column.name;
    // 원소 형식을 모르는 `array` 열과 이름 없는 열은 자리만 건너뛴다.
    if (name && column.type !== "array") {
      out.push({ spec: { name, type: column.type, array: column.array }, header });
    }
    offset += getHeaderLength(header, datFile);
  }
  return out;
}

async function main(): Promise<void> {
  const { game, patch } = await parsePatch("tables");
  const validFor = game === "poe1" ? 0x01 : 0x02;
  const englishDir = game === "poe1" ? "Data" : "Data/Balance";
  const tables = game === "poe1" ? TABLES : Object.keys(POE2_COLUMNS);

  const schemaBytes = new Uint8Array(await readFile(SCHEMA_PATH));
  const schema = JSON.parse(Buffer.from(schemaBytes).toString("utf8")) as SchemaFile;
  if (schema.version !== SCHEMA_VERSION) throw new Error(`스키마 형식 ${schema.version}은 ${TOOL}이 읽는 ${SCHEMA_VERSION}과 다르다.`);
  const schemaSha = sha256(schemaBytes);

  const { indexBin, readGameFile } = await openPatch(game, patch);
  const indexSha = sha256(indexBin);

  const outRoot = rawPatchDir(game, patch);
  await rm(path.join(outRoot, "tables"), { recursive: true, force: true });

  const korean: Record<string, Record<string, unknown>[]> = {};
  for (const language of LANGUAGES) {
    const languageDir = language === "English" ? englishDir : `${englishDir}/${language}`;
    const outDir = path.join(outRoot, "tables", language);
    await mkdir(outDir, { recursive: true });
    for (const name of tables) {
      const table = schema.tables.find((t) => t.name === name && (t.validFor & validFor));
      if (!table) throw new Error(`스키마에 ${game}용 표 ${name}이 없다.`);

      let file = await readGameFile(`${languageDir}/${name}.datc64`);
      if (!file) {
        // 번역할 열이 없는 표만 영어 파일을 그대로 쓴다. 번역할 열이 있는데 한국어 파일이 없으면 조용히 영어로 대체하지 않고 멈춘다.
        if (language !== "English" && !table.columns.some((c) => c.localized)) {
          console.log(`${language}/${name}: 번역 열이 없어 영어 파일을 쓴다.`);
          file = await readGameFile(`${englishDir}/${name}.datc64`);
        }
        if (!file) throw new Error(`${languageDir}/${name}.datc64 파일이 색인에 없다.`);
      }
      const datFile = readDatFile(".datc64", file);
      let columns = buildColumns(table, datFile);
      if (game === "poe2") {
        const wanted = POE2_COLUMNS[name]!;
        columns = columns.filter(({ spec }) => wanted.includes(spec.name));
        if (columns.length !== wanted.length) throw new Error(`${name}: 필요한 PoE2 스키마 열이 없다.`);
      }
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

  const checks = KOREAN_CHECKS[game];
  const missing = missingKoreanChecks(korean, checks);
  if (missing.length > 0) throw new Error(`한국어 표에서 확인용 값을 찾지 못했다: ${missing.join(", ")} (확인 대상: ${checks.join(", ")})`);
  console.log("한국어 확인용 값을 모두 찾았다.");

  await writeFile(
    path.join(outRoot, "extract-meta.json"),
    JSON.stringify({ ...(game === "poe2" ? { game } : {}), patch, tool: TOOL, schema_sha256: schemaSha, index_sha256: indexSha, fetched_at: new Date().toISOString() }, null, 2),
  );
}

await main().catch(reportExtractionError);
