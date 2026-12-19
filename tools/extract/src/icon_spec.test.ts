import assert from "node:assert/strict";
import { test } from "node:test";
import { collectIconAssets, iconsForGame, parseIconSpec } from "./icon_spec.ts";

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
  const spec = parseIconSpec("[area_move]\nminimap = [1, 4]\n");
  const result = await collectIconAssets(patch, spec, readFiles({ [minimapPath]: sheet }));
  assert.deepEqual(result.manifest, {
    patch,
    icons: [{ kind: "area_move", sheet: "sheets/art@2dart@minimap@player.dds", x: 256, y: 64, width: 64, height: 64 }],
  });
  assert.deepEqual(result.sheets.get("sheets/art@2dart@minimap@player.dds"), sheet);
});

test("sprite layout preserves asymmetric x and y bounds and the source direction", async () => {
  const spec = parseIconSpec('[direction]\nsprite = "Common/SyntheticArrow"\npoints = 90\n');
  const result = await collectIconAssets(patch, spec, readFiles({
    [indexPath]: spriteIndex("Common/SyntheticArrow"),
    [sheetPath]: sheet,
  }));
  assert.deepEqual(result.manifest.icons, [{
    kind: "direction", sheet: "sheets/art@textures@interface@2d@synthetic.dds", x: 17, y: 53, width: 14, height: 20, points: 90,
  }]);
});

test("missing configured sprite fails extraction with its patch and index path", async () => {
  const spec = parseIconSpec('[portal]\nsprite = "InGame/SyntheticPortal"\n');
  await assert.rejects(
    collectIconAssets(patch, spec, readFiles({ [indexPath]: spriteIndex("InGame/AnotherSprite") })),
    { patch, path: `${indexPath}:InGame/SyntheticPortal` },
  );
});

test("missing sprite sheet fails extraction with its patch and game path", async () => {
  const spec = parseIconSpec('[portal]\nsprite = "InGame/SyntheticPortal"\n');
  await assert.rejects(
    collectIconAssets(patch, spec, readFiles({ [indexPath]: spriteIndex("InGame/SyntheticPortal") })),
    { patch, path: sheetPath },
  );
});

test("missing minimap sheet fails extraction with its patch and game path", async () => {
  const spec = parseIconSpec("[quest]\nminimap = [0, 5]\n");
  await assert.rejects(collectIconAssets(patch, spec, readFiles({})), { patch, path: minimapPath });
});

test("an icon marked for one game is extracted only for that game", () => {
  const spec = parseIconSpec('[travel_guild]\nsprite = "InGame/Guild"\n\n[travel_delve]\nsprite = "InGame/Delve"\ngame = "poe1"\n');
  assert.deepEqual(iconsForGame(spec, "poe1").map((icon) => icon.kind), ["travel_guild", "travel_delve"]);
  assert.deepEqual(iconsForGame(spec, "poe2").map((icon) => icon.kind), ["travel_guild"]);
});

test("an unknown game in icons.toml is rejected", () => {
  assert.throws(() => parseIconSpec('[travel_delve]\nsprite = "InGame/Delve"\ngame = "poe3"\n'), /icons.toml:3/);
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
  const spec = parseIconSpec(`[currency_chaos]\nfile = "${path}"\n`);
  const result = await collectIconAssets(patch, spec, readFiles({ [path]: bytes }));
  assert.deepEqual(result.manifest.icons, [{
    kind: "currency_chaos", sheet: "sheets/art@2ditems@currency@currencyrerollrare.dds", x: 0, y: 0, width: 78, height: 64,
  }]);
  assert.equal(result.sheets.get("sheets/art@2ditems@currency@currencyrerollrare.dds"), bytes);
});

test("a file source that is not a DDS image fails extraction", async () => {
  const path = "Art/2DItems/Currency/CurrencyRerollRare.dds";
  const spec = parseIconSpec(`[currency_chaos]\nfile = "${path}"\n`);
  await assert.rejects(collectIconAssets(patch, spec, readFiles({ [path]: Uint8Array.of(1, 2, 3) })), /DDS 파일이 아니다/);
});

test("a missing file source fails extraction with its patch and game path", async () => {
  const path = "Art/2DItems/Currency/CurrencyModValues.dds";
  const spec = parseIconSpec(`[currency_divine]\nfile = "${path}"\n`);
  await assert.rejects(collectIconAssets(patch, spec, readFiles({})), { patch, path });
});

test("a file source outside Art or without .dds is rejected", () => {
  assert.throws(() => parseIconSpec('[currency_chaos]\nfile = "../secret.dds"\n'), /icons.toml:2/);
  assert.throws(() => parseIconSpec('[currency_chaos]\nfile = "Art/2DItems/Currency/CurrencyRerollRare.png"\n'), /icons.toml:2/);
});
