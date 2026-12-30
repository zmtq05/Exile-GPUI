import { copyFile, mkdir } from "node:fs/promises";
import path from "node:path";
import { getFieldReader, getHeaderLength, readDatFile, type DatFile, type Header } from "pathofexile-dat/dat.js";
import { atomicWriteFile } from "./atomic.ts";
import type { ReadGameFile } from "./bundles.ts";
import { KOREAN_CHECKS, LANGUAGES, POE1_COLUMNS, POE2_COLUMNS, STAT_DESCRIPTIONS, TABLES, type Game } from "./config.ts";
import { missingColumns, missingKoreanChecks, rowWidthError, toRowObjects } from "./rows.ts";
import type { SchemaFile, SchemaTable } from "./schema.ts";

/** 읽을 수 있는 열의 헤더와 전체 스키마 행 너비를 계산한다. */
function buildColumns(game: Game, table: SchemaTable, datFile: DatFile) {
  const columns: { name: string; header: Header }[] = [];
  const inferSpirit = game === "poe2" && table.name === "SkillGems"
    && !table.columns.some(column => column.name === "IsSpiritGem");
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
    const spiritFlag = inferSpirit && index === 33 && column.name === null && column.type === "bool" && !column.array;
    const name = spiritFlag ? "IsSpiritGem" : column.name;
    // 원소 형식을 모르는 `array` 열과 이름 없는 열은 자리만 건너뛴다.
    if (name && column.type !== "array") {
      columns.push({ name, header });
    }
    offset += getHeaderLength(header, datFile);
  }
  return { columns, width: offset };
}

const utf16 = new TextDecoder("utf-16le", { fatal: true });

// 16.0.1은 종료 문자가 없는 문자열에서 계속 검색한다. 시작 위치부터 UTF-16 단위로만 읽는다.
function readString(dat: DatFile, start: number): string {
  const data = dat.readerVariable;
  if (start >= 8) {
    for (let end = start; end + 4 <= data.byteLength; end += 2) {
      if (data.getUint32(end, true) === 0) return end === start ? "" : utf16.decode(dat.dataVariable.subarray(start, end));
    }
  }
  throw new Error(`잘못된 문자열 위치 또는 종료 문자 누락: ${start}`);
}

// datc64의 길이와 포인터는 8바이트다. 16.0.1은 하위 4바이트만 읽어 잘린 값도 유효해 보인다.
function readSize(data: DataView, offset: number): number {
  if (data.getUint32(offset + 4, true) !== 0) throw new Error("길이 또는 위치가 번들 크기를 초과합니다.");
  return data.getUint32(offset, true);
}

function checkedCell({ type }: Header, dat: DatFile): ((data: DataView, offset: number) => unknown) | undefined {
  if (type.string) return (data, offset) => readString(dat, readSize(data, offset));
  if (type.boolean) return (data, offset) => {
    const value = data.getUint8(offset);
    if (value > 1) throw new Error(`잘못된 bool 값: ${value}`);
    return value === 1;
  };
  const key = type.key;
  if (key) return (data, offset) => {
    const index = data.getUint32(offset, true);
    const high = data.getUint32(offset + 4, true);
    if (index === 0xfefefefe && (high === 0xfefefefe || high === 0)) return null;
    if (high || (!key.foreign && index >= dat.rowCount)) throw new Error("행 참조가 범위를 벗어납니다.");
    return index;
  };
}

function fieldReader(header: Header, dat: DatFile) {
  const { type } = header;
  const cell = checkedCell(header, dat);
  const read = getFieldReader(header, dat);
  if (!type.array) {
    if (!cell) return read;
    return (row: number) => cell(dat.readerFixed, row * dat.rowLength + header.offset);
  }
  const stride = getHeaderLength({ type: { ...type, array: false } }, dat);
  return (row: number) => {
    const field = row * dat.rowLength + header.offset;
    const length = readSize(dat.readerFixed, field);
    if (!length) return [];
    const offset = readSize(dat.readerFixed, field + dat.memsize);
    if (offset < 8 || offset + stride * length > dat.dataVariable.length) throw new Error("배열이 파일 범위를 벗어납니다.");
    if (!cell) return read(row);
    const values = new Array<unknown>(length);
    for (let i = 0; i < length; i++) values[i] = cell(dat.readerVariable, offset + i * stride);
    return values;
  };
}

