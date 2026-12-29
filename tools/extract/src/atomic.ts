import { randomUUID } from "node:crypto";
import fs, { mkdir, open, readdir, rm } from "node:fs/promises";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";

export async function renameWithRetry(from: string, to: string): Promise<void> {
  for (let retries = 0; ; retries++) {
    try {
      return await fs.rename(from, to);
    } catch (error) {
      if (process.platform !== "win32" || retries >= 5 || !(error instanceof Error) || !("code" in error)
        || (error.code !== "EPERM" && error.code !== "EACCES" && error.code !== "EBUSY")) throw error;
      await delay(20 * (retries + 1));
    }
  }
}

export function isMissing(error: unknown): boolean {
  return error instanceof Error && "code" in error && error.code === "ENOENT";
}

export function ownerExited(suffix: string): boolean | undefined {
  const match = /^([1-9]\d*)-[\da-f]{8}-[\da-f]{4}-4[\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}$/.exec(suffix);
  if (!match) return undefined;
  const pid = Number(match[1]);
  if (pid > 0x7fffffff) return undefined;
  try {
    process.kill(pid, 0);
    return false;
  } catch (error) {
    return error instanceof Error && "code" in error && error.code === "ESRCH";
  }
}

export function warnCleanup(error: unknown): void {
  console.warn(`추출 임시 경로 정리 실패: ${String(error)}`);
}

export async function atomicWriteFile(target: string, data: string | Uint8Array | AsyncIterable<Uint8Array>): Promise<void> {
  const dir = path.dirname(target);
  await mkdir(dir, { recursive: true });
  const prefix = `.${path.basename(target)}.tmp-`;
  for (const name of await readdir(dir)) {
    if (!name.startsWith(prefix)) continue;
    if (ownerExited(name.slice(prefix.length))) await rm(path.join(dir, name), { force: true }).catch(warnCleanup);
  }

  const temp = path.join(dir, `${prefix}${process.pid}-${randomUUID()}`);
  const file = await open(temp, "wx");
  try {
    try {
      await file.writeFile(data);
      await file.sync();
    } finally {
      await file.close();
    }
    await renameWithRetry(temp, target);
  } catch (error) {
    await rm(temp, { force: true }).catch(warnCleanup);
    throw error;
  }
}
