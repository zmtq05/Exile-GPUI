import { createHash } from "node:crypto";
import { mkdir, readdir, readFile, rm, rmdir } from "node:fs/promises";
import path from "node:path";
import { atomicWriteFile, warnCleanup } from "./atomic.ts";

export function parseSchemaSource(source: string): { url: string; sha256: string } {
  const { url, sha256 } = JSON.parse(source) as { url?: unknown; sha256?: unknown };
  if (typeof url !== "string" || !/^https?:\/\/\S+$/i.test(url) || !URL.canParse(url)) {
    throw new Error("source.json의 url에 HTTP(S) 주소를 지정하세요.");
  }
  if (typeof sha256 !== "string" || !/^[a-f0-9]{64}$/.test(sha256)) {
    throw new Error("source.json의 sha256에 소문자 16진수 64자리를 지정하세요.");
  }
  return { url, sha256 };
}

export function sha256(bytes: Uint8Array): string {
  return createHash("sha256").update(bytes).digest("hex");
}

export async function ensureSchema({ schemaPath, sourcePath, fetchImpl = fetch }: {
  schemaPath: string;
  sourcePath: string;
  fetchImpl?: typeof fetch;
}): Promise<{ bytes: Buffer; sha256: string }> {
  const source = parseSchemaSource(await readFile(sourcePath, "utf8"));
  const cached = await readFile(schemaPath).catch((error: NodeJS.ErrnoException) => {
    if (error.code !== "ENOENT") throw error;
    return undefined;
  });
  if (cached !== undefined) {
    const actual = sha256(cached);
    if (actual !== source.sha256) {
      throw new Error(`${schemaPath}의 SHA-256이 source.json과 일치하지 않습니다. 수동 수정 여부를 확인하세요. 기대값 ${source.sha256}, 실제값 ${actual}.`);
    }
    return { bytes: cached, sha256: actual };
  }

  const response = await fetchImpl(source.url);
  if (!response.ok) throw new Error(`스키마를 받지 못했습니다. ${source.url}의 응답은 HTTP ${response.status}입니다.`);
  const bytes = Buffer.from(await response.arrayBuffer());
  const actual = sha256(bytes);
  if (actual !== source.sha256) {
    throw new Error(`내려받은 스키마의 SHA-256이 source.json과 일치하지 않습니다. 업스트림 latest가 바뀌었다면 새 스키마를 확인한 뒤 source.json을 갱신하세요. 기대값 ${source.sha256}, 실제값 ${actual}.`);
  }

  const dir = path.dirname(schemaPath);
  await mkdir(dir, { recursive: true });
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    if (!entry.isDirectory() || !/^\.schema-[a-zA-Z0-9]{6}$/.test(entry.name)) continue;
    const abandoned = path.join(dir, entry.name);
    await rm(path.join(abandoned, "schema"), { force: true }).catch(warnCleanup);
    await rmdir(abandoned).catch(warnCleanup);
  }
  await atomicWriteFile(schemaPath, bytes);
  return { bytes, sha256: actual };
}
