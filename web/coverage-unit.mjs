import { appendFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll } from "vitest";

const report = join(process.env.MYMEDIA_WEB_COVERAGE ?? "../coverage", "units.jsonl");

afterAll(() => {
  const snapshot = {};
  for (const [path, { statementMap, s, b }] of Object.entries(globalThis.__coverage__ ?? {})) {
    snapshot[path] = { statementMap, s, b };
  }
  appendFileSync(report, JSON.stringify(snapshot) + "\n");
});
