import { expect, test } from "vitest";
import { pages, viewingSearch } from "../../../src/features/viewing/pages";

test("viewing links keep only recognized panels and omit the default", () => {
  for (const { value } of pages.slice(1)) {
    expect(viewingSearch({ page: value, title: "private" })).toEqual({ page: value });
  }
  for (const page of [undefined, "progress", ["history"], 1, "__proto__", "unknown"]) {
    expect(viewingSearch({ page })).toEqual({});
  }
});
