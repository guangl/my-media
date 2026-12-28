import { create } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import { CatalogItemSchema } from "../../../src/gen/mymedia/v1/system_pb";
import {
  mergeCatalogPages,
  selectedRevisions,
} from "../../../src/features/catalog/catalogRowsState";

const first = create(CatalogItemSchema, { id: "one", workKey: "series" });
const second = create(CatalogItemSchema, { id: "two", workKey: "series" });
const refreshed = create(CatalogItemSchema, { id: "one", workKey: "series", title: "updated" });

test("overlapping pages keep the latest record in the first position", () => {
  const pages = [{ items: [first, second] }, { items: [refreshed] }];
  expect(mergeCatalogPages(pages, false)).toEqual([refreshed, second]);
  expect(mergeCatalogPages(pages, true)).toEqual([refreshed]);
});

test("selection retains the original snapshot across page changes until deselected", () => {
  const rows = [refreshed, second];
  expect(selectedRevisions([first], rows, { one: true, two: true })).toEqual([first, second]);
  expect(selectedRevisions([first], [second], { one: true })).toEqual([first]);
  expect(selectedRevisions([first], rows, { two: true })).toEqual([second]);
});
