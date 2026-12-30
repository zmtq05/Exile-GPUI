import assert from "node:assert/strict";
import { test } from "node:test";
import { collectIconAssets, iconsForGame } from "./icon_spec.ts";
import type { Icon } from "./icons.ts";

const patch = "3.99.1";
const minimapPath = "art/2dart/minimap/player.dds";
const indexPath = "Art/UIImages1.txt";
const sheetPath = "Art/Textures/Interface/2D/Synthetic.dds";
const sheet = Uint8Array.of(1, 2, 3);
const readFiles = (files: Record<string, Uint8Array>) => async (name: string) => files[name] ?? null;
const spriteIndex = (name: string) => Buffer.from(
  `"Art/2DArt/UIImages/${name}" "${sheetPath}" 17 53 30 72\n`,
  "utf16le",
);

test("minimap row 1 and column 4 pick the 64 px tile at x=256, y=64", async () => {
  const spec = { area_move: { minimap: [1, 4] } } as const;
  const result = await collectIconAssets(patch, spec, readFiles({ [minimapPath]: sheet }));
  assert.deepEqual(result.manifest, {
    patch,
    icons: [{ kind: "area_move", sheet: "sheets/art@2dart@minimap@player.dds", x: 256, y: 64, width: 64, height: 64 }],
  });
  assert.deepEqual(result.sheets.get("sheets/art@2dart@minimap@player.dds"), sheet);
});

test("minimap coordinates off the 64 px grid fail extraction", async () => {
  for (const minimap of [[0, 5.5], [-1, 4]] as const) {
    await assert.rejects(collectIconAssets(patch, { quest: { minimap } }, readFiles({ [minimapPath]: sheet })), /quest.*minimap/);
  }
});

// @ts-expect-error 원본은 하나만 지정한다.
({ minimap: [0, 5], sprite: "InGame/Synthetic" }) satisfies Icon;

test("sprite layout preserves asymmetric x and y bounds and the source direction", async () => {
  const spec = { direction: { sprite: "Common/SyntheticArrow", points: 90 } };
  const result = await collectIconAssets(patch, spec, readFiles({
    [indexPath]: spriteIndex("Common/SyntheticArrow"),
    [sheetPath]: sheet,
  }));
  assert.deepEqual(result.manifest.icons, [{
    kind: "direction", sheet: "sheets/art@textures@interface@2d@synthetic.dds", x: 17, y: 53, width: 14, height: 20, points: 90,
  }]);
});

test("missing configured sprite fails extraction with its patch and index path", async () => {
  const spec = { portal: { sprite: "InGame/SyntheticPortal" } };
  await assert.rejects(
    collectIconAssets(patch, spec, readFiles({ [indexPath]: spriteIndex("InGame/AnotherSprite") })),
    { patch, path: `${indexPath}:InGame/SyntheticPortal` },
  );
});

test("missing sprite sheet fails extraction with its patch and game path", async () => {
  const spec = { portal: { sprite: "InGame/SyntheticPortal" } };
  await assert.rejects(
    collectIconAssets(patch, spec, readFiles({ [indexPath]: spriteIndex("InGame/SyntheticPortal") })),
    { patch, path: sheetPath },
  );
});

test("missing minimap sheet fails extraction with its patch and game path", async () => {
  const spec = { quest: { minimap: [0, 5] } } as const;
  await assert.rejects(collectIconAssets(patch, spec, readFiles({})), { patch, path: minimapPath });
});

test("an icon marked for one game is extracted only for that game", () => {
  const spec = { travel_guild: { sprite: "InGame/Guild" }, travel_delve: { sprite: "InGame/Delve", game: "poe1" } } as const;
  assert.deepEqual(Object.keys(iconsForGame(spec, "poe1")), ["travel_guild", "travel_delve"]);
  assert.deepEqual(Object.keys(iconsForGame(spec, "poe2")), ["travel_guild"]);
});

const ddsHeader = (width: number, height: number) => {
  const bytes = new Uint8Array(128);
  const view = new DataView(bytes.buffer);
  bytes.set(Buffer.from("DDS "));
  view.setUint32(12, height, true);
  view.setUint32(16, width, true);
  return bytes;
};

test("a file source uses the whole DDS image as its rect", async () => {
  const path = "Art/2DItems/Currency/CurrencyRerollRare.dds";
  const bytes = ddsHeader(78, 64);
  const spec = { currency_chaos: { file: path } } as const;
  const result = await collectIconAssets(patch, spec, readFiles({ [path]: bytes }));
  assert.deepEqual(result.manifest.icons, [{
    kind: "currency_chaos", sheet: "sheets/art@2ditems@currency@currencyrerollrare.dds", x: 0, y: 0, width: 78, height: 64,
  }]);
  assert.equal(result.sheets.get("sheets/art@2ditems@currency@currencyrerollrare.dds"), bytes);
});

test("a file source that is not a DDS image fails extraction", async () => {
  const path = "Art/2DItems/Currency/CurrencyRerollRare.dds";
  const spec = { currency_chaos: { file: path } } as const;
  await assert.rejects(collectIconAssets(patch, spec, readFiles({ [path]: Uint8Array.of(1, 2, 3) })), /DDS 파일이 아니다/);
});

test("a missing file source fails extraction with its patch and game path", async () => {
  const path = "Art/2DItems/Currency/CurrencyModValues.dds";
  const spec = { currency_divine: { file: path } } as const;
  await assert.rejects(collectIconAssets(patch, spec, readFiles({})), { patch, path });
});

test("a missing optional file source warns once and the rest is still extracted", async (t) => {
  const log = t.mock.method(console, "log", () => {});
  const path = "Art/2DItems/Currency/CurrencyRerollRare.dds";
  const spec = {
    item_oil: { file: "Art/2DItems/Currency/Oils/GoldenOil.dds", optional: true },
    currency_chaos: { file: path },
  } as const;
  const result = await collectIconAssets(patch, spec, readFiles({ [path]: ddsHeader(78, 64) }));
  assert.deepEqual(log.mock.calls.map((call) => call.arguments), [
    [`::warning::패치 ${patch}에 ${spec.item_oil.file}이(가) 없다. item_oil 그림 없이 만든다.`],
  ]);
  assert.deepEqual(result.manifest.icons.map((icon) => icon.kind), ["currency_chaos"]);
});

test("an optional file source that is not a DDS image still fails extraction", async () => {
  const path = "Art/2DItems/Currency/Oils/GoldenOil.dds";
  const spec = { item_oil: { file: path, optional: true } } as const;
  await assert.rejects(collectIconAssets(patch, spec, readFiles({ [path]: Uint8Array.of(1, 2, 3) })), /DDS 파일이 아니다/);
});

test("a crop of a file source picks that part and must fit the image", async () => {
  const path = "Art/2DItems/Gems/Fireball.dds";
  const spec = { item_gem: { file: path, crop: [156, 0, 78, 78] } } as const;
  const [icon] = (await collectIconAssets(patch, spec, readFiles({ [path]: ddsHeader(236, 80) }))).manifest.icons;
  assert.deepEqual([icon!.x, icon!.y, icon!.width, icon!.height], [156, 0, 78, 78]);
  await assert.rejects(collectIconAssets(patch, spec, readFiles({ [path]: ddsHeader(78, 78) })), /crop/);
});
