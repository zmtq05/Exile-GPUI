import assert from "node:assert/strict";
import { test } from "node:test";
import { collectIconAssets, iconsForGame } from "./icon_spec.ts";
import { ICONS, type Icon } from "./icons.ts";

const patch = "3.99.1";
const minimapPath = "art/2dart/minimap/player.dds";
const indexPath = "Art/UIImages1.txt";
const sheetPath = "Art/Textures/Interface/2D/Synthetic.dds";
function dds(width: number, height: number, bc7 = false): Uint8Array {
  const payload = bc7 ? Math.ceil(width / 4) * Math.ceil(height / 4) * 16 : width * height * 4;
  const bytes = new Uint8Array((bc7 ? 148 : 128) + payload);
  const view = new DataView(bytes.buffer);
  bytes.set(Buffer.from("DDS "));
  view.setUint32(4, 124, true);
  view.setUint32(12, height, true);
  view.setUint32(16, width, true);
  view.setUint32(76, 32, true);
  if (bc7) {
    view.setUint32(80, 4, true);
    bytes.set(Buffer.from("DX10"), 84);
    view.setUint32(128, 98, true);
    view.setUint32(132, 3, true);
    view.setUint32(140, 1, true);
  } else {
    view.setUint32(80, 0x41, true);
    view.setUint32(88, 32, true);
    [0xff, 0xff00, 0xff0000, 0xff000000].forEach((mask, i) => view.setUint32(92 + i * 4, mask, true));
  }
  return bytes;
}
const sheet = dds(320, 128, true);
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

test("a file source uses the whole DDS image as its rect", async () => {
  const path = "Art/2DItems/Currency/CurrencyRerollRare.dds";
  const bytes = dds(78, 64);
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
  const result = await collectIconAssets(patch, spec, readFiles({ [path]: dds(78, 64) }));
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
  const [icon] = (await collectIconAssets(patch, spec, readFiles({ [path]: dds(236, 80) }))).manifest.icons;
  assert.deepEqual([icon!.x, icon!.y, icon!.width, icon!.height], [156, 0, 78, 78]);
  await assert.rejects(collectIconAssets(patch, spec, readFiles({ [path]: dds(78, 78) })), /crop/);
});

test("crops have nonnegative integral coordinates and positive integral extents", async () => {
  const file = "Art/Item.dds";
  for (const crop of [[-1, 1, 1, 1], [0, 0, -1, 2], [0, 1, 1, 0], [0, 0.5, 1, 1], [0, 0, NaN, 1]] as const) {
    await assert.rejects(collectIconAssets(patch, { item: { file, crop } }, readFiles({ [file]: sheet })), /item.*crop/);
  }
  await assert.rejects(collectIconAssets(patch, { quest: { minimap: [2, 0] } }, readFiles({ [minimapPath]: sheet })), /quest.*crop/);
});

test("truncated headers and first mips fail for files, minimaps and sprite sheets", async () => {
  const file = "Art/Item.dds";
  const rgba = dds(5, 7);
  const bc7 = dds(5, 7, true);
  for (const bytes of [rgba.subarray(0, 20), rgba.subarray(0, -1), bc7.subarray(0, 144), bc7.subarray(0, -1), dds(0, 1)]) {
    await assert.rejects(collectIconAssets(patch, { item: { file, optional: true } }, readFiles({ [file]: bytes })), /DDS/);
  }
  const files = readFiles({ [minimapPath]: sheet.subarray(0, -1), [indexPath]: spriteIndex("A"), [sheetPath]: sheet.subarray(0, -1) });
  await assert.rejects(collectIconAssets(patch, { quest: { minimap: [0, 0] } }, files), /DDS/);
  await assert.rejects(collectIconAssets(patch, { portal: { sprite: "A" } }, files), /DDS/);
});

test("all three DXGI variants of RGBA and BC7 use the same mip sizes as the Rust builder", async () => {
  const file = "Art/Sheet.dds";
  for (const format of [27, 28, 29, 97, 98, 99]) {
    const bytes = new Uint8Array(148 + (format >= 97 ? 64 : 5 * 7 * 4));
    bytes.set(dds(5, 7, true));
    new DataView(bytes.buffer).setUint32(128, format, true);
    const run = (data: Uint8Array) => collectIconAssets(patch, { quest: { file } }, readFiles({ [file]: data }));
    const result = await run(bytes);
    assert.equal(result.manifest.icons[0].width, 5);
    await assert.rejects(run(bytes.subarray(0, -1)), /DDS/);
  }
});

