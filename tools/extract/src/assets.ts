// 사용: npm run assets [-- --patch <패치|latest>]
// 표와 같은 PoE1 패치의 원본 시트와 글꼴을 build/raw/<patch>/에 쓴다.
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { REPO_ROOT, openPatch, parsePatch, reportExtractionError, requireGameFile } from "./bundles.ts";
import { collectIconAssets, parseIconSpec } from "./icon_spec.ts";

const FONT_FILE = "spoqahansansneo-regular-poe.ttf";
const FONT_PATH = `art/2dart/fonts/${FONT_FILE}`;
const SPEC_PATH = path.join(REPO_ROOT, "tools", "datapack", "icons.toml");

async function main(): Promise<void> {
  const patch = await parsePatch("assets");
  const spec = parseIconSpec(await readFile(SPEC_PATH, "utf8"));
  const { readGameFile } = await openPatch(patch);
  const { manifest, sheets } = await collectIconAssets(patch, spec, readGameFile);
  const font = await requireGameFile(patch, FONT_PATH, readGameFile);

  const outRoot = path.join(REPO_ROOT, "build", "raw", patch);
  const iconsDir = path.join(outRoot, "icons");
  const fontsDir = path.join(outRoot, "fonts");
  await rm(iconsDir, { recursive: true, force: true });
  await mkdir(path.join(iconsDir, "sheets"), { recursive: true });
  await mkdir(fontsDir, { recursive: true });
  for (const [sheet, bytes] of sheets) await writeFile(path.join(iconsDir, sheet), bytes);
  await writeFile(path.join(fontsDir, FONT_FILE), font);
  await writeFile(path.join(iconsDir, "manifest.json"), JSON.stringify(manifest, null, 2));
  console.log(`패치 ${patch}: 아이콘 ${manifest.icons.length}개, 원본 시트 ${sheets.size}개, 글꼴 ${FONT_FILE} 추출.`);
}

await main().catch(reportExtractionError);
