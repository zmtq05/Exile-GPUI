// 사용: npm run tables -- [--game <poe1|poe2>] --patch <패치>
import path from "node:path";
import { EXTRACT_DIR, openPatch, parsePatch, rawPatchDir, releaseIndex, reportExtractionError } from "./bundles.ts";
import { publishDirectory } from "./publish.ts";
import { ensureSchema, sha256, TOOL } from "./schema.ts";
import { extractStatDescriptions, extractTables, tableSources } from "./table_data.ts";

const SCHEMA_PATH = path.join(EXTRACT_DIR, "schema", "schema.min.json");
const SCHEMA_SOURCE_PATH = path.join(EXTRACT_DIR, "schema", "source.json");

async function main(): Promise<void> {
  const { game, patch } = parsePatch("tables");
  const outRoot = rawPatchDir(game, patch);
  await publishDirectory(path.join(outRoot, "tables"), async (staging) => {
    const { schema, sha256: schemaSha } = await ensureSchema({
      schemaPath: SCHEMA_PATH,
      sourcePath: SCHEMA_SOURCE_PATH,
    });
    const { indexBin, readGameFile } = await openPatch(game, patch, undefined, tableSources(game));
    const indexSha = sha256(indexBin);
    releaseIndex(indexBin);
    await extractTables(game, staging, schema, readGameFile);
    await extractStatDescriptions(game, staging, readGameFile);
    return {
      name: "extract-meta.json",
      contents: JSON.stringify({ ...(game === "poe2" ? { game } : {}), patch, tool: TOOL, schema_sha256: schemaSha, index_sha256: indexSha, fetched_at: new Date().toISOString() }, null, 2),
    };
  });
}

await main().catch(reportExtractionError);
