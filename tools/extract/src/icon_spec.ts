import { parseSpriteIndex, type SpriteImage } from "pathofexile-dat/sprites.js";
import { MissingGamePath, requireGameFile, type ReadGameFile } from "./bundles.ts";
import type { Game } from "./config.ts";

const MINIMAP_PATH = "art/2dart/minimap/player.dds";
const MINIMAP_TILE_SIZE = 64;
const SPRITE_INDEX_PATH = "Art/UIImages1.txt";
const SPRITE_NAME_PREFIX = "Art/2DArt/UIImages/";

type IconSource = { minimap: [row: number, column: number] } | { sprite: string } | { file: string };
type IconSpec = { kind: string; source: IconSource; points?: number; game?: Game };
type SpecEntry = { source?: IconSource; points?: number; game?: Game };
type IconRect = { x: number; y: number; width: number; height: number };
type ManifestIcon = IconRect & { kind: string; sheet: string; points?: number };

// 이 설정에 쓰는 TOML 부분만 읽는다: 종류별 표, 배열/문자열 원본, 방향 각도, 한 게임 전용 표시.
export function parseIconSpec(text: string): IconSpec[] {
  const entries = new Map<string, SpecEntry>();
  let entry: SpecEntry | undefined;
  for (const [index, raw] of text.split("\n").entries()) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const heading = /^\[([a-z][a-z0-9_]*)\]\s*(?:#.*)?$/.exec(line);
    if (heading && !entries.has(heading[1])) {
      entry = {};
      entries.set(heading[1], entry);
      continue;
    }
    const minimap = /^minimap\s*=\s*\[\s*(\d+)\s*,\s*(\d+)\s*\]\s*(?:#.*)?$/.exec(line);
    const sprite = /^sprite\s*=\s*"([^"\\]+)"\s*(?:#.*)?$/.exec(line);
    const file = /^file\s*=\s*"(Art\/[A-Za-z0-9_/]+\.dds)"\s*(?:#.*)?$/.exec(line);
    const points = /^points\s*=\s*(\d+)\s*(?:#.*)?$/.exec(line);
    const game = /^game\s*=\s*"(poe1|poe2)"\s*(?:#.*)?$/.exec(line);
    if (entry && !entry.source && minimap) {
      const row = Number(minimap[1]);
      const column = Number(minimap[2]);
      if (Number.isSafeInteger(row * MINIMAP_TILE_SIZE) && Number.isSafeInteger(column * MINIMAP_TILE_SIZE)) {
        entry.source = { minimap: [row, column] };
        continue;
      }
    } else if (entry && !entry.source && sprite) {
      entry.source = { sprite: sprite[1] };
      continue;
    } else if (entry && !entry.source && file) {
      entry.source = { file: file[1] };
      continue;
    } else if (entry && entry.points === undefined && points && Number(points[1]) < 360) {
      entry.points = Number(points[1]);
      continue;
    } else if (entry && entry.game === undefined && game) {
      entry.game = game[1] as Game;
      continue;
    }
    throw new Error(`icons.toml:${index + 1}: 올바르지 않은 아이콘 설정이다.`);
  }
  if (!entries.size) throw new Error("icons.toml: 아이콘 설정이 없다.");
  return Array.from(entries, ([kind, { source, points, game }]) => {
    if (!source) throw new Error(`icons.toml: [${kind}]의 원본이 없다.`);
    if ((kind === "direction") !== (points !== undefined)) {
      throw new Error(`icons.toml: [${kind}]의 points는 방향 아이콘에만 필요하다.`);
    }
    return { kind, source, points, ...(game === undefined ? {} : { game }) };
  });
}

/** `game`에서 뽑을 아이콘: 게임 표시가 없는 것과 그 게임 전용인 것. */
export function iconsForGame(spec: IconSpec[], game: Game): IconSpec[] {
  return spec.filter((icon) => icon.game === undefined || icon.game === game);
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

export async function collectIconAssets(patch: string, spec: IconSpec[], readGameFile: ReadGameFile): Promise<{
  manifest: { patch: string; icons: ManifestIcon[] };
  sheets: Map<string, Uint8Array>;
}> {
  let sprites: SpriteImage[] | undefined;
  const sheets = new Map<string, Uint8Array>();
  const icons: ManifestIcon[] = [];
  for (const { kind, source, points } of spec) {
    let fullPath: string;
    let rect: IconRect;
    let bytes: Uint8Array | undefined;
    if ("minimap" in source) {
      const [row, column] = source.minimap;
      fullPath = MINIMAP_PATH;
      rect = { x: column * MINIMAP_TILE_SIZE, y: row * MINIMAP_TILE_SIZE, width: MINIMAP_TILE_SIZE, height: MINIMAP_TILE_SIZE };
    } else if ("file" in source) {
      fullPath = source.file;
      bytes = await requireGameFile(patch, fullPath, readGameFile);
      rect = { x: 0, y: 0, ...ddsSize(patch, fullPath, bytes) };
    } else {
      if (!sprites) {
        const bytes = await requireGameFile(patch, SPRITE_INDEX_PATH, readGameFile);
        try {
          sprites = parseSpriteIndex(bytes);
        } catch (error) {
          throw new Error(`패치 ${patch}: ${SPRITE_INDEX_PATH}에서 스프라이트 목록을 읽을 수 없다.`, { cause: error });
        }
      }
      const image = sprites.find((candidate) => candidate.name === SPRITE_NAME_PREFIX + source.sprite);
      if (!image) throw new MissingGamePath(patch, `${SPRITE_INDEX_PATH}:${source.sprite}`);
      fullPath = image.spritePath;
      // 16.0.1의 CLI crop은 +top+left다. 파서의 필드 이름과 반대로 top이 x다.
      rect = { x: image.top, y: image.left, width: image.width, height: image.height };
    }
    const sheet = `sheets/${fullPath.toLowerCase().replaceAll("/", "@")}`;
    if (!sheets.has(sheet)) sheets.set(sheet, bytes ?? await requireGameFile(patch, fullPath, readGameFile));
    icons.push({ kind, sheet, ...rect, ...(points === undefined ? {} : { points }) });
  }
  return { manifest: { patch, icons }, sheets };
}