const BATCH_ROWS = 1024;

export function* readTableBatches(game: Game, table: SchemaTable, bytes: Uint8Array, file = table.name) {
  const { name } = table;
  try {
    const datFile = readDatFile(".datc64", bytes);
    if (!datFile.rowCount && datFile.dataFixed.length) throw new Error("빈 표에 행 데이터가 있습니다.");
    const { columns: schemaColumns, width } = buildColumns(game, table, datFile);
    const err = rowWidthError(file, width, datFile.rowLength, datFile.rowCount);
    if (err) throw new Error(err);
    let columns = schemaColumns;
    const wanted = (game === "poe1" ? POE1_COLUMNS : POE2_COLUMNS)[name];
    if (wanted) {
      columns = columns.filter(({ name }) => wanted.includes(name));
      const missing = missingColumns(wanted, columns.map(({ name }) => name));
      if (missing.length > 0) {
        let message = `${name}: 필요한 ${game} 스키마 열이 없다: ${missing.join(", ")}`;
        if (missing.includes("IsSpiritGem")) {
          const column = table.columns[33];
          message += `\n정신력 플래그는 34번째 열(0-based index 33)이 이름 없는 단일 bool일 때만 추정한다. 현재 열 33: name=${JSON.stringify(column?.name)}, type=${JSON.stringify(column?.type)}, array=${column?.array}`;
        }
        throw new Error(message);
      }
    }
    const readers = columns.map(({ name, header }) => ({ name, read: fieldReader(header, datFile) }));
    for (let start = 0; start < datFile.rowCount; start += BATCH_ROWS) {
      yield toRowObjects(readers, Math.min(BATCH_ROWS, datFile.rowCount - start), start);
    }
  } catch (error) {
    throw new Error(`${file}: ${String(error)}`, { cause: error });
  }
}

export async function writeTable(
  game: Game, table: SchemaTable, bytes: Uint8Array, source: string, target: string, checks: readonly string[],
) {
  let count = 0;
  let missing = checks;
  const keys: unknown[] = [];
  async function* json() {
    for (const rows of readTableBatches(game, table, bytes, source)) {
      if (missing.length) missing = missingKoreanChecks(rows, missing);
      // Rust Pair::load와 load_words는 같은 위치의 Id와 고유 아이템의 원문을 대조한다.
      if (table.name === "Words") {
        for (const row of rows) keys.push(row.Wordlist === 6 ? row.Text : undefined);
      } else if (Object.hasOwn(rows[0], "Id")) {
        for (const row of rows) keys.push(row.Id);
      }
      // UTF-8 변환 후 첫 묶음만 '['를 남기고 나머지는 ','로 바꾼다. 닫는 '\n]'는 마지막에 한 번만 쓴다.
      const body = Buffer.from(JSON.stringify(rows, null, 2));
      if (count) body[0] = ",".charCodeAt(0);
      yield body.subarray(0, -2);
      count += rows.length;
    }
    yield Buffer.from(count ? "\n]" : "[]");
  }
  await atomicWriteFile(target, json());
  return { count, missing, keys };
}

type TableResult = Awaited<ReturnType<typeof writeTable>>;

function checkPair(name: string, english: TableResult, korean: TableResult): void {
  if (english.count !== korean.count) {
    throw new Error(`${name}: 영어 ${english.count}행과 한국어 ${korean.count}행의 수가 다릅니다.`);
  }
  const index = english.keys.findIndex((key, i) => key !== korean.keys[i]);
  if (index !== -1) {
    const field = name === "Words" ? "Wordlist 또는 원문 Text" : "Id";
    throw new Error(`${name} 행 ${index}: 영어와 한국어 ${field} 값이 다릅니다.`);
  }
}

