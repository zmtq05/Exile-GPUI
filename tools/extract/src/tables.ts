// 사용: npm run tables -- [--game <poe1|poe2>] --patch <패치>
import { mkdir, mkdtemp, rename, rm, rmdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { getHeaderLength, readColumn, readDatFile, type DatFile, type Header } from "pathofexile-dat/dat.js";
import { EXTRACT_DIR, openPatch, parsePatch, rawPatchDir, reportExtractionError, type ReadGameFile } from "./bundles.ts";
import { KOREAN_CHECKS, LANGUAGES, POE1_COLUMNS, POE2_COLUMNS, STAT_DESCRIPTIONS, TABLES, type Game } from "./config.ts";
import { missingColumns, missingKoreanChecks, rowWidthError, toRowObjects, type ColumnSpec } from "./rows.ts";
import { ensureSchema, sha256 } from "./schema.ts";

const TOOL = "pathofexile-dat@16.0.1";
const SCHEMA_VERSION = 7; // pathofexile-dat@16.0.1이 읽는 스키마 형식 번호
const SCHEMA_PATH = path.join(EXTRACT_DIR, "schema", "schema.min.json");
const SCHEMA_SOURCE_PATH = path.join(EXTRACT_DIR, "schema", "SOURCE.md");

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

/** 읽을 수 있는 열의 헤더와 전체 스키마 행 너비를 계산한다. */
function buildColumns(table: SchemaTable, datFile: DatFile): { columns: { spec: ColumnSpec; header: Header }[]; width: number } {
  const columns: { spec: ColumnSpec; header: Header }[] = [];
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
      columns.push({ spec: { name, type: column.type, array: column.array }, header });
    }
    offset += getHeaderLength(header, datFile);
  }
  return { columns, width: offset };
}

/** 능력치 줄 문구 파일은 한 파일에 모든 언어가 든 UTF-16 글이다. UTF-8로 바꿔 그대로 둔다. */
async function extractStatDescriptions(game: Game, staging: string, readGameFile: ReadGameFile): Promise<void> {
  const root = game === "poe1" ? "Metadata" : "Data";
  const outDir = path.join(staging, "tables", "StatDescriptions");
  await mkdir(outDir, { recursive: true });
  for (const name of STAT_DESCRIPTIONS) {
    const file = await readGameFile(`${root}/StatDescriptions/${name}.csd`);
    if (!file) throw new Error(`${root}/StatDescriptions/${name}.csd 파일이 색인에 없다.`);
    await writeFile(path.join(outDir, `${name}.csd`), new TextDecoder("utf-16le").decode(file));
    console.log(`StatDescriptions/${name}: ${file.length}바이트`);
  }
}

async function extractTables(game: Game, staging: string, schema: SchemaFile, readGameFile: ReadGameFile): Promise<void> {
  const validFor = game === "poe1" ? 0x01 : 0x02;
  const englishDir = game === "poe1" ? "Data" : "Data/Balance";
  const tables = game === "poe1" ? TABLES : Object.keys(POE2_COLUMNS);
  const korean: Record<string, Record<string, unknown>[]> = {};
  for (const language of LANGUAGES) {
    const languageDir = language === "English" ? englishDir : `${englishDir}/${language}`;
    const outDir = path.join(staging, "tables", language);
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
      const { columns: schemaColumns, width } = buildColumns(table, datFile);
      const err = rowWidthError(`${language}/${name}`, width, datFile.rowLength, datFile.rowCount);
      if (err) throw new Error(err);
      let columns = schemaColumns;
      const wanted = (game === "poe1" ? POE1_COLUMNS : POE2_COLUMNS)[name];
      if (wanted) {
        columns = columns.filter(({ spec }) => wanted.includes(spec.name));
        const missing = missingColumns(wanted, columns.map(({ spec }) => spec.name));
        if (missing.length > 0) {
          let message = `${name}: 필요한 ${game} 스키마 열이 없다: ${missing.join(", ")}`;
          if (missing.includes("IsSpiritGem")) {
            const column = table.columns[33];
            message += `\n정신력 플래그는 34번째 열(0-based index 33)이 이름 없는 단일 bool일 때만 추정한다. 현재 열 33: name=${JSON.stringify(column?.name)}, type=${JSON.stringify(column?.type)}, array=${column?.array}`;
          }
          throw new Error(message);
        }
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
}

function warnCleanup(error: unknown): void {
  console.warn(`표 추출 임시 경로 정리 실패: ${String(error)}`);
}

async function publishTables(outRoot: string, staging: string): Promise<void> {
  const tables = path.join(outRoot, "tables");
  const stagedTables = path.join(staging, "tables");
  const previous = `${staging}-previous`;
  const lock = path.join(outRoot, ".tables-publish");
  await mkdir(lock);
  try {
    // Windows에서는 비어 있지 않은 기존 디렉터리 위로 rename할 수 없다.
    let hadPrevious = false;
    try {
      await rename(tables, previous);
      hadPrevious = true;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
    }

    let installed = false;
    try {
      await rename(stagedTables, tables);
      installed = true;
      await rename(path.join(staging, "extract-meta.json"), path.join(outRoot, "extract-meta.json"));
    } catch (error) {
      try {
        if (installed) await rename(tables, stagedTables);
        if (hadPrevious) await rename(previous, tables);
      } catch (restoreError) {
        throw new Error(`표 게시 실패(${String(error)}) 후 복원 실패: ${previous}: ${String(restoreError)}`, { cause: restoreError });
      }
      throw error;
    }
    if (hadPrevious) await rm(previous, { recursive: true, force: true }).catch(warnCleanup);
  } finally {
    await rmdir(lock).catch(warnCleanup);
  }
}

async function main(): Promise<void> {
  const { game, patch } = await parsePatch("tables");
  const { bytes: schemaBytes, sha256: schemaSha } = await ensureSchema({
    schemaPath: SCHEMA_PATH,
    sourceMdPath: SCHEMA_SOURCE_PATH,
  });
  const schema = JSON.parse(schemaBytes.toString("utf8")) as SchemaFile;
  if (schema.version !== SCHEMA_VERSION) throw new Error(`스키마 형식 ${schema.version}은 ${TOOL}이 읽는 ${SCHEMA_VERSION}과 다르다.`);

  const { indexBin, readGameFile } = await openPatch(game, patch);
  const indexSha = sha256(indexBin);
  const outRoot = rawPatchDir(game, patch);
  await mkdir(outRoot, { recursive: true });
  const staging = await mkdtemp(path.join(outRoot, ".tables-"));
  try {
    await extractTables(game, staging, schema, readGameFile);
    await extractStatDescriptions(game, staging, readGameFile);
    await writeFile(
      path.join(staging, "extract-meta.json"),
      JSON.stringify({ ...(game === "poe2" ? { game } : {}), patch, tool: TOOL, schema_sha256: schemaSha, index_sha256: indexSha, fetched_at: new Date().toISOString() }, null, 2),
    );
    await publishTables(outRoot, staging);
  } finally {
    await rm(staging, { recursive: true, force: true }).catch(warnCleanup);
  }
}

await main().catch(reportExtractionError);
