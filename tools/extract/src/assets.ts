// 사용: npm run assets -- [--game <poe1|poe2>] --patch <패치>
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { REPO_ROOT, openPatch, parsePatch, rawPatchDir, reportExtractionError } from "./bundles.ts";
import { collectIconAssets, iconsForGame, parseIconSpec } from "./icon_spec.ts";

const SPEC_PATH = path.join(REPO_ROOT, "tools", "datapack", "icons.toml");

async function main(): Promise<void> {
  const { game, patch } = await parsePatch("assets");
  const spec = iconsForGame(parseIconSpec(await readFile(SPEC_PATH, "utf8")), game);
  const { readGameFile } = await openPatch(game, patch);
  const { manifest, sheets } = await collectIconAssets(patch, spec, readGameFile);
  const iconsDir = path.join(rawPatchDir(game, patch), "icons");
  await rm(iconsDir, { recursive: true, force: true });
  await mkdir(path.join(iconsDir, "sheets"), { recursive: true });
  for (const [sheet, bytes] of sheets) await writeFile(path.join(iconsDir, sheet), bytes);
  await writeFile(path.join(iconsDir, "manifest.json"), JSON.stringify(manifest, null, 2));
  console.log(`패치 ${patch}: 아이콘 ${manifest.icons.length}개, 원본 시트 ${sheets.size}개 추출.`);
}

await main().catch(reportExtractionError);
