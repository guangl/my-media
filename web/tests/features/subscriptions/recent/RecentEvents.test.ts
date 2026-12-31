import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { RecentEvents } from "../../../../src/features/subscriptions/recent/RecentEvents";

const events = [
  { at: 60, text: "夜航者 · 另一部" },
  { at: 59, text: "系统 · 夜航 · 消息内提及" },
  ...Array.from({ length: 6 }, (_, i) => ({ at: 50 - i, text: "夜航 · 记录" + i })),
];

test("only shows the newest five matching full title prefixes in server order", () => {
  const item = { kind: "movie", title: "夜航" } as const;
  const html = renderToStaticMarkup(createElement(RecentEvents, { item, events }));
  expect(html).toContain("同名运行记录");
  expect(html).toContain("其他季");
  expect(html).not.toMatch(/另一部|消息内提及|记录5/);
  expect(html.match(/记录\d/g)).toEqual(["记录0", "记录1", "记录2", "记录3", "记录4"]);
});

test("does not expose events for private, empty or unmatched titles", () => {
  for (const item of [
    { kind: "av", title: "夜航" },
    { kind: "movie", title: "" },
    { kind: "series", title: "夜航 (2022)" },
  ] as const) {
    expect(renderToStaticMarkup(createElement(RecentEvents, { item, events }))).toBe("");
  }
});
