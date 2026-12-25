import { parseSpriteIndex, type SpriteImage } from "pathofexile-dat/sprites.js";
import { MissingGamePath, requireGameFile, type ReadGameFile } from "./bundles.ts";
import type { Game } from "./config.ts";
import type { Icons } from "./icons.ts";

const MINIMAP_PATH = "art/2dart/minimap/player.dds";
const MINIMAP_TILE_SIZE = 64;
const SPRITE_INDEX_PATH = "Art/UIImages1.txt";
const SPRITE_NAME_PREFIX = "Art/2DArt/UIImages/";

type IconRect = { x: number; y: number; width: number; height: number };
type ManifestIcon = IconRect & { kind: string; sheet: string; points?: number };

/** `game`에서 뽑을 아이콘: 게임 표시가 없는 것과 그 게임 전용인 것. */
export function iconsForGame(icons: Icons, game: Game): Icons {
  return Object.fromEntries(Object.entries(icons).filter(([, icon]) => icon.game === undefined || icon.game === game));
}

/** DDS 머리의 첫 밉 크기. `file` 원본은 그림 파일 전체를 쓴다. */
function ddsSize(patch: string, path: string, bytes: Uint8Array): { width: number; height: number } {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (bytes.byteLength < 20 || view.getUint32(0, true) !== 0x20534444) {
    throw new Error(`패치 ${patch}: ${path}은(는) DDS 파일이 아니다.`);
  }
  const height = view.getUint32(12, true);
  const width = view.getUint32(16, true);
  if (!width || !height) throw new Error(`패치 ${patch}: ${path}의 DDS 크기가 0이다.`);
  return { width, height };
}

export async function collectIconAssets(patch: string, spec: Icons, readGameFile: ReadGameFile): Promise<{
  manifest: { patch: string; icons: ManifestIcon[] };
  sheets: Map<string, Uint8Array>;
}> {
  let sprites: SpriteImage[] | undefined;
  const sheets = new Map<string, Uint8Array>();
  const icons: ManifestIcon[] = [];
  for (const [kind, icon] of Object.entries(spec)) {
    let fullPath: string;
    let rect: IconRect;
    let bytes: Uint8Array | undefined;
    if (icon.minimap !== undefined) {
      const [row, column] = icon.minimap;
      if (![row, column].every((cell) => Number.isInteger(cell) && cell >= 0)) {
        throw new Error(`${kind}: minimap은 0 이상의 정수 [행, 열]이어야 한다.`);
      }
      fullPath = MINIMAP_PATH;
      rect = { x: column * MINIMAP_TILE_SIZE, y: row * MINIMAP_TILE_SIZE, width: MINIMAP_TILE_SIZE, height: MINIMAP_TILE_SIZE };
    } else if (icon.file !== undefined) {
      fullPath = icon.file;
      try {
        bytes = await requireGameFile(patch, fullPath, readGameFile);
      } catch (error) {
        if (!icon.optional || !(error instanceof MissingGamePath)) throw error;
        console.log(`::warning::${error.message} ${kind} 그림 없이 만든다.`);
        continue;
      }
      const size = ddsSize(patch, fullPath, bytes);
      const [index, count] = icon.column ?? [0, 1];
      const width = size.width / count;
      if (!Number.isInteger(width) || index < 0 || index >= count) {
        throw new Error(`패치 ${patch}: ${fullPath}의 폭 ${size.width}을(를) ${count}칸으로 나눠 ${index}번째를 쓸 수 없다.`);
      }
      rect = { x: index * width, y: 0, width, height: size.height };
    } else {
      if (!sprites) {
        const bytes = await requireGameFile(patch, SPRITE_INDEX_PATH, readGameFile);
        try {
          sprites = parseSpriteIndex(bytes);
        } catch (error) {
          throw new Error(`패치 ${patch}: ${SPRITE_INDEX_PATH}에서 스프라이트 목록을 읽을 수 없다.`, { cause: error });
        }
      }
      const image = sprites.find((candidate) => candidate.name === SPRITE_NAME_PREFIX + icon.sprite);
      if (!image) throw new MissingGamePath(patch, `${SPRITE_INDEX_PATH}:${icon.sprite}`);
      fullPath = image.spritePath;
      // 16.0.1의 CLI crop은 +top+left다. 파서의 필드 이름과 반대로 top이 x다.
      rect = { x: image.top, y: image.left, width: image.width, height: image.height };
    }
    const sheet = `sheets/${fullPath.toLowerCase().replaceAll("/", "@")}`;
    if (!sheets.has(sheet)) sheets.set(sheet, bytes ?? await requireGameFile(patch, fullPath, readGameFile));
    icons.push({ kind, sheet, ...rect, ...(icon.points === undefined ? {} : { points: icon.points }) });
  }
  return { manifest: { patch, icons }, sheets };
}
