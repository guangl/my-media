import { appendFileSync } from "node:fs";
import { afterAll } from "vitest";

afterAll(() => {
  const snapshot = {};
  for (const [path, { statementMap, s, b }] of Object.entries(globalThis.__coverage__ ?? {})) {
    snapshot[path] = { statementMap, s, b };
  }
  appendFileSync("../coverage/units.jsonl", JSON.stringify(snapshot) + "\n");
});
