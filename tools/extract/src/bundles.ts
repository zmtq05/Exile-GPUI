import { createHash, type Hash } from "node:crypto";
import { readSync } from "node:fs";
import { open, readFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import { isMarkedAsUntransferable } from "node:worker_threads";
import { decompressSliceInBundle, decompressedBundleSize } from "pathofexile-dat/bundles.js";
import { atomicWriteFile, isMissing } from "./atomic.ts";
import type { Game } from "./config.ts";

export const EXTRACT_DIR = path.resolve(import.meta.dirname, "..");
export const REPO_ROOT = path.resolve(EXTRACT_DIR, "..", "..");
const CACHE_ROOT = path.join(EXTRACT_DIR, ".cache");
const INDEX = "_.index.bin";
const CDN_HOST: Record<Game, string> = {
  poe1: "https://patch.poecdn.com",
  poe2: "https://patch-poe2.poecdn.com",
};

export function rawPatchDir(game: Game, patch: string): string {
  checkPatch(game, patch);
  const build = path.join(REPO_ROOT, "build");
  return path.join(game === "poe1" ? build : path.join(build, game), "raw", patch);
}

// 다음 원본으로 덮어써도 되는 버퍼만 넘긴다. 읽기가 실패해도 이전 내용은 보존되지 않는다.
export type ReadGameFile = (fullPath: string, reuse?: Uint8Array) => Promise<Uint8Array | null>;
type BundleInput = Uint8Array | { fd: number; length: number };
type Source = { cache: string; url: string };
type FileInfo = { bundle: { name: string; size: number }; offset: number; length: number };
type Lookup = (path: string) => FileInfo | null;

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
function checkedHeader(bytes: Uint8Array, name: string, length: number) {
  const invalid = () => new Error(`${name} 번들의 헤더 또는 청크 크기가 맞지 않다.`);
  if (bytes.length < 60) throw invalid();
  const header = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const size = decompressedBundleSize(bytes);
  const compressed = header.getInt32(4, true);
  const count = header.getInt32(36, true);
  const granularity = header.getInt32(40, true);
  const payload = 60 + 4 * count;
  if (size <= 0 || granularity <= 0 || count !== Math.ceil(size / granularity)
    || compressed <= 0 || payload + compressed !== length
    || header.getInt32(8, true) !== payload - 12
    || header.getBigUint64(20, true) !== BigInt(size)
    || header.getBigUint64(28, true) !== BigInt(compressed)) throw invalid();
  let total = 0;
  let max = 0;
  for (let i = 0; i < count; i++) {
    const chunk = header.getInt32(60 + 4 * i, true);
    if (chunk <= 0) throw invalid();
    total += chunk;
    max = Math.max(max, chunk);
  }
  if (total !== compressed) throw invalid();
  return { size, granularity, max };
}

function readSlice(bytes: Uint8Array, size: number, offset: number, out: Uint8Array): Uint8Array {
  const length = out.length;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const granularity = view.getInt32(40, true);
  const lastStart = size - granularity;
  const fullLast = size % granularity === 0 && offset + length > lastStart;
  if (!fullLast || offset < lastStart) decompressSliceInBundle(bytes, offset, out);
  if (fullLast) {
    const count = view.getInt32(36, true);
    const compressed = view.getInt32(60 + 4 * (count - 1), true);
    const tail = new Uint8Array(64 + compressed);
    tail.set(bytes.subarray(-compressed), 64);
    decodeChunk(tail, granularity, Math.max(0, offset - lastStart), out.subarray(Math.max(0, lastStart - offset)));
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

// 16.0.1은 마지막 청크 길이를 size % granularity로 계산한다.
// 한 청크를 독립적으로 풀 때는 원본 길이보다 1 큰 단위를 쓴다.
function decodeChunk(frame: Uint8Array, size: number, offset: number, out: Uint8Array): void {
  const header = new DataView(frame.buffer, frame.byteOffset, 64);
  const compressed = frame.length - 64;
  header.setInt32(0, size, true);
  header.setInt32(4, compressed, true);
  header.setInt32(8, 52, true);
  header.setInt32(20, size, true);
  header.setInt32(28, compressed, true);
  header.setInt32(36, 1, true);
  header.setInt32(40, size + 1, true);
  header.setInt32(60, compressed, true);
  decompressSliceInBundle(frame, offset, out);
}

function bundleReader(input: BundleInput, name: string, hash?: Hash) {
  const { length } = input;
  const invalid = () => new Error(`${name} 번들의 헤더 또는 청크 크기가 맞지 않다.`);
  let cursor = 0;
  function take(out: Uint8Array) {
    if (out.length > length - cursor) throw invalid();
    if ("fd" in input) {
      for (let pos = 0; pos < out.length;) {
        const n = readSync(input.fd, out, pos, out.length - pos, cursor + pos);
        if (!n) throw invalid();
        pos += n;
      }
    } else {
      out.set(input.subarray(cursor, cursor + out.length));
    }
    cursor += out.length;
    hash?.update(out);
  }

  const prefix = new Uint8Array(60);
  take(prefix);
  const view = new DataView(prefix.buffer);
  const count = view.getInt32(36, true);
  if (count <= 0 || 60 + 4 * count > length) throw invalid();
  const header = new Uint8Array(60 + 4 * count);
  header.set(prefix);
  take(header.subarray(60));
  const { size, granularity, max } = checkedHeader(header, name, length);
  const chunks = new DataView(header.buffer, 60);
  const frame = new Uint8Array(64 + max);
  let next = 0;

  // 파일은 요청 범위 앞의 압축 길이만 더한다. 원본 해시가 필요한 색인은 순서대로 전부 읽는다.
  function decode(index: number, offset: number, out: Uint8Array) {
    if (index < next || index >= count || (hash && index !== next)) throw invalid();
    while (next < index) cursor += chunks.getInt32(4 * next++, true);
    const block = frame.subarray(0, 64 + chunks.getInt32(4 * next++, true));
    take(block.subarray(64));
    decodeChunk(block, Math.min(size - index * granularity, granularity), offset, out);
  }

  return { size, count, granularity, decode };
}

function fileBuffer(info: FileInfo, size: number, reuse?: Uint8Array): Uint8Array {
  if (size !== info.bundle.size) throw new Error(`${info.bundle.name} 번들 크기가 색인과 다르다.`);
  return reuse && reuse.length >= info.length ? reuse.subarray(0, info.length) : new Uint8Array(info.length);
}

function readRange(input: BundleInput, info: FileInfo, reuse?: Uint8Array): Uint8Array {
  const { size, granularity, decode } = bundleReader(input, info.bundle.name);
  const result = fileBuffer(info, size, reuse);
  for (let start = 0; start < info.length;) {
    const offset = info.offset + start;
    const within = offset % granularity;
    const chunk = result.subarray(start, start + granularity - within);
    decode(Math.floor(offset / granularity), within, chunk);
    start += chunk.length;
  }
  return result;
}

// 색인 헤더, 파일 레코드, 디렉터리 목록 순으로 읽는다. 해시에는 압축된 원본만 넣는다.
function readIndex(input: BundleInput, paths?: readonly string[]) {
  const hash = paths ? createHash("sha256") : undefined;
  const { size, count, granularity, decode } = bundleReader(input, INDEX, hash);
  const decoded = new Uint8Array(Math.min(size, granularity));
  let next = 0;
  let chunk = decoded.subarray(0, 0);
  function advance() {
    chunk = decoded.subarray(0, Math.min(size - next * granularity, granularity));
    decode(next++, 0, chunk);
  }

  function read(out: Uint8Array) {
    for (let i = 0; i < out.length;) {
      if (!chunk.length) advance();
      const n = Math.min(chunk.length, out.length - i);
      out.set(chunk.subarray(0, n), i);
      chunk = chunk.subarray(n);
      i += n;
    }
  }
  const lookup = parseIndex(read, size, paths);
  // 디렉터리 목록도 해시와 압축 무결성 검사에 포함한다.
  while (next < count) advance();
  return { lookup, indexSha: hash?.digest("hex") };
}

function parseIndex(read: (out: Uint8Array) => void, size: number, paths?: readonly string[]): Lookup {
  const invalid = () => new Error("번들 색인의 경로, 크기 또는 참조가 잘못됐다.");
  let header = new DataView(new ArrayBuffer(Math.min(size, 4 * 1024 * 1024)));
  read(new Uint8Array(header.buffer));
  function headerInt(offset: number) {
    if (offset + 4 > size) throw invalid();
    if (offset + 4 > header.byteLength) {
      const larger = new Uint8Array(Math.min(size, Math.max(offset + 4, header.byteLength * 2)));
      larger.set(new Uint8Array(header.buffer));
      read(larger.subarray(header.byteLength));
      header = new DataView(larger.buffer);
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
  // 경로를 미리 아는 표는 헤더 버퍼를 재사용한다. 시트는 나중에 경로를 알 수 있다.
  const records = paths ? new Uint8Array(header.buffer) : new Uint8Array(end - pos);
  const view = new DataView(records.buffer);
  const capacity = Math.floor((records.length - 4) / 20);
  const first = new Int32Array(1 << 16).fill(-1);
  const next = new Int32Array(paths ? 0 : files);
  const matches = paths && new Map<bigint, FileInfo | null>(paths.map(path => [fileKey(path), null]));
  if (matches) {
    for (const key of matches.keys()) first[Number(key & 0xffffn)] = 0;
  }

  for (let begin = 0; begin < files; begin += capacity) {
    const stop = Math.min(files, begin + capacity);
    const length = (stop - begin) * 20;
    const needed = length + (stop === files ? 4 : 0);
    // 헤더를 읽을 때 이미 가져온 앞부분을 옮겨서 첫 레코드를 채운다.
    const saved = begin === 0 ? Math.min(header.byteLength - pos, needed) : 0;
    if (saved) records.set(new Uint8Array(header.buffer, pos, saved));
    read(records.subarray(saved, needed));
    if (stop === files) {
      const directories = view.getInt32(length, true);
      if (directories < 0 || end + directories * 20 > size) throw invalid();
    }
    // 중복 키는 첫 레코드가 우선이다. 전체 보관 시에는 역순으로 체인을 만든다.
    for (let i = 0; i < stop - begin; i++) {
      const index = matches ? i : files - i - 1;
      const start = 20 * index;
      const id = view.getInt32(start + 8, true);
      const offset = view.getInt32(start + 12, true);
      const bytes = view.getInt32(start + 16, true);
      if (id < 0 || id >= count || offset < 0 || bytes < 0 || offset + bytes > sizes[id]) throw invalid();
      const bucket = view.getUint16(start, true);
      if (matches) {
        if (first[bucket] < 0) continue;
        const key = view.getBigUint64(start, true);
        if (matches.get(key) === null) matches.set(key, fileInfo(view, start, names, sizes));
      } else {
        next[index] = first[bucket];
        first[bucket] = index;
      }
    }
  }
  return matches ? selectedLookup(matches) : fileLookup(view, names, sizes, first, next);
}

function fileInfo(view: DataView, start: number, names: string[], sizes: number[]): FileInfo {
  const id = view.getInt32(start + 8, true);
  const bundle = { name: `${names[id]}.bundle.bin`, size: sizes[id] };
  return { bundle, offset: view.getInt32(start + 12, true), length: view.getInt32(start + 16, true) };
}

// 조회 함수가 read와 스코프를 공유하면 압축 색인과 임시 버퍼까지 살아남는다.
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

async function downloadBundle<T>(source: Source, name: string, decode: (bytes: Uint8Array) => T) {
  const url = `${source.url}/${name}`;
  console.log(`받는 중: ${url}`);
  const bundle = await fetchWithRetry(url, decode);
  await atomicWriteFile(path.join(source.cache, flatGamePath(name)), bundle.bytes);
  return bundle;
}

async function fetchBundle<T>(source: Source, name: string, decode: (bytes: Uint8Array) => T) {
  const cached = path.join(source.cache, flatGamePath(name));
  const existing = await readFile(cached).catch((error: unknown) => {
    if (!isMissing(error)) throw error;
  });
  if (existing) {
    try {
      return { bytes: existing, result: decode(existing) };
    } catch (error) {
      console.warn(`캐시를 다시 받는다: ${cached} (${String(error)})`);
    }
  }
  return downloadBundle(source, name, decode);
}

/** 캐시 저장과 원본 해시 확인이 끝난 단독 소유 버퍼만 반환한다. */
export function releaseIndex(indexBin: Uint8Array): void {
  const { buffer } = indexBin;
  if (buffer instanceof ArrayBuffer && buffer.byteLength === indexBin.byteLength
    && !isMarkedAsUntransferable(buffer) && "transfer" in buffer && typeof buffer.transfer === "function") {
    buffer.transfer(0);
  }
}

function patchSource(game: Game, patch: string, cacheRoot: string): Source {
  checkPatch(game, patch);
  return {
    cache: path.join(cacheRoot, game === "poe1" ? "" : game, patch),
    url: `${CDN_HOST[game]}/${patch}/Bundles2`,
  };
}

function gameFileReader(source: Source, patch: string, lookup: Lookup): ReadGameFile {
  return async (fullPath, reuse) => {
    const info = lookup(fullPath);
    if (!info) return null;
    try {
      // 큰 번들의 일부만 필요할 때는 해당 청크만 읽는다. 절반 이상이면 한꺼번에 읽는다.
      if (info.length * 2 < info.bundle.size) return await loadBundle(source, info.bundle.name, input => readRange(input, info, reuse));
      const { result } = await fetchBundle(source, info.bundle.name, bundle => {
        const { size } = checkedHeader(bundle, info.bundle.name, bundle.length);
        return readSlice(bundle, size, info.offset, fileBuffer(info, size, reuse));
      });
      return result;
    } catch (error) {
      throw new Error(`패치 ${patch} ${fullPath}: ${error instanceof Error ? error.message : String(error)}`, { cause: error });
    }
  };
}

/** 압축 원본이 필요한 호출자에게는 캐시와 같은 바이트를 돌려준다. */
export async function openPatch(game: Game, patch: string, cacheRoot = CACHE_ROOT, paths?: readonly string[]) {
  const source = patchSource(game, patch, cacheRoot);
  const { bytes, result } = await fetchBundle(source, INDEX, bytes => readIndex(bytes, paths));
  return { indexBin: bytes, readGameFile: gameFileReader(source, patch, result.lookup) };
}

async function loadBundle<T>(source: Source, name: string, decode: (input: BundleInput) => T) {
  const cached = path.join(source.cache, flatGamePath(name));
  const file = await open(cached, "r").catch((error: unknown) => {
    if (!isMissing(error)) throw error;
  });
  if (file) {
    try {
      const stat = await file.stat();
      if (!stat.isFile()) throw new Error(`일반 파일이 아닌 번들 캐시: ${cached}`);
      try {
        return decode({ fd: file.fd, length: stat.size });
      } catch (error) {
        if (error instanceof Error && "syscall" in error) throw error;
        console.warn(`캐시를 다시 받는다: ${cached} (${String(error)})`);
      }
    } finally {
      await file.close();
    }
  }
  const { bytes, result } = await downloadBundle(source, name, decode);
  if (name === INDEX) releaseIndex(bytes);
  return result;
}

/** 표는 압축 원본의 해시만 남기고, 아이콘은 실행 중에 정해지는 시트 경로를 조회한다. */
export async function openExtraction(game: Game, patch: string, paths?: readonly string[], cacheRoot = CACHE_ROOT) {
  const source = patchSource(game, patch, cacheRoot);
  const { indexSha, lookup } = await loadBundle(source, INDEX, input => readIndex(input, paths));
  return { readGameFile: gameFileReader(source, patch, lookup), indexSha };
}

export async function requireGameFile(patch: string, fullPath: string, readGameFile: ReadGameFile): Promise<Uint8Array> {
  const contents = await readGameFile(fullPath);
  if (!contents) throw new MissingGamePath(patch, fullPath);
  return contents;
}
