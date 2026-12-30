import { readFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import { isMarkedAsUntransferable } from "node:worker_threads";
import { decompressSliceInBundle, decompressedBundleSize } from "pathofexile-dat/bundles.js";
import { atomicWriteFile, isMissing } from "./atomic.ts";
import type { Game } from "./config.ts";

export const EXTRACT_DIR = path.resolve(import.meta.dirname, "..");
export const REPO_ROOT = path.resolve(EXTRACT_DIR, "..", "..");
const CACHE_ROOT = path.join(EXTRACT_DIR, ".cache");
const CDN_HOST: Record<Game, string> = {
  poe1: "https://patch.poecdn.com",
  poe2: "https://patch-poe2.poecdn.com",
};

export function rawPatchDir(game: Game, patch: string): string {
  checkPatch(game, patch);
  const build = path.join(REPO_ROOT, "build");
  return path.join(game === "poe1" ? build : path.join(build, game), "raw", patch);
}

export type ReadGameFile = (fullPath: string) => Promise<Uint8Array | null>;

export class MissingGamePath extends Error {
  constructor(readonly patch: string, readonly path: string) {
    super(`패치 ${patch}에 ${path}이(가) 없다.`);
  }
}

export function parsePatch(command: "tables" | "assets", args = process.argv.slice(2)): { game: Game; patch: string } {
  const usage = `사용법: npm run ${command} -- [--game <poe1|poe2>] --patch <패치>
최신 패치 번호: cargo run -p datapack-build -- --game <poe1|poe2> latest-patch`;
  let values;
  try {
    ({ values } = parseArgs({ args, options: { game: { type: "string" }, patch: { type: "string" } }, strict: true }));
  } catch (error) {
    throw new Error(`${(error as Error).message}\n${usage}`);
  }
  const game = values.game ?? "poe1";
  if (game !== "poe1" && game !== "poe2") throw new Error(`지원하지 않는 게임: ${game}\n${usage}`);
  const { patch } = values;
  if (!patch) throw new Error(`패치 번호를 --patch로 지정하세요.
${usage}`);
  checkPatch(game, patch);
  return { game, patch };
}

function checkPatch(game: Game, patch: string): void {
  const pattern = game === "poe1" ? /^3(\.\d+)+$/ : /^(?:0|[1-9]\d*)(\.\d+)+$/;
  if (!pattern.test(patch) || patch.split(".").some(part => Number(part) > 0xffffffff)) {
    throw new Error(`패치 번호 모양이 맞지 않는다: ${game} ${patch}`);
  }
}

export function reportExtractionError(error: unknown): void {
  console.error(`오류: ${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
}

const FETCH_ATTEMPTS = 4;

/** CDN 가장자리 서버가 새 번들에 잠시 404·5xx를 줄 때가 있어 몇 번 다시 받는다. */
async function fetchWithRetry<T>(url: string, decode: (bytes: Uint8Array) => T): Promise<{ bytes: Uint8Array; result: T }> {
  for (let attempt = 1; ; attempt++) {
    let failure: string;
    try {
      const response = await fetch(url);
      if (response.ok && response.status !== 206) {
        const bytes = new Uint8Array(await response.arrayBuffer());
        try {
          return { bytes, result: decode(bytes) };
        } catch (error) {
          failure = `번들 검증 실패: ${String(error)}`;
        }
      } else {
        await response.body?.cancel();
        failure = `응답이 ${response.status}이다`;
        if (response.status !== 206 && response.status !== 404 && response.status < 500) throw new Error(`${url} ${failure}.`);
      }
    } catch (error) {
      if (!(error instanceof TypeError)) throw error;
      failure = `연결 실패: ${error.message}`;
    }
    if (attempt >= FETCH_ATTEMPTS) throw new Error(`${url} ${failure}. ${FETCH_ATTEMPTS}번 시도했다.`);
    console.log(`${url} ${failure}. 다시 받는다 (${attempt}/${FETCH_ATTEMPTS}).`);
    await new Promise((resolve) => setTimeout(resolve, 2000 * 2 ** (attempt - 1)));
  }
}

// decompressSliceInBundle은 요청 범위 밖의 청크가 잘려도 성공한다.
function checkedBundleSize(bytes: Uint8Array, name: string): number {
  const invalid = () => new Error(`${name} 번들의 헤더 또는 청크 크기가 맞지 않다.`);
  if (bytes.length < 60) throw invalid();
  const header = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const size = decompressedBundleSize(bytes);
  const compressed = header.getInt32(4, true);
  const count = header.getInt32(36, true);
  const granularity = header.getInt32(40, true);
  const payload = 60 + 4 * count;
  if (size <= 0 || granularity <= 0 || count !== Math.ceil(size / granularity)
    || compressed <= 0 || payload + compressed !== bytes.length
    || header.getInt32(8, true) !== payload - 12
    || header.getBigUint64(20, true) !== BigInt(size)
    || header.getBigUint64(28, true) !== BigInt(compressed)) throw invalid();
  let total = 0;
  for (let i = 0; i < count; i++) {
    const chunk = header.getInt32(60 + 4 * i, true);
    if (chunk <= 0) throw invalid();
    total += chunk;
  }
  if (total !== compressed) throw invalid();
  return size;
}

function readSlice(bytes: Uint8Array, size: number, offset: number, out: Uint8Array): Uint8Array {
  const length = out.length;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const granularity = view.getInt32(40, true);
  const lastStart = size - granularity;
  const fullLast = size % granularity === 0 && offset + length > lastStart;
  if (!fullLast || offset < lastStart) decompressSliceInBundle(bytes, offset, out);
  if (fullLast) {
    // 16.0.1은 마지막 청크 길이를 size % granularity로 계산해 꽉 찬 청크를 건너뛴다.
    // 마지막 청크만 더 큰 단위의 단일 청크로 읽고 캐시와 해시에 쓰는 원본은 보존한다.
    const count = view.getInt32(36, true);
    const compressed = view.getInt32(60 + 4 * (count - 1), true);
    const tail = new Uint8Array(64 + compressed);
    const header = new DataView(tail.buffer);
    header.setInt32(0, granularity, true);
    header.setInt32(4, compressed, true);
    header.setInt32(8, 52, true);
    header.setInt32(20, granularity, true);
    header.setInt32(28, compressed, true);
    header.setInt32(36, 1, true);
    header.setInt32(40, granularity + 1, true);
    header.setInt32(60, compressed, true);
    tail.set(bytes.subarray(-compressed), 64);
    decompressSliceInBundle(tail, Math.max(0, offset - lastStart), out.subarray(Math.max(0, lastStart - offset)));
  }
  return out;
}

export function isGamePath(name: string): boolean {
  // 구분자 사이에 점이 0~2개뿐인 경우는 빈 이름, "." 또는 ".."이다.
  return !/[\\:\x00-\x1f?#%]|(?:^|\/)\.{0,2}(?:\/|$)/.test(name);
}

export function flatGamePath(name: string): string {
  return name.replaceAll("@", "%40").replaceAll("/", "@");
}

// Bundles2 파일 키는 소문자 UTF-8 경로의 MurmurHash64A다. 16.0.1은 키 계산을 따로 내보내지 않는다.
const encoder = new TextEncoder();
function fileKey(path: string): bigint {
  const bytes = encoder.encode(path.toLowerCase());
  const view = new DataView(bytes.buffer);
  const multiply = (n: bigint) => BigInt.asUintN(64, n * 0xc6a4a7935bd1e995n);
  const mix = (n: bigint) => n ^ (n >> 47n);
  let hash = 0x1337b33fn ^ multiply(BigInt(bytes.length));
  let pos = 0;
  for (; pos + 8 <= bytes.length; pos += 8) {
    const word = view.getBigUint64(pos, true);
    hash = multiply(hash ^ multiply(mix(multiply(word))));
  }
  if (pos < bytes.length) {
    let tail = 0n;
    for (let i = bytes.length - 1; i >= pos; i--) tail = (tail << 8n) | BigInt(bytes[i]);
    hash = multiply(hash ^ tail);
  }
  return mix(multiply(mix(hash)));
}

// readIndexBundle은 잘린 디렉터리 목록도 subarray로 잘라 반환한다.
function readCheckedIndex(bundle: Uint8Array, size: number, paths?: readonly string[]) {
  const invalid = () => new Error("번들 색인의 경로, 크기 또는 참조가 잘못됐다.");
  const readHeader = (length: number) =>
    new DataView(readSlice(bundle, size, 0, new Uint8Array(length)).buffer);
  // 두 게임의 번들 이름 목록은 4 MiB 안에 들어간다. 목록이 커지면 필요한 만큼 늘린다.
  let header = readHeader(Math.min(size, 4 * 1024 * 1024));
  function headerInt(offset: number) {
    if (offset + 4 > size) throw invalid();
    if (offset + 4 > header.byteLength) {
      header = readHeader(Math.min(size, Math.max(offset + 4, header.byteLength * 2)));
    }
    return header.getInt32(offset, true);
  }
  const count = headerInt(0);
  if (count <= 0 || count > size / 9) throw invalid();
  const names: string[] = [];
  const sizes: number[] = [];
  const decoder = new TextDecoder("utf-8", { fatal: true });
  let pos = 4;
  for (let i = 0; i < count; i++) {
    const n = headerInt(pos);
    pos += 4;
    if (n <= 0) throw invalid();
    const length = headerInt(pos + n);
    const name = decoder.decode(new Uint8Array(header.buffer, pos, n));
    pos += n + 4;
    if (length < 0 || !isGamePath(name)) throw invalid();
    names.push(name);
    sizes.push(length);
  }
  const files = headerInt(pos);
  pos += 4;
  const end = pos + 20 * files + 4;
  if (files <= 0 || end > size) throw invalid();
  const loaded = header.byteLength === size;
  const records = loaded ? new Uint8Array(header.buffer, pos, end - pos)
    : paths ? new Uint8Array(header.buffer) : new Uint8Array(end - pos);

  // 경로 목록도 끝까지 풀어 본다. 아직 쓰기 전인 파일 레코드 버퍼를 재사용한다.
  if (!loaded) {
    const scratch = records.length >= header.byteLength ? records : new Uint8Array(header.buffer);
    for (let start = end; start < size; start += scratch.length) {
      readSlice(bundle, size, start, scratch.subarray(0, size - start));
    }
  }

  // 표는 키의 하위 16비트가 맞는 후보만 대조한다. 시트 경로가 나중에 정해지는
  // 아이콘은 같은 하위 16비트끼리 연결해 두고 요청이 오면 전체 키를 대조한다.
  const first = new Int32Array(1 << 16).fill(-1);
  const next = new Int32Array(paths ? 0 : files);
  const matches = paths && new Map<bigint, FileInfo | null>(paths.map(path => [fileKey(path), null]));
  if (matches) {
    for (const key of matches.keys()) first[Number(key & 0xffffn)] = 0;
  }

  // 마지막 조각의 디렉터리 수 4바이트를 남긴다. 역순으로 검사해 중복 키는 첫 레코드를 쓴다.
  const view = new DataView(records.buffer, records.byteOffset, records.length);
  const capacity = Math.floor((records.length - 4) / 20);
  for (let stop = files; stop > 0; stop -= capacity) {
    const begin = Math.max(0, stop - capacity);
    const length = 20 * (stop - begin);
    if (!loaded) {
      readSlice(bundle, size, pos + 20 * begin, records.subarray(0, stop === files ? length + 4 : length));
    }
    if (stop === files) {
      const directories = view.getInt32(length, true);
      if (directories < 0 || end + directories * 20 > size) throw invalid();
    }
    for (let i = stop - begin - 1; i >= 0; i--) {
      const start = 20 * i;
      const id = view.getInt32(start + 8, true);
      const offset = view.getInt32(start + 12, true);
      const bytes = view.getInt32(start + 16, true);
      if (id < 0 || id >= count || offset < 0 || bytes < 0 || offset + bytes > sizes[id]) throw invalid();
      const bucket = view.getUint16(start, true);
      if (matches) {
        if (first[bucket] < 0) continue;
        const key = view.getBigUint64(start, true);
        if (matches.has(key)) matches.set(key, fileInfo(view, start, names, sizes));
      } else {
        next[i] = first[bucket];
        first[bucket] = i;
      }
    }
  }
  return matches ? selectedLookup(matches) : fileLookup(view, names, sizes, first, next);
}

type FileInfo = { bundle: { name: string; size: number }; offset: number; length: number };

function fileInfo(view: DataView, start: number, names: string[], sizes: number[]): FileInfo {
  const id = view.getInt32(start + 8, true);
  const bundle = { name: `${names[id]}.bundle.bin`, size: sizes[id] };
  return { bundle, offset: view.getInt32(start + 12, true), length: view.getInt32(start + 16, true) };
}

// 조회 함수가 readHeader와 스코프를 공유하면 압축 색인과 임시 버퍼까지 살아남는다.
function selectedLookup(matches: Map<bigint, FileInfo | null>) {
  return (path: string) => {
    const info = matches.get(fileKey(path));
    if (info === undefined) throw new Error(`요청 목록에 없는 파일: ${path}`);
    return info;
  };
}

function fileLookup(view: DataView, names: string[], sizes: number[], first: Int32Array, next: Int32Array) {
  return (path: string) => {
    const key = fileKey(path);
    for (let i = first[Number(key & 0xffffn)]; i >= 0; i = next[i]) {
      const start = 20 * i;
      if (view.getBigUint64(start, true) === key) {
        return fileInfo(view, start, names, sizes);
      }
    }
    return null;
  };
}

async function fetchBundle<T>(
  source: { cache: string; url: string }, name: string, decode: (bytes: Uint8Array, size: number) => T,
): Promise<T> {
  const cached = path.join(source.cache, flatGamePath(name));
  const decodeBundle = (bytes: Uint8Array) => decode(bytes, checkedBundleSize(bytes, name));
  const existing = await readFile(cached).catch((error: unknown) => {
    if (!isMissing(error)) throw error;
  });
  if (existing) {
    try {
      return decodeBundle(existing);
    } catch (error) {
      console.warn(`캐시를 다시 받는다: ${cached} (${String(error)})`);
    }
  }
  const url = `${source.url}/${name}`;
  console.log(`받는 중: ${url}`);
  const { bytes, result } = await fetchWithRetry(url, decodeBundle);
  await atomicWriteFile(cached, bytes);
  return result;
}

/** CLI가 단독 소유한 압축 색인은 해시 확인 뒤 반환한다. 조회에는 이미 풀어 둔 레코드만 쓴다. */
export function releaseIndex(indexBin: Uint8Array): void {
  const { buffer } = indexBin;
  if (buffer instanceof ArrayBuffer && buffer.byteLength === indexBin.byteLength
    && !isMarkedAsUntransferable(buffer) && "transfer" in buffer && typeof buffer.transfer === "function") {
    buffer.transfer(0);
  }
}

/** paths를 지정하면 색인 전체를 검증한 뒤 이 경로의 조회 결과만 남긴다. */
export async function openPatch(
  game: Game, patch: string, cacheRoot = CACHE_ROOT, paths?: readonly string[],
): Promise<{ indexBin: Uint8Array; readGameFile: ReadGameFile }> {
  checkPatch(game, patch);
  const source = {
    cache: path.join(cacheRoot, game === "poe1" ? "" : game, patch),
    url: `${CDN_HOST[game]}/${patch}/Bundles2`,
  };
  const { indexBin, lookup } = await fetchBundle(source, "_.index.bin", (indexBin, size) => {
    return { indexBin, lookup: readCheckedIndex(indexBin, size, paths) };
  });

  return {
    indexBin,
    async readGameFile(fullPath) {
      const info = lookup(fullPath);
      if (!info) return null;
      try {
        return await fetchBundle(source, info.bundle.name, (bundle, size) => {
          if (size !== info.bundle.size) throw new Error(`${info.bundle.name} 번들 크기가 색인과 다르다.`);
          return readSlice(bundle, size, info.offset, new Uint8Array(info.length));
        });
      } catch (error) {
        throw new Error(`패치 ${patch} ${fullPath}: ${error instanceof Error ? error.message : String(error)}`, { cause: error });
      }
    },
  };
}

export async function requireGameFile(patch: string, fullPath: string, readGameFile: ReadGameFile): Promise<Uint8Array> {
  const contents = await readGameFile(fullPath);
  if (!contents) throw new MissingGamePath(patch, fullPath);
  return contents;
}
