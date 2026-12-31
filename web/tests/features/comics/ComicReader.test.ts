import { create } from "@bufbuild/protobuf";
import { MantineProvider } from "@mantine/core";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { ComicReader } from "../../../src/features/comics/ComicReader";
import { pageForKey, pageFromInput, swipeKey } from "../../../src/features/comics/navigation";
import { CatalogItemSchema } from "../../../src/gen/mymedia/v1/system_pb";

function render(index: number, total: number) {
  const children = createElement(ComicReader, {
    item: create(CatalogItemSchema, { id: "volume" }),
    total,
    index,
    onIndexChange: () => {},
    report: () => {},
    source: "/api/local-media/volume/1/pages/",
  });
  const html = renderToStaticMarkup(createElement(MantineProvider, { children }));
  const images = html.match(/<img\b[^>]*>/g) ?? [];
  const buttons = html.match(/<button\b[^>]*>/g) ?? [];
  const button = (label: string) => buttons.find((b) => b.includes(`aria-label="${label}"`));
  return { html, images, button };
}

test("only the selected comic page and its successor load, even across a catalog boundary", () => {
  const { images, button, html } = render(99, 20000);
  expect(images).toHaveLength(2);
  expect(images[0]).toContain('src="/api/local-media/volume/1/pages/99"');
  expect(images[0]).toContain('alt="第 100 页"');
  expect(images[1]).toContain('src="/api/local-media/volume/1/pages/100"');
  expect(images[1]).toContain('fetchPriority="low"');
  expect(button("上一页")).not.toContain("disabled");
  expect(button("下一页")).not.toContain("disabled");
  expect(html).toContain("第 100 页，共 20000 页");
});

test("the last page has no prefetch and no next-page action", () => {
  const { images, button } = render(107, 108);
  expect(images).toHaveLength(1);
  expect(button("上一页")).not.toContain("disabled");
  expect(button("下一页")).toContain("disabled");
  expect(render(0, 1).button("上一页")).toContain("disabled");
});

test("right-to-left flips the physical arrows while numbered shortcuts stay stable", () => {
  for (const rtl of [false, true]) {
    expect(pageForKey("ArrowRight", 4, 6, rtl)).toBe(rtl ? 3 : 5);
    expect(pageForKey("ArrowLeft", 4, 6, rtl)).toBe(rtl ? 5 : 3);
    expect(pageForKey("PageDown", 4, 6, rtl)).toBe(5);
    expect(pageForKey("PageUp", 4, 6, rtl)).toBe(3);
    expect(pageForKey("Home", 4, 6, rtl)).toBe(0);
    expect(pageForKey("End", 4, 6, rtl)).toBe(5);
    expect(pageForKey("ArrowDown", 4, 6, rtl)).toBeUndefined();
  }
});

test("horizontal swipes turn pages without treating taps or scrolling as swipes", () => {
  expect(swipeKey(48, -8)).toBe("ArrowLeft");
  expect(swipeKey(-100, 18)).toBe("ArrowRight");
  expect(swipeKey(-30, 0)).toBeUndefined();
  expect(swipeKey(-80, 95)).toBeUndefined();
});

test("jump input accepts only one-based integer page numbers within this volume", () => {
  expect(pageFromInput("001", 108)).toBe(0);
  expect(pageFromInput("108", 108)).toBe(107);
  for (const value of ["", "0", "-1", "2.5", "1e2", "109", "12x"]) {
    expect(pageFromInput(value, 108)).toBeUndefined();
  }
});
