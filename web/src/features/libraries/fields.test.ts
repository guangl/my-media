import { create } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import { CatalogItemSchema } from "../../gen/mymedia/v1/system_pb";
import { info, seasons } from "./fields";

test("catalog and task views share numeric season ordering and retain specials", () => {
  const item = create(CatalogItemSchema, { fields: [{ key: "seasons", value: "10,,2,0,1" }] });
  expect(seasons(item)).toEqual(["0", "1", "2", "10"]);
  expect(info(item, "missing")).toBe("");
  expect(seasons(create(CatalogItemSchema))).toEqual([]);
});
