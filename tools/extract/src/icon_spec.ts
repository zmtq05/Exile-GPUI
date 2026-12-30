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
  // datapack-build의 open_sheet와 dds 0.2가 지원하는 단일 RGBA·BC7 텍스처만 쓴다.
  const invalid = () => new Error(`패치 ${patch}: ${path}의 DDS 형식이나 텍스처 구성이 잘못됐다.`);
  if (view.getUint32(76, true) !== 32) throw invalid();
  const flags = view.getUint32(80, true);
  const dx10 = (flags & 4) !== 0 && view.getUint32(84, true) === 0x30315844;
  const header = dx10 ? 148 : 128;
  let bc7 = false;
  if (dx10) {
    if (bytes.length < header) throw invalid();
    const format = view.getUint32(128, true);
    const dimension = view.getUint32(132, true);
    const cube = (view.getUint32(136, true) & 4) !== 0;
    const layers = view.getUint32(140, true);
    const alpha = view.getUint32(144, true) & 7;
    if (cube || layers !== 1 || alpha > 4 || !(dimension === 3 || (dimension === 2 && height === 1))) throw invalid();
    // 각 형식은 TYPELESS, UNORM, UNORM_SRGB 세 가지 DXGI 번호를 쓴다.
    bc7 = format >= 97 && format <= 99;
    if (!bc7 && !(format >= 27 && format <= 29)) throw invalid();
  } else {
    const rgba = [0xff, 0xff00, 0xff0000, 0xff000000];
    const cubeOrVolume = (view.getUint32(112, true) & 0x200200) !== 0;
    if (cubeOrVolume || flags !== 0x41 || view.getUint32(88, true) !== 32
      || rgba.some((mask, i) => view.getUint32(92 + i * 4, true) !== mask)) throw invalid();
  }
  const mipBytes = bc7
    ? Math.ceil(width / 4) * Math.ceil(height / 4) * 16
    : width * height * 4;
  if (bytes.length - header < mipBytes) throw new Error(`패치 ${patch}: ${path}의 DDS 첫 밉 데이터가 잘렸다.`);
  return { width, height };
}

// 16.0.1은 목록 전체를 객체로 만든다. UTF-16 줄 경계로 나누고 요청한 스프라이트만 변환한다.
function* requestedSprites(bytes: Uint8Array, wanted: ReadonlySet<string>) {
  const decoder = new TextDecoder("utf-16le", { fatal: true });
  const row = /"([^"\r\n]+)" "[^"\r\n]+" \d+ \d+ \d+ \d+(?:\r?\n|$)/y;
  let line = 1;
  for (let start = 0; start < bytes.length;) {
    let end = start + 256 * 1024;
    while (end < bytes.length && (bytes[end - 2] !== 10 || bytes[end - 1] !== 0)) end += 2;
    const text = decoder.decode(bytes.subarray(start, end), { stream: end < bytes.length });
    row.lastIndex = 0;
    while (row.lastIndex < text.length) {
      const match = row.exec(text);
      if (!match) throw new Error(line + "행의 스프라이트 형식이 잘못됐다.");
      if (wanted.has(match[1])) yield* parseSpriteIndex(match[0]);
      line++;
    }
    start = end;
  }
  if (line === 1) throw new Error("빈 스프라이트 목록");
}

async function readSpriteIndex(patch: string, spec: Icons, readGameFile: ReadGameFile) {
  const bytes = await requireGameFile(patch, SPRITE_INDEX_PATH, readGameFile);
  const wanted = new Set(Object.values(spec).flatMap(item => item.sprite ? [SPRITE_NAME_PREFIX + item.sprite] : []));
  const sprites = new Map<string, SpriteImage>();
  try {
    for (const image of requestedSprites(bytes, wanted)) {
      const old = sprites.get(image.name);
      if (old && (old.spritePath !== image.spritePath || old.top !== image.top || old.left !== image.left
        || old.width !== image.width || old.height !== image.height)) {
        throw new Error(`스프라이트 ${image.name}의 시트나 좌표가 서로 다르다.`);
      }
      sprites.set(image.name, image);
    }
  } catch (error) {
    throw new Error(`패치 ${patch}: ${SPRITE_INDEX_PATH}에서 스프라이트 목록을 읽을 수 없다. ${String(error)}`, { cause: error });
  }
  return sprites;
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
      sprites ??= await readSpriteIndex(patch, spec, readGameFile);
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
