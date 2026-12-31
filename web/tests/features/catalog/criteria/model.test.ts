import { expect, test } from "vitest";
import {
  activeCriteria,
  fields,
  updateCriterion,
  validCriteria,
} from "../../../../src/features/catalog/criteria/model";

test("filter selections map to the same catalog criteria regardless of selection order", () => {
  const draft = updateCriterion({ hdr: "no" }, "watch", "progress");
  expect(activeCriteria(draft)).toEqual([
    { key: "watch", value: "progress", label: "观看中" },
    { key: "hdr", value: "no", label: "非 HDR" },
  ]);
  expect(updateCriterion(draft, "watch", null)).toEqual({ hdr: "no" });
  expect(draft.watch).toBe("progress");
  expect(activeCriteria({ watch: "undefined" })).toEqual([]);
});

test("only known combinations can be restored from browser storage", () => {
  for (const { key, values } of fields) {
    for (const option of Object.keys(values)) expect(validCriteria({ [key]: option })).toBe(true);
  }
  for (const invalid of [
    undefined,
    null,
    [],
    "",
    { hdr: 1 },
    { hdr: "constructor" },
    { season: "2" },
    { watch: "yes" },
  ]) {
    expect(validCriteria(invalid)).toBe(false);
  }
});