test("mismatched pixel formats and non-texture layouts fail before the manifest is published", async () => {
  const file = "Art/Sheet.dds";
  for (const [bc7, fields] of [
    [true, [[76, 0], [80, 0], [128, 87], [132, 4], [136, 4], [140, 2], [144, 7]]],
    [false, [[76, 12], [80, 0], [88, 24], [92, 0xff0000], [112, 0x200], [112, 0x200000]]],
  ] as const) {
    for (const [offset, value] of fields) {
      const bytes = dds(4, 4, bc7);
      new DataView(bytes.buffer).setUint32(offset, value, true);
      await assert.rejects(collectIconAssets(patch, { quest: { file, optional: true } },
        readFiles({ [file]: bytes })), /3\.99\.1.*Sheet\.dds.*DDS/, `offset ${offset}`);
    }
  }
});

test("all icon sources sharing a sheet read it once and keep their own rectangles", async () => {
  const spec = {
    first: { file: sheetPath, crop: [0, 0, 1, 1] },
    second: { file: sheetPath },
    third: { sprite: "A" },
    fourth: { sprite: "B" },
  } as const;
  const reads: string[] = [];
  const { manifest, sheets } = await collectIconAssets(patch, spec, async name => {
    reads.push(name);
    return name === indexPath ? Buffer.concat([spriteIndex("A"), spriteIndex("B")]) : sheet;
  });
  assert.deepEqual(reads, [sheetPath, indexPath]);
  assert.equal(sheets.size, 1);
  assert.deepEqual(manifest.icons.map(icon => icon.width), [1, 320, 14, 14]);
});

test("a requested sprite cannot be silently redirected by a conflicting duplicate", async () => {
  const line = spriteIndex("A").toString("utf16le");
  const collect = (second: string) => collectIconAssets(patch, { item: { sprite: "A", optional: true } },
    readFiles({ [indexPath]: Buffer.from(line + second, "utf16le"), [sheetPath]: sheet }));
  assert.equal((await collect(line)).manifest.icons.length, 1);
  for (const second of [line.replace("17", "18"), line.replace("30", "31"), line.replace(sheetPath, "other.dds")]) {
    await assert.rejects(collect(second), /UIImages1\.txt.*UIImages\/A/);
  }
});

test("broken sprite rows, partial UTF-16 and unsafe sheet paths fail even for optional icons", async () => {
  const spec = { portal: { sprite: "A", optional: true } };
  const line = spriteIndex("A").toString("utf16le");
  const invalid = [
    Buffer.alloc(0), Buffer.from("\ufeff", "utf16le"), spriteIndex("A").subarray(0, -1), Buffer.from("broken", "utf16le"),
    ...["-1", "NaN", "31", "32", "0.5"].map(x => Buffer.from(line.replace("17", x), "utf16le")),
    ...["..\\a.dds", "Art/../a.dds", "/a.dds"].map(name => Buffer.from(line.replace(sheetPath, name), "utf16le")),
  ];
  for (const bytes of invalid) {
    await assert.rejects(collectIconAssets(patch, spec, async name => name === indexPath ? bytes : sheet), /3\.99\.1/);
  }
});

