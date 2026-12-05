import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readFile, rename, rm, rmdir, writeFile } from "node:fs/promises";
import path from "node:path";

export function parseSchemaSource(source: string): { url: string; sha256: string } {
  const urls = [...source.matchAll(/^- 주소:[ \t]*(.*)$/gm)];
  const hashes = [...source.matchAll(/^- SHA-256:[ \t]*(.*)$/gm)];
  const url = urls[0]?.[1]?.trim();
  const hash = /^`([a-f0-9]{64})`$/i.exec(hashes[0]?.[1]?.trim() ?? "")?.[1];
  if (urls.length !== 1 || !url || !/^https?:\/\/\S+$/i.test(url) || !URL.canParse(url)) {
    throw new Error("SOURCE.md에 HTTP(S) 주소를 한 줄로 지정하세요.");
  }
  if (hashes.length !== 1 || !hash) {
    throw new Error("SOURCE.md에 64자리 16진수 SHA-256을 백틱으로 감싸 한 줄로 지정하세요.");
  }
  return { url, sha256: hash.toLowerCase() };
}

export function sha256(bytes: Uint8Array): string {
  return createHash("sha256").update(bytes).digest("hex");
}

export async function ensureSchema({ schemaPath, sourceMdPath, fetchImpl = fetch }: {
  schemaPath: string;
  sourceMdPath: string;
  fetchImpl?: typeof fetch;
}): Promise<{ bytes: Buffer; sha256: string }> {
  const source = parseSchemaSource(await readFile(sourceMdPath, "utf8"));
  const cached = await readFile(schemaPath).catch((error: NodeJS.ErrnoException) => {
    if (error.code !== "ENOENT") throw error;
    return undefined;
  });
  if (cached !== undefined) {
    const actual = sha256(cached);
    if (actual !== source.sha256) {
      throw new Error(`${schemaPath}의 SHA-256이 SOURCE.md와 일치하지 않습니다. 수동 수정 여부를 확인하세요. 기대값 ${source.sha256}, 실제값 ${actual}.`);
    }
    return { bytes: cached, sha256: actual };
  }

  const response = await fetchImpl(source.url);
  if (!response.ok) throw new Error(`스키마를 받지 못했습니다. ${source.url}의 응답은 HTTP ${response.status}입니다.`);
  const bytes = Buffer.from(await response.arrayBuffer());
  const actual = sha256(bytes);
  if (actual !== source.sha256) {
    throw new Error(`내려받은 스키마의 SHA-256이 SOURCE.md와 일치하지 않습니다. 업스트림 latest가 바뀌었다면 새 스키마를 확인한 뒤 SOURCE.md를 갱신하세요. 기대값 ${source.sha256}, 실제값 ${actual}.`);
  }

  const dir = path.dirname(schemaPath);
  await mkdir(dir, { recursive: true });
  const temporaryDir = await mkdtemp(path.join(dir, ".schema-"));
  const temporaryPath = path.join(temporaryDir, "schema");
  try {
    await writeFile(temporaryPath, bytes);
    await rename(temporaryPath, schemaPath);
  } finally {
    await rm(temporaryPath, { force: true });
    await rmdir(temporaryDir);
  }
  return { bytes, sha256: actual };
}
