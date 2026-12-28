import { expect, it } from "vitest";
import { matchingRule, roles, visiblePeople } from "./model";
import type { PersonRule } from "../model";

const actor: PersonRule = {
  kind: "movie",
  role: "actor",
  key: "a",
  name: "林青",
  ref: "tmdb:1",
  enabled: false,
  at: 0,
  added: 0,
  error: "",
};

it("只允许按电影导演、电影和电视剧演员、私密女优检索", () => {
  expect(roles.movie).toEqual(["director", "actor"]);
  expect(roles.series).toEqual(["actor"]);
  expect(roles.av).toEqual(["actress"]);
  const privateRule: PersonRule = {
    ...actor,
    key: "b",
    kind: "av",
    role: "actress",
    ref: "javdb:1",
  };
  const rules: PersonRule[] = [actor, privateRule, { ...actor, kind: "series", role: "director" }];
  expect(visiblePeople(rules, ["movie", "series"])).toEqual([actor]);
  expect(visiblePeople(rules, ["av"])).toEqual([privateRule]);
  expect(visiblePeople(undefined, ["movie"])).toEqual([]);
});

it("按媒体类型、身份和来源人物编号识别订阅，同名、跨角色及不同片库互不影响", () => {
  const people: PersonRule[] = [
    { ...actor, key: "b", kind: "series" },
    { ...actor, key: "c", role: "director" },
    { ...actor, key: "d", ref: "tmdb:2" },
    actor,
  ];
  expect(matchingRule(people, "movie", "actor", actor.ref)).toBe(actor);
  expect(matchingRule(people, "movie", "actor", "wikidata:Q1")).toBeUndefined();
});
