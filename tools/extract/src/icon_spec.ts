import { parseSpriteIndex, type SpriteImage } from "pathofexile-dat/sprites.js";
import { flatGamePath, isGamePath, MissingGamePath, requireGameFile, type ReadGameFile } from "./bundles.ts";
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
  if (bytes.byteLength < 128 || view.getUint32(0, true) !== 0x20534444 || view.getUint32(4, true) !== 124) {
    throw new Error(`패치 ${patch}: ${path}은(는) DDS 파일이 아니다.`);
  }
  const height = view.getUint32(12, true);
  const width = view.getUint32(16, true);
  if (!width || !height) throw new Error(`패치 ${patch}: ${path}의 DDS 크기가 0이다.`);
  // datapack-build의 open_sheet는 BC7(4×4 블록당 16바이트)과 RGBA만 읽는다.
  const dx10 = view.getUint32(84, true) === 0x30315844;
  const header = dx10 ? 148 : 128;
  const format = dx10 && bytes.length >= header ? view.getUint32(128, true) : null;
  const mipBytes = format === 98 || format === 99
    ? Math.ceil(width / 4) * Math.ceil(height / 4) * 16
    : width * height * 4;
  if (bytes.length - header < mipBytes) throw new Error(`패치 ${patch}: ${path}의 DDS 첫 밉 데이터가 잘렸다.`);
  return { width, height };
}

export async function collectIconAssets(patch: string, spec: Icons, readGameFile: ReadGameFile): Promise<{
  manifest: { patch: string; icons: ManifestIcon[] };
  sheets: Map<string, Uint8Array>;
}> {
  let sprites: Map<string, SpriteImage> | undefined;
  const sheets = new Map<string, Uint8Array>();
  const icons: ManifestIcon[] = [];
  async function collect(kind: string, icon: Icons[string]): Promise<ManifestIcon> {
    const { points } = icon;
    const validBearing = points === undefined
      ? kind !== "direction"
      : kind === "direction" && Number.isInteger(points) && points >= 0 && points < 360;
    if (!validBearing) {
      throw new Error(`${kind}: 잘못된 원본 방향`);
    }
    let fullPath: string;
    let rect: IconRect | undefined;
    if (icon.minimap !== undefined) {
      const [row, column] = icon.minimap;
      if (![row, column].every((cell) => Number.isInteger(cell) && cell >= 0)) {
        throw new Error(`${kind}: minimap은 0 이상의 정수 [행, 열]이어야 한다.`);
      }
      fullPath = MINIMAP_PATH;
      rect = { x: column * MINIMAP_TILE_SIZE, y: row * MINIMAP_TILE_SIZE, width: MINIMAP_TILE_SIZE, height: MINIMAP_TILE_SIZE };
    } else if (icon.file !== undefined) {
      fullPath = icon.file;
      if (icon.crop) {
        const [x, y, width, height] = icon.crop;
        rect = { x, y, width, height };
      }
    } else {
      if (!sprites) {
        const bytes = await requireGameFile(patch, SPRITE_INDEX_PATH, readGameFile);
        try {
          const text = new TextDecoder("utf-16le", { fatal: true }).decode(bytes);
          const wanted = new Set(Object.values(spec).flatMap(item => item.sprite ? [SPRITE_NAME_PREFIX + item.sprite] : []));
          sprites = new Map();
          for (const image of parseSpriteIndex(text)) {
            if (wanted.delete(image.name)) sprites.set(image.name, image);
          }
        } catch (error) {
          throw new Error(`패치 ${patch}: ${SPRITE_INDEX_PATH}에서 스프라이트 목록을 읽을 수 없다.`, { cause: error });
        }
      }
      const image = sprites.get(SPRITE_NAME_PREFIX + icon.sprite);
      if (!image) throw new MissingGamePath(patch, `${SPRITE_INDEX_PATH}:${icon.sprite}`);
      fullPath = image.spritePath;
      // 16.0.1의 CLI crop은 +top+left다. 파서의 필드 이름과 반대로 top이 x다.
      rect = { x: image.top, y: image.left, width: image.width, height: image.height };
    }
    if (!isGamePath(fullPath)) throw new Error(`패치 ${patch}: ${kind}의 시트 경로가 잘못됐다: ${fullPath}`);
    const sheet = `sheets/${flatGamePath(fullPath.toLowerCase())}`;
    const bytes = sheets.get(sheet) ?? await requireGameFile(patch, fullPath, readGameFile);
    const size = ddsSize(patch, fullPath, bytes);
    const { x, y, width, height } = rect ?? { x: 0, y: 0, ...size };
    if (![x, y, width, height].every(Number.isInteger) || x < 0 || y < 0 || width <= 0 || height <= 0
      || x + width > size.width || y + height > size.height) {
      throw new Error(`패치 ${patch}: ${fullPath} (${size.width}×${size.height})에서 ${kind}의 crop이 잘못됐다.`);
    }
    sheets.set(sheet, bytes);
    return { kind, sheet, x, y, width, height, ...(points === undefined ? {} : { points }) };
  }

  for (const [kind, icon] of Object.entries(spec)) {
    try {
      icons.push(await collect(kind, icon));
    } catch (error) {
      if (!icon.optional || !(error instanceof MissingGamePath)) throw error;
      console.log(`::warning::${error.message} ${kind} 그림 없이 만든다.`);
    }
  }
  return { manifest: { patch, icons }, sheets };
}
