import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import { decompressSliceInBundle, decompressedBundleSize, getFileInfo, readIndexBundle } from "pathofexile-dat/bundles.js";
import type { Game } from "./config.ts";

export const EXTRACT_DIR = path.resolve(import.meta.dirname, "..");
export const REPO_ROOT = path.resolve(EXTRACT_DIR, "..", "..");
const CACHE_ROOT = path.join(EXTRACT_DIR, ".cache");
const CDN_HOST: Record<Game, string> = {
  poe1: "https://patch.poecdn.com",
  poe2: "https://patch-poe2.poecdn.com",
};

// PoE2 패치 번호의 기준. datapack-build(`config.rs`)도 같은 파일을 읽는다.
const POE2_BUILD_CONFIG = path.join(REPO_ROOT, "tools", "datapack", "build-poe2.toml");

/** build-poe2.toml 본문에서 최상위 `patch = "..."` 값을 꺼낸다. */
export function poe2ConfigPatch(toml: string): string {
  const topLevel = toml.split(/^[ \t]*\[/m, 1)[0];
  const match = /^patch\s*=\s*"([^"]+)"\s*(?:#[^\n]*)?$/m.exec(topLevel);
  if (!match) throw new Error(`${POE2_BUILD_CONFIG}에서 patch를 찾을 수 없다.`);
  return match[1];
}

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

export async function parsePatch(command: "tables" | "assets"): Promise<{ game: Game; patch: string }> {
  const usage = `사용법: npm run ${command} -- [--game <poe1|poe2>] --patch <패치> (PoE2 기본값: build-poe2.toml의 patch)
최신 패치 번호: cargo run -p datapack-build -- --game <poe1|poe2> latest-patch`;
  let values;
  try {
    ({ values } = parseArgs({ options: { game: { type: "string" }, patch: { type: "string" } }, strict: true }));
  } catch (error) {
    throw new Error(`${(error as Error).message}\n${usage}`);
  }
  const game = values.game ?? "poe1";
  if (game !== "poe1" && game !== "poe2") throw new Error(`지원하지 않는 게임: ${game}\n${usage}`);
  const patch = values.patch ?? (game === "poe2" ? poe2ConfigPatch(await readFile(POE2_BUILD_CONFIG, "utf8")) : undefined);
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
async function fetchWithRetry(url: string): Promise<Uint8Array> {
  for (let attempt = 1; ; attempt++) {
    let failure: string;
    try {
      const response = await fetch(url);
      if (response.ok) return new Uint8Array(await response.arrayBuffer());
      failure = `응답이 ${response.status}이다`;
      if (response.status !== 404 && response.status < 500) throw new Error(`${url} ${failure}.`);
    } catch (error) {
      if (!(error instanceof TypeError)) throw error;
      failure = `연결 실패: ${error.message}`;
    }
    if (attempt >= FETCH_ATTEMPTS) throw new Error(`${url} ${failure}. ${FETCH_ATTEMPTS}번 시도했다.`);
    console.log(`${url} ${failure}. 다시 받는다 (${attempt}/${FETCH_ATTEMPTS}).`);
    await new Promise((resolve) => setTimeout(resolve, 2000 * 2 ** (attempt - 1)));
  }
}

/** 같은 패치의 번들만 .cache 에 보관하고 읽는다. */
async function fetchBundle(game: Game, patch: string, name: string): Promise<Uint8Array> {
  const cache = game === "poe1" ? CACHE_ROOT : path.join(CACHE_ROOT, game);
  const cached = path.join(cache, patch, name.replaceAll("/", "@"));
  try {
    return await readFile(cached);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
  }
  const url = `${CDN_HOST[game]}/${patch}/Bundles2/${name}`;
  console.log(`받는 중: ${url}`);
  const bytes = await fetchWithRetry(url);
  await mkdir(path.dirname(cached), { recursive: true });
  await writeFile(cached, bytes);
  return bytes;
}

export async function openPatch(game: Game, patch: string): Promise<{ indexBin: Uint8Array; readGameFile: ReadGameFile }> {
  const indexBin = await fetchBundle(game, patch, "_.index.bin");
  const indexBundle = new Uint8Array(decompressedBundleSize(indexBin));
  decompressSliceInBundle(indexBin, 0, indexBundle);
  const { bundlesInfo, filesInfo } = readIndexBundle(indexBundle);

  return {
    indexBin,
    async readGameFile(fullPath) {
      const info = getFileInfo(fullPath, bundlesInfo, filesInfo);
      if (!info) return null;
      try {
        const bundle = await fetchBundle(game, patch, info.bundle);
        const contents = new Uint8Array(info.size);
        decompressSliceInBundle(bundle, info.offset, contents);
        return contents;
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
