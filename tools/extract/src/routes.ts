// 사용: npm run routes
// vendor/exile-leveling 의 경로 해석기로 10개 막을 조건 조합 16개마다 해석하고,
// 원문 줄 번호 기준으로 병합해 build/routes/act-N.json 을 쓴다.
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { getRouteFiles, initializeRouteState, parseRoute } from "../vendor/exile-leveling/common/src/route-processing/index.ts";
import { lineConditions, mergeCombos, stripWaypointSource, type Line } from "./route_lines.ts";

const COMMIT = "b7b2dd0ed62ae25cf55c74085fa64a1f4d7cf4ba";
const ACTS = 10;
const EXTRACT_DIR = path.resolve(import.meta.dirname, "..");
const REPO_ROOT = path.resolve(EXTRACT_DIR, "..", "..");
const ROUTE_DIR = path.join(EXTRACT_DIR, "vendor", "exile-leveling", "common", "data", "routes");
const OUT_DIR = path.join(REPO_ROOT, "build", "routes");
const UNSUPPORTED = new Set(["reward_quest", "reward_vendor", "copy"]);

const BANDITS = ["BANDIT_KILL", "BANDIT_ALIRA", "BANDIT_KRAITYN", "BANDIT_OAK"];

function combos(): Set<string>[] {
  const result: Set<string>[] = [];
  for (const league of [false, true]) {
    for (const library of [false, true]) {
      for (const bandit of BANDITS) {
        const defs = new Set<string>([bandit]);
        if (league) defs.add("LEAGUE_START");
        if (library) defs.add("LIBRARY");
        result.push(defs);
      }
    }
  }
  return result;
}

function checkSupported(parts: unknown[], act: number, line: number): void {
  for (const p of parts) {
    if (typeof p === "object" && p !== null && "type" in p && typeof p.type === "string" && UNSUPPORTED.has(p.type)) {
      throw new Error(`act ${act} line ${line}: unsupported fragment ${p.type}`);
    }
  }
}

async function main(): Promise<void> {
  const sources: string[] = [];
  for (let act = 1; act <= ACTS; act++) {
    const text = await readFile(path.join(ROUTE_DIR, `act-${act}.txt`), "utf8");
    if (!/^#section\b/.test(text)) throw new Error(`act ${act}: first line is not #section`);
    sources.push(text);
  }
  const files = getRouteFiles(sources);
  if (files.length !== ACTS) throw new Error(`expected ${ACTS} sections, got ${files.length}`);

  const conds = sources.map((s) => lineConditions(s));
  const stepLines = sources.map((s) => {
    const out: number[] = [];
    s.split(/\r\n|\r|\n/g).forEach((raw, i) => {
      const t = raw.trimStart();
      if (t === "" || (t.startsWith("#") && !t.startsWith("#sub"))) return;
      out.push(i + 1);
    });
    return out;
  });

  const perAct: Line[][][] = Array.from({ length: ACTS }, () => []);
  for (const defs of combos()) {
    const state = initializeRouteState();
    state.preprocessorDefinitions = defs;
    const route = parseRoute(files, state);
    route.sections.forEach((section, i) => {
      const act = i + 1;
      const lines: Line[] = [];
      // 줄 번호는 1부터(편집기에 보이는 번호). 해석기의 sourceLine은 0부터다.
      for (const step of section.steps) {
        if (step.type !== "fragment_step") throw new Error(`act ${act}: unexpected ${step.type}`);
        checkSupported(step.parts, act, step.sourceLine + 1);
        lines.push({ line: step.sourceLine + 1, kind: "step", cond: null, parts: stripWaypointSource(step.parts), area_after: step.areaAfter });
        for (const sub of step.subSteps) {
          checkSupported(sub.parts, act, sub.sourceLine + 1);
          lines.push({ line: sub.sourceLine + 1, kind: "sub", cond: null, parts: stripWaypointSource(sub.parts), area_after: sub.areaAfter });
        }
      }
      perAct[i].push(lines);
    });
  }

  await mkdir(OUT_DIR, { recursive: true });
  let steps = 0;
  let subs = 0;
  for (let i = 0; i < ACTS; i++) {
    const act = i + 1;
    const merged = mergeCombos(act, perAct[i], conds[i], stepLines[i]);
    const s = merged.filter((l) => l.kind === "step").length;
    const u = merged.length - s;
    steps += s;
    subs += u;
    console.log(`act ${act}: step ${s}, sub ${u}`);
    await writeFile(path.join(OUT_DIR, `act-${act}.json`), `${JSON.stringify({ act, commit: COMMIT, lines: merged }, null, 2)}\n`);
  }
  console.log(`total: step ${steps}, sub ${subs}`);
}

main().catch((error: unknown) => {
  console.error(`오류: ${(error as Error).message.split("\n")[0]}`);
  process.exit(1);
});
