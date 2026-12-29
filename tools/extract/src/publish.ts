import { createHash, randomUUID } from "node:crypto";
import { mkdir, readdir, realpath, rm, rmdir, stat, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import path from "node:path";
import { atomicWriteFile, isMissing, ownerExited, renameWithRetry, warnCleanup } from "./atomic.ts";

const removeTreeOptions = { recursive: true, force: true, maxRetries: 5, retryDelay: 50 };

async function exists(file: string): Promise<boolean> {
  try {
    await stat(file);
    return true;
  } catch (error) {
    if (!isMissing(error)) throw error;
    return false;
  }
}

// Windows 명명된 파이프와 Linux 추상 소켓은 강제 종료 때도 OS가 해제한다.
async function lockDirectory(root: string, name: string): Promise<() => Promise<void>> {
  if (process.platform !== "win32" && process.platform !== "linux") {
    const prefix = `.${name}.lock-`;
    const mine = `${prefix}${process.pid}-${randomUUID()}`;
    const release = () => rm(path.join(root, mine), { force: true }).catch(warnCleanup);
    try {
      await claim(root, prefix, mine);
      return release;
    } catch (error) {
      await release();
      throw error;
    }
  }

  const target = path.join(await realpath(root), name);
  const key = createHash("sha256").update(target.toLowerCase()).digest("hex");
  const address = (process.platform === "win32" ? "//./pipe/" : "\0") + "exile-extract-" + key;
  const server = createServer((socket) => socket.destroy());
  await new Promise<void>((resolve, reject) => {
    server.once("error", (error: NodeJS.ErrnoException) => {
      reject(error.code === "EADDRINUSE" ? new Error(`다른 추출 작업이 진행 중입니다: ${target}`) : error);
    });
    server.listen(address, resolve);
  });
  return () => new Promise<void>((resolve) => server.close(() => resolve()));
}

// 각 실행은 자기 표식을 먼저 만들고 다른 실행이 없을 때만 게시한다.
// 동시에 진입하면 둘 다 중단할 수 있지만 다른 실행의 표식을 지우지 않는다.
async function claim(root: string, prefix: string, mine: string): Promise<void> {
  await writeFile(path.join(root, mine), "", { flag: "wx" });
  for (const name of await readdir(root)) {
    if (name === mine || !name.startsWith(prefix)) continue;
    const exited = ownerExited(name.slice(prefix.length));
    if (exited === undefined) continue;
    if (!exited) throw new Error(`다른 추출 작업이 진행 중입니다: ${name}`);
    await rm(path.join(root, name), { force: true });
  }
}

export async function publishDirectory(
  target: string,
  build: (directory: string) => Promise<void | { name: string; contents: string }>,
): Promise<void> {
  const root = path.dirname(target);
  const name = path.basename(target);
  const stage = path.join(root, `.${name}.stage`);
  const next = path.join(stage, "next");
  const previous = path.join(stage, "previous");
  const pending = path.join(stage, "metadata");

  // 메타데이터를 마지막에 옮긴다. 남아 있으면 새 표 설치도 되돌린다.
  async function recover(): Promise<void> {
    if (await exists(pending) && !await exists(next) && await exists(target)) {
      await renameWithRetry(target, next);
    }
    if (!await exists(target) && await exists(previous)) await renameWithRetry(previous, target);
    await rm(pending, { force: true });
    await rm(stage, removeTreeOptions);
  }

  await mkdir(root, { recursive: true });
  const release = await lockDirectory(root, name);
  try {
    if (name === "tables") await recoverLegacyTables(root, target);
    await recover();
    await mkdir(next, { recursive: true });
    try {
      const metadata = await build(next);
      if (metadata) await atomicWriteFile(pending, metadata.contents);
      if (await exists(target)) await renameWithRetry(target, previous);
      await renameWithRetry(next, target);
      if (metadata) await renameWithRetry(pending, path.join(root, metadata.name));
    } catch (error) {
      try {
        await recover();
      } catch (recoveryError) {
        throw new Error(`게시 실패: ${String(error)}. 복구 실패 (${stage}): ${String(recoveryError)}`, { cause: error });
      }
      throw error;
    }
    await rm(stage, removeTreeOptions).catch(warnCleanup);
  } finally {
    await release();
  }
}

async function recoverLegacyTables(root: string, target: string): Promise<void> {
  const names = await readdir(root);
  if (names.includes(".tables-publish")) await rmdir(path.join(root, ".tables-publish"));
  for (const name of names) {
    if (!/^\.tables-[a-zA-Z0-9]{6}-previous$/.test(name)) continue;
    const previous = path.join(root, name);
    const stage = previous.slice(0, -"-previous".length);
    if (await exists(path.join(stage, "extract-meta.json")) && await exists(target) && !await exists(path.join(stage, "tables"))) {
      await renameWithRetry(target, path.join(stage, "tables"));
    }
    if (!await exists(target)) await renameWithRetry(previous, target);
    else await rm(previous, removeTreeOptions);
  }
  for (const name of names) {
    if (!/^\.tables-[a-zA-Z0-9]{6}$/.test(name)) continue;
    const stage = path.join(root, name);
    const entries = await readdir(stage);
    if (entries.includes("extract-meta.json") && !entries.includes("tables")
      && !await exists(path.join(root, "extract-meta.json")) && await exists(target)) {
      await renameWithRetry(target, path.join(stage, "tables"));
    }
    if (entries.every((entry) => entry === "tables" || entry === "extract-meta.json")) {
      await rm(stage, removeTreeOptions);
    }
  }
}
