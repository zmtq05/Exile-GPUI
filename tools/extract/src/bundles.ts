import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import { decompressSliceInBundle, decompressedBundleSize, getFileInfo, readIndexBundle, toCdnUrl } from "pathofexile-dat/bundles.js";

export const EXTRACT_DIR = path.resolve(import.meta.dirname, "..");
export const REPO_ROOT = path.resolve(EXTRACT_DIR, "..", "..");
const CACHE_ROOT = path.join(EXTRACT_DIR, ".cache");
// poe-tool-dev가 관리하는 PoE1 최신 패치 번호. GGG 공식 자료는 아니다.
const LATEST_PATCH_URL = "https://raw.githubusercontent.com/poe-tool-dev/latest-patch-version/main/latest.txt";

export type ReadGameFile = (fullPath: string) => Promise<Uint8Array | null>;

export class MissingGamePath extends Error {
  constructor(readonly patch: string, readonly path: string) {
    super(`패치 ${patch}에 ${path}이(가) 없다.`);
  }
}

export async function parsePatch(command: "tables" | "assets"): Promise<string> {
  let patch: string;
  try {
    patch = parseArgs({ options: { patch: { type: "string" } }, strict: true }).values.patch ?? "latest";
  } catch (error) {
    throw new Error(`${(error as Error).message}\n사용법: npm run ${command} [-- --patch <패치|latest>]`);
  }
  if (patch === "latest") {
    const response = await fetch(LATEST_PATCH_URL);
    if (!response.ok) throw new Error(`${LATEST_PATCH_URL} 응답이 ${response.status}이다.`);
    patch = (await response.text()).trim();
    console.log(`최신 패치: ${patch}`);
  }
  // 경로와 URL에 그대로 쓰므로 3.x 패치 번호 모양만 받는다.
  if (!/^3(\.\d+)+$/.test(patch)) throw new Error(`패치 번호 모양이 맞지 않는다: ${patch} (예: 3.29.3.4)`);
  return patch;
}

export function reportExtractionError(error: unknown): void {
  console.error(`오류: ${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
}

/** 같은 패치의 번들만 .cache 에 보관하고 읽는다. */
async function fetchBundle(patch: string, name: string): Promise<Uint8Array> {
  const cached = path.join(CACHE_ROOT, patch, name.replaceAll("/", "@"));
  try {
    return await readFile(cached);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
  }
  const url = toCdnUrl(patch, name);
  console.log(`받는 중: ${url}`);
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url} 응답이 ${response.status}이다.`);
  const bytes = new Uint8Array(await response.arrayBuffer());
  await mkdir(path.dirname(cached), { recursive: true });
  await writeFile(cached, bytes);
  return bytes;
}

export async function openPatch(patch: string): Promise<{ indexBin: Uint8Array; readGameFile: ReadGameFile }> {
  const indexBin = await fetchBundle(patch, "_.index.bin");
  const indexBundle = new Uint8Array(decompressedBundleSize(indexBin));
  decompressSliceInBundle(indexBin, 0, indexBundle);
  const { bundlesInfo, filesInfo } = readIndexBundle(indexBundle);

  return {
    indexBin,
    async readGameFile(fullPath) {
      const info = getFileInfo(fullPath, bundlesInfo, filesInfo);
      if (!info) return null;
      try {
        const bundle = await fetchBundle(patch, info.bundle);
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
