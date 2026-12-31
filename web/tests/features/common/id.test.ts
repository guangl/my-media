import { expect, test } from "vitest";
import { newId } from "../../../src/features/common/id";

test("edits receive distinct version 4 UUIDs on local HTTP origins", () => {
  const ids = Array.from({ length: 16 }, newId);
  expect(new Set(ids).size).toBe(ids.length);
  for (const id of ids)
    expect(id).toMatch(/^[a-f\d]{8}-[a-f\d]{4}-4[a-f\d]{3}-[89ab][a-f\d]{3}-[a-f\d]{12}$/);
});
