import { create } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import { CatalogItemSchema } from "../../../src/gen/mymedia/v1/system_pb";
import { info, seasons } from "../../../src/features/libraries/fields";
import { languageOptions } from "../../../src/features/libraries/languages";

test("catalog and task views share numeric season ordering and retain specials", () => {
  const item = create(CatalogItemSchema, { fields: [{ key: "seasons", value: "10,,2,0,1" }] });
  expect(seasons(item)).toEqual(["0", "1", "2", "10"]);
  expect(info(item, "missing")).toBe("");
  expect(seasons(create(CatalogItemSchema))).toEqual([]);
});

test("preserves a custom language while editing only the current library", () => {
  const custom = { value: "it-CH", label: "it-CH" };
  expect(languageOptions(custom.value)).toContainEqual(custom);
  const regular = languageOptions("zh-CN");
  expect(regular).not.toContainEqual(custom);
  expect(regular.filter(({ value }) => value === "zh-CN")).toHaveLength(1);
});
