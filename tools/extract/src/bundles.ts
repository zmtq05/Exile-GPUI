import { readFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import { decompressSliceInBundle, decompressedBundleSize, getFileInfo, readIndexBundle } from "pathofexile-dat/bundles.js";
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
  const build = path.join(REPO_ROOT, "build");
  return path.join(game === "poe1" ? build : path.join(build, game), "raw", patch);
}

export type ReadGameFile = (fullPath: string) => Promise<Uint8Array | null>;

export class MissingGamePath extends Error {
  constructor(readonly patch: string, readonly path: string) {
    super(`패치 ${patch}에 ${path}이(가) 없다.`);
  }
}

export function parsePatch(command: "tables" | "assets"): { game: Game; patch: string } {
  const usage = `사용법: npm run ${command} -- [--game <poe1|poe2>] --patch <패치>
최신 패치 번호: cargo run -p datapack-build -- --game <poe1|poe2> latest-patch`;
  let values;
  try {
    ({ values } = parseArgs({ options: { game: { type: "string" }, patch: { type: "string" } }, strict: true }));
  } catch (error) {
    throw new Error(`${(error as Error).message}\n${usage}`);
  }
  const game = values.game ?? "poe1";
  if (game !== "poe1" && game !== "poe2") throw new Error(`지원하지 않는 게임: ${game}\n${usage}`);
  const { patch } = values;
  if (!patch) throw new Error(`패치 번호를 --patch로 지정하세요.
${usage}`);
  // 패치 번호를 경로와 URL에 그대로 쓴다.
  if (!(game === "poe1" ? /^3(\.\d+)+$/ : /^(?:0|[1-9]\d*)(\.\d+)+$/).test(patch)) {
    throw new Error(`패치 번호 모양이 맞지 않는다: ${game} ${patch}`);
  }
  return { game, patch };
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
      if (response.ok) {
        const bytes = new Uint8Array(await response.arrayBuffer());
        try {
          return { bytes, result: decode(bytes) };
        } catch (error) {
          failure = `번들 검증 실패: ${String(error)}`;
        }
      } else {
        failure = `응답이 ${response.status}이다`;
        if (response.status !== 404 && response.status < 500) throw new Error(`${url} ${failure}.`);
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
    || compressed <= 0 || payload + compressed !== bytes.length) throw invalid();
  let total = 0;
  for (let i = 0; i < count; i++) {
    const chunk = header.getInt32(60 + 4 * i, true);
    if (chunk <= 0) throw invalid();
    total += chunk;
  }
  if (total !== compressed) throw invalid();
  return size;
}

async function fetchBundle<T>(
  source: { cache: string; url: string }, name: string, decode: (bytes: Uint8Array, size: number) => T,
): Promise<T> {
  const cached = path.join(source.cache, name.replaceAll("/", "@"));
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

export async function openPatch(
  game: Game, patch: string, cacheRoot = CACHE_ROOT,
): Promise<{ indexBin: Uint8Array; readGameFile: ReadGameFile }> {
  const source = {
    cache: path.join(cacheRoot, game === "poe1" ? "" : game, patch),
    url: `${CDN_HOST[game]}/${patch}/Bundles2`,
  };
  const { indexBin, bundlesInfo, filesInfo } = await fetchBundle(source, "_.index.bin", (indexBin, size) => {
    const indexBundle = new Uint8Array(size);
    decompressSliceInBundle(indexBin, 0, indexBundle);
    return { indexBin, ...readIndexBundle(indexBundle) };
  });

  return {
    indexBin,
    async readGameFile(fullPath) {
      const info = getFileInfo(fullPath, bundlesInfo, filesInfo);
      if (!info) return null;
      try {
        return await fetchBundle(source, info.bundle, (bundle, size) => {
          if (info.offset < 0 || info.size < 0 || info.offset + info.size > size) {
            throw new Error(`${info.bundle} 번들의 파일 범위가 잘못됐다.`);
          }
          const contents = new Uint8Array(info.size);
          decompressSliceInBundle(bundle, info.offset, contents);
          return contents;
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
