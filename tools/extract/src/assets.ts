// 사용: npm run assets -- [--game <poe1|poe2>] --patch <패치>
import { atomicWriteFile } from "./atomic.ts";
import { publishDirectory } from "./publish.ts";
import path from "node:path";
import { openPatch, parsePatch, rawPatchDir, releaseIndex, reportExtractionError } from "./bundles.ts";
import { collectIconAssets, iconsForGame } from "./icon_spec.ts";
import { ICONS } from "./icons.ts";

async function main(): Promise<void> {
  const { game, patch } = parsePatch("assets");
  const spec = iconsForGame(ICONS, game);
  const iconsDir = path.join(rawPatchDir(game, patch), "icons");
  let summary = "";
  await publishDirectory(iconsDir, async (staging) => {
    const { indexBin, readGameFile } = await openPatch(game, patch);
    releaseIndex(indexBin);
    const { manifest, sheets } = await collectIconAssets(patch, spec, readGameFile);
    for (const [sheet, bytes] of sheets) await atomicWriteFile(path.join(staging, sheet), bytes);
    await atomicWriteFile(path.join(staging, "manifest.json"), JSON.stringify(manifest, null, 2));
    summary = `패치 ${patch}: 아이콘 ${manifest.icons.length}개, 원본 시트 ${sheets.size}개 추출.`;
  });
  console.log(summary);
}

await main().catch(reportExtractionError);
