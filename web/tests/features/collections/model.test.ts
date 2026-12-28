import { expect, test } from "vitest";
import { missingKeys, movieWall } from "../../../src/features/collections/model";
import type { Collection, Film } from "../../../src/features/collections/model";

const film: Film = {
  key: "tmdb:1",
  title: "初见",
  date: "2010-01-01",
  poster: "",
  future: false,
  versions: [],
};
const group: Collection = {
  id: "tmdb:9",
  title: "航行",
  poster: "",
  summary: "",
  backdrop: "",
  hidden: false,
  custom: false,
  owned: 1,
  missing: 1,
  items: [
    film,
    {
      ...film,
      key: "tmdb:2",
      versions: ["a", "b"].map((id) => ({ id, path: id, playable: true })),
    },
  ],
};

test("groups loaded versions once and keeps file mode and split collections intact", () => {
  const items = [{ id: "a" }, { id: "b" }, { id: "c" }];
  const report = { revision: 0, collapsed: true, groups: [group] };
  expect(movieWall(items, report, true)).toEqual({ groups: [group], items: [{ id: "c" }] });
  expect(movieWall(items.slice(1), report, true).groups).toEqual([group]);
  expect(movieWall(items, report, false).items).toEqual(items);
  expect(movieWall(items, { ...report, groups: [{ ...group, hidden: true }] }, true).items).toEqual(
    items,
  );
  expect(movieWall(items, undefined, true).items).toEqual(items);
});

test("only offers released, unsubscribed missing titles, even with stale status", () => {
  const items = [
    ...group.items,
    { ...film, key: "tmdb:3", future: true },
    { ...film, key: "tmdb:4", date: "" },
    { ...film, key: "tmdb:5" },
  ];
  expect(missingKeys(items)).toEqual([]);
  const statuses = Object.fromEntries(items.map((f) => [f.key, "缺失"]));
  for (const state of ["已订阅", "下载中", "已暂停", "已交付，待匹配"]) {
    expect(missingKeys(items, { ...statuses, "tmdb:5": state })).toEqual(["tmdb:1"]);
  }
});