test("a sprite name can straddle 256 KiB, followed by a final row without a newline", async t => {
  const filler = spriteIndex("Unused").toString("utf16le").replace("\n", "\r\n");
  const split = 256 * 1024 / 2;
  const padding = split - 1 - "\ufeff".length - '"Art/2DArt/UIImages/'.length;
  const prefix = "\ufeff" + filler.repeat(Math.floor(padding / filler.length));
  const name = "x".repeat(padding % filler.length) + "🗺한글";
  const text = prefix + spriteIndex(name).toString("utf16le").replace("\n", "\r\n")
    + spriteIndex("Last").toString("utf16le").trimEnd();
  assert.equal(text.codePointAt(split - 1), "🗺".codePointAt(0));
  const bytes = Buffer.from(text, "utf16le");
  const files = readFiles({ [indexPath]: bytes, [sheetPath]: sheet });
  const decode = t.mock.method(TextDecoder.prototype, "decode");
  const { manifest, sheets } = await collectIconAssets(patch, { first: { sprite: name }, last: { sprite: "Last" } }, files);
  assert.deepEqual(manifest.icons.map(icon => icon.kind), ["first", "last"]);
  assert.equal(sheets.size, 1);
  assert.ok(decode.mock.calls.length > 1);
  for (const tail of [Buffer.of(0x41), Buffer.of(0, 0xd8)]) {
    const bad = readFiles({ [indexPath]: Buffer.concat([bytes, tail]), [sheetPath]: sheet });
    await assert.rejects(collectIconAssets(patch, { first: { sprite: name } }, bad), /UIImages1\.txt/);
  }
});

test("a missing or nondecimal coordinate is rejected even after a complete requested row", async () => {
  for (const field of ["\t", "0x11", "17e0", "17."]) {
    const broken = spriteIndex("B").toString("utf16le").replace(" 17 ", ` ${field} `);
    const bytes = Buffer.concat([spriteIndex("A"), Buffer.from(broken, "utf16le")]);
    const files = readFiles({ [indexPath]: bytes, [sheetPath]: sheet });
    for (const sprite of ["A", "B"]) {
      await assert.rejects(collectIconAssets(patch, { item: { sprite, optional: true } }, files), /UIImages1\.txt.*2행/);
    }
  }
});

test("optional sources skip only missing game files", async (t) => {
  const log = t.mock.method(console, "log", () => {});
  const spec = { optionalSprite: { sprite: "missing", optional: true }, optionalTile: { minimap: [0, 0], optional: true } } as const;
  const result = await collectIconAssets(patch, spec, readFiles({ [indexPath]: spriteIndex("A") }));
  assert.deepEqual(result.manifest.icons, []);
  assert.equal(result.sheets.size, 0);
  await assert.rejects(collectIconAssets(patch, spec, async () => { throw new Error("offline"); }), /offline/);
  assert.deepEqual(log.mock.calls.map((call) => call.arguments), [
    [`::warning::패치 ${patch}에 ${indexPath}:${spec.optionalSprite.sprite}이(가) 없다. optionalSprite 그림 없이 만든다.`],
    [`::warning::패치 ${patch}에 ${minimapPath}이(가) 없다. optionalTile 그림 없이 만든다.`],
  ]);
});

test("only direction has a bearing, expressed as an integer below 360 degrees", async () => {
  const file = "Art/Item.dds";
  const files = readFiles({ [file]: sheet });
  for (const points of [-1, 1.5, 360, NaN, undefined]) {
    await assert.rejects(collectIconAssets(patch, { direction: { file, points } }, files), /direction/);
  }
  await assert.rejects(collectIconAssets(patch, { quest: { file, points: 30 } }, files), /quest/);
  const { manifest } = await collectIconAssets(patch, { direction: { file, points: 0 } }, files);
  assert.equal(manifest.icons[0].points, 0);
});

for (const game of ["poe1", "poe2"] as const) {
  test(`${game} configured icons resolve against a shared synthetic atlas`, async () => {
    const spec = iconsForGame(ICONS, game);
    const atlas = dds(1024, 1024, true);
    const index = Buffer.concat(Object.values(spec).flatMap(icon => icon.sprite ? [spriteIndex(icon.sprite)] : []));
    const paths = new Set<string>();
    const { manifest, sheets } = await collectIconAssets(patch, spec, async name => {
      assert.ok(!paths.has(name), name);
      paths.add(name);
      return name === indexPath ? index : atlas;
    });
    assert.deepEqual(manifest.icons.map(icon => icon.kind), Object.keys(spec));
    assert.equal(manifest.icons.some(icon => icon.kind === "rune_fire"), game === "poe2");
    assert.equal(manifest.icons.some(icon => icon.kind === "travel_delve"), game === "poe1");
    assert.equal(paths.size, sheets.size + 1);
    for (const icon of manifest.icons) assert.equal(sheets.get(icon.sheet), atlas);
  });
}