async function* statText(file: Uint8Array, source: string) {
  const chunk = 1024 * 1024;
  const decoder = new TextDecoder("utf-16le", { fatal: true });
  // UTF-16 단위당 UTF-8 최대 3바이트에 앞 조각에서 넘긴 상위 서로게이트 한 단위를 포함한다.
  const buffer = Buffer.alloc(3 * (chunk / 2 + 1));
  let nonempty = false;
  for (let start = 0; start < file.length; start += chunk) {
    const end = Math.min(start + chunk, file.length);
    let text: string;
    try {
      // 경계에 걸친 서로게이트 쌍은 다음 조각에서 완성하고, 마지막 조각에서 미완성 문자를 검사한다.
      text = decoder.decode(file.subarray(start, end), { stream: end < file.length });
    } catch (error) {
      throw new Error(`${source}의 UTF-16 형식이 잘못됐다.`, { cause: error });
    }
    nonempty ||= /\S/.test(text);
    // writeFile이 현재 조각을 다 쓴 뒤에만 다음 조각을 요청한다.
    yield buffer.subarray(0, buffer.write(text));
  }
  if (!nonempty) throw new Error(`${source} 파일이 비어 있다.`);
}

function tableNames(game: Game) {
  return game === "poe1" ? TABLES : Object.keys(POE2_COLUMNS);
}

function datSource(game: Game, name: string, language: string) {
  const root = game === "poe1" ? "Data" : "Data/Balance";
  const dir = language === "English" ? root : `${root}/${language}`;
  return `${dir}/${name}.datc64`;
}

function statSource(game: Game, name: string) {
  const root = game === "poe1" ? "Metadata" : "Data";
  return `${root}/StatDescriptions/${name}.csd`;
}

export function tableSources(game: Game): string[] {
  return [
    ...tableNames(game).flatMap(name => LANGUAGES.map(language => datSource(game, name, language))),
    ...STAT_DESCRIPTIONS.map(name => statSource(game, name)),
  ];
}

export async function extractStatDescriptions(game: Game, staging: string, readGameFile: ReadGameFile): Promise<void> {
  const outDir = path.join(staging, "StatDescriptions");
  for (const name of STAT_DESCRIPTIONS) {
    const source = statSource(game, name);
    const file = await readGameFile(source);
    if (!file) throw new Error(`${source} 파일이 색인에 없다.`);
    await atomicWriteFile(path.join(outDir, `${name}.csd`), statText(file, source));
    console.log(`StatDescriptions/${name}: ${file.length}바이트`);
  }
}

export async function extractTables(game: Game, staging: string, schema: SchemaFile, readGameFile: ReadGameFile): Promise<void> {
  const validFor = game === "poe1" ? 0x01 : 0x02;
  const tables = tableNames(game).map(name => {
    const table = schema.tables.find(t => t.name === name && (t.validFor & validFor));
    if (!table) throw new Error(`스키마에 ${game}용 표 ${name}이 없다.`);
    return table;
  });
  const checks = KOREAN_CHECKS[game];
  let missing: readonly string[] = checks;
  for (const language of LANGUAGES) await mkdir(path.join(staging, language), { recursive: true });
  for (const table of tables) {
    const name = table.name;
    let english: TableResult | undefined;
    let reuse: Uint8Array | undefined;
    for (const language of LANGUAGES) {
      const source = datSource(game, name, language);
      const target = path.join(staging, language, `${name}.json`);
      const file = await readGameFile(source, reuse);
      if (!file) {
        if (language === "English" || table.columns.some(c => c.localized)) throw new Error(`${source} 파일이 색인에 없다.`);
        // 공개 전 임시 디렉터리에서 앞서 검증한 영어 표를 그대로 복사한다.
        await copyFile(path.join(staging, "English", `${name}.json`), target);
        console.log(`${language}/${name}: 번역 열이 없어 영어 파일을 쓴다.`);
        continue;
      }
      const result = await writeTable(game, table, file, source, target, language === "Korean" ? missing : []);
      if (english) {
        checkPair(name, english, result);
        missing = result.missing;
      } else {
        // 영어 JSON 쓰기가 끝났다. 대조에는 행 수와 읽어 둔 키만 필요하다.
        english = result;
        reuse = file;
      }
      console.log(`${language}/${name}: ${result.count}행`);
    }
  }
  if (missing.length > 0) throw new Error(`한국어 표에서 확인용 값을 찾지 못했다: ${missing.join(", ")} (확인 대상: ${checks.join(", ")})`);
  console.log("한국어 확인용 값을 모두 찾았다.");
}
