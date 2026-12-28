import { expect, it } from "vitest";
import { actionableScans, scanActions } from "../../../src/features/tasks/taskLabels";

it("limits each action to applicable scans and skips superseded failures", () => {
  const tasks = [
    "completed",
    "failed",
    "cancelled",
    "queued",
    "running",
    "paused",
    "failed",
    "failed",
  ].map((status, i) => ({ status, library: ["A", "A", "B", "C", "D", "E", "F", "F"][i] }));
  const valid = actionableScans(tasks);
  expect(valid).toEqual(tasks.slice(3, 7));
  expect(
    scanActions.map(([, , states]) =>
      valid.filter((t) => states.includes(t.status)).map((t) => t.library),
    ),
  ).toEqual([["C", "D"], ["E"], ["C", "D", "E"], ["F"]]);
});
