import { expect, it } from "vitest";
import {
  isFC2,
  matchingRule,
  roles,
  visiblePeople,
  visibleCredit,
  withCredit,
} from "../../../../src/features/subscriptions/people/model";
import type { PersonRule } from "../../../../src/features/subscriptions/model";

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

it("单体筛选只展示已确认的作品，核对资料不改变番号", () => {
  const work = { kind: "av" as const, title: "DEMO-123", bgm: 0, day: 0, enabled: true };
  const solo = withCredit(work, {
    title: "片名",
    performerCount: 1,
    solo: true,
    date: "2099-01-12",
    upcoming: true,
  });
  expect(visibleCredit(solo, false)).toBe(true);
  expect(solo.title).toBe(work.title);
  expect(solo.releaseDate).toBe("2099-01-12");
  const card = withCredit(
    { ...work, releaseDate: "2099-01-26", upcoming: true },
    { date: "2099-01-22", upcoming: true },
  );
  expect(card.releaseDate).toBe("2099-01-26");
  expect(card.credit?.date).toBe(card.releaseDate);
  expect(withCredit(card, { date: "2016-09-19", upcoming: false }).credit?.upcoming).toBe(true);
  for (const details of [
    null,
    { solo: false, performerCount: 2 },
    { solo: false, performerCount: 1 },
  ]) {
    const other = withCredit(work, details);
    expect(visibleCredit(other, false)).toBe(false);
    expect(visibleCredit(other, true)).toBe(true);
  }
});

it("按规范化的番号识别 FC2，不误判普通电影", () => {
  const work = { kind: "av" as const, title: "FC2-PPV-1234567", bgm: 0, day: 0, enabled: true };
  expect(isFC2(work)).toBe(true);
  expect(isFC2({ ...work, title: "作品", ref: "av:FC2-PPV-1234567" })).toBe(true);
  expect(isFC2({ ...work, kind: "movie" })).toBe(false);
  expect(isFC2({ ...work, title: "ABC-123" })).toBe(false);
});
