import { create } from "@bufbuild/protobuf";
import { expect, it } from "vitest";
import {
  creditSource,
  favoriteKey,
  favoritePage,
  pageSize,
  relatedWorks,
} from "../../../../src/features/viewing/favorites/model";
import { CatalogItemSchema, FavoriteSchema } from "../../../../src/gen/mymedia/v1/system_pb";

const person = create(FavoriteSchema, { kind: "person", name: "Amber", tmdbPersonId: "123" });
const character = create(FavoriteSchema, {
  kind: "character",
  name: "Amber",
  bangumiCharacterId: "123",
});
const work = create(FavoriteSchema, { kind: "work", name: "Amber", itemId: "movie" });
const named = create(FavoriteSchema, { kind: "person", name: "Amber" });

it("按条目和来源编号区别同名收藏，名称收藏忽略大小写", () => {
  expect(
    new Set([person, character, named, work, { ...person, tmdbPersonId: "456" }].map(favoriteKey))
      .size,
  ).toBe(5);
  expect(favoriteKey(named)).toBe(favoriteKey({ ...named, name: "amber" }));
  expect(favoriteKey(person)).toBe(favoriteKey({ ...person, name: "中文名" }));
  expect(favoriteKey(work)).toBe(favoriteKey({ ...work, name: "新片名" }));
  expect(creditSource(character)).toBe("Bangumi #123");
  expect(creditSource(person)).toBe("TMDB #123");
  expect(creditSource(named)).toBe("");
});

it("检索全角名称和来源编号时保留服务端顺序，并按匹配数显示各分类", () => {
  const favorites = [work, named, person, character];
  const page = favoritePage(favorites, "person", "  ＡｍＢ ", 0);
  expect(page.rows).toEqual([named, person]);
  expect(page.ids).toEqual([]);
  expect(page.options.map((o) => o.label)).toEqual(["全部 4", "作品 1", "人物 2", "角色 1"]);
  expect(favoritePage(favorites, "all", "tmdb #123", 0).rows).toEqual([person]);
  expect(favoritePage(favorites, "all", "movie", 0).ids).toEqual(["movie"]);
  expect(favoritePage(favorites, "all", "empty", pageSize)).toMatchObject({
    start: 0,
    total: 0,
    rows: [],
  });
});

it("仅请求当页的作品详情，最后一页被移空后自动退回上一页", () => {
  const rows = Array.from({ length: pageSize }, (_, i) => ({ ...work, itemId: String(i) }));
  const last = favoritePage([...rows, named, work], "all", "", pageSize);
  expect(last).toMatchObject({ start: pageSize, rows: [named, work], ids: ["movie"] });
  expect(favoritePage(rows, "all", "", pageSize)).toMatchObject({
    start: 0,
    rows,
    ids: rows.map((f) => f.itemId),
  });
});

const credit = { name: person.name, id: "123", role: "actors" };
function clip(field: string, value: string, links: unknown, provider = "tmdb") {
  return create(CatalogItemSchema, {
    id: "a",
    workKey: "movie",
    provider,
    libraryKind: "movie",
    fields: [
      { key: field, value },
      { key: "_credits", value: typeof links === "string" ? links : JSON.stringify(links) },
    ],
  });
}

it("人物关联要求来源、编号、职务及展示字段同时匹配，同一作品跨集去重", () => {
  const valid = clip("actors", "配角、Amber", [{ ...credit, id: "", name: "配角" }, credit]);
  const unrelated = [
    clip("actors", "Amber", [{ ...credit, id: "456" }]),
    clip("actors", "Amber", [credit], "other"),
    clip("directors", "Amber", [credit]),
    clip("actors", "Amber Lee", [credit]),
    clip("actors", "Amber", "{"),
    clip("actors", "Amber", [null]),
    { ...valid, locked: ["actors"] },
    { ...valid, libraryKind: "music" },
  ];
  expect(relatedWorks(person, unrelated)).toEqual([]);
  const director = {
    ...clip("directors", "Amber", [{ ...credit, role: "directors" }]),
    workKey: "another",
    id: "c",
  };
  expect(relatedWorks(person, [...unrelated, valid, { ...valid, id: "b" }, director])).toEqual([
    valid,
    director,
  ]);
});

it("Bangumi 角色只匹配含角色信息的记录，不会错认同编号的演员", () => {
  const role = { ...credit, role: "主角", actors: [] };
  const valid = clip("characters", "Amber", [role], "bangumi");
  const other = [
    clip("characters", "Amber", [role]),
    clip("characters", "Amber", [credit], "bangumi"),
  ];
  expect(relatedWorks(character, [...other, valid])).toEqual([valid]);
});

it("按名收藏匹配完整姓名，支持常见分隔符，缺少作品键时按条目区分", () => {
  const a = { ...clip("voices", "A/ AMBER；B", ""), workKey: "" };
  const b = { ...clip("actors", "A，amber\nB", ""), id: "b", workKey: "" };
  const characterOnly = clip("characters", "Amber", "");
  expect(relatedWorks(named, [a, b, characterOnly])).toEqual([a, b]);
  expect(relatedWorks({ ...named, kind: "character" }, [a, b, characterOnly])).toEqual([
    characterOnly,
  ]);
});
