import { MantineProvider } from "@mantine/core";
import { createElement } from "react";
import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { NumberStepper } from "../../../src/features/ui/NumberStepper";
import { ValueSlider } from "../../../src/features/ui/ValueSlider";
import { numberScale } from "../../../src/features/ui/numberScale";

function stepper(
  overrides: Partial<Omit<ComponentProps<typeof NumberStepper>, "defaultValue">> = {},
) {
  const children = createElement(NumberStepper, {
    label: "缓存上限（GiB）",
    min: 1,
    max: 65536,
    value: "1",
    onChange: () => {},
    ...overrides,
  });
  const html = renderToStaticMarkup(createElement(MantineProvider, { children }));
  const input = html.match(/<input\b[^>]*>/)?.[0];
  const buttons = html.match(/<button\b[^>]*>/g) ?? [];
  return { html, input, buttons };
}

test("direct numeric editing preserves empty and out-of-range drafts and their errors", () => {
  const { input, html, buttons } = stepper({ value: "", error: "请输入容量" });
  expect(html).toContain("请输入容量");
  expect(input).toContain('type="number"');
  expect(input).toContain('value=""');
  expect(input).toContain('aria-invalid="true"');
  expect(input).toContain("aria-describedby=");
  expect(input).toContain('min="1"');
  expect(input).toContain('max="65536"');
  expect(buttons).toHaveLength(2);
  expect(buttons.every((button) => button.includes('type="button"'))).toBe(true);
  expect(stepper({ value: "0" }).input).toContain('value="0"');
});

test("step buttons respect both limits, including a maximum between ticks", () => {
  const lower = stepper();
  expect(lower.html).toContain("减少缓存上限（GiB）");
  expect(lower.html).toContain("增加缓存上限（GiB）");
  expect(lower.buttons[0]).toContain("disabled");
  expect(lower.buttons[1]).not.toContain("disabled");
  const upper = stepper({ value: "9", min: 1, max: 10, step: 2 });
  expect(upper.buttons[0]).not.toContain("disabled");
  expect(upper.buttons[1]).toContain("disabled");
});

test("an inline stepper keeps its accessible name and disables every control", () => {
  const { input, buttons, html } = stepper({ disabled: true, hideLabel: true, step: 0.5 });
  expect(html).not.toContain("<label");
  expect(input).toContain('aria-label="缓存上限（GiB）"');
  expect(input).toContain('step="0.5"');
  expect(input).toContain("disabled");
  expect(buttons.every((button) => button.includes("disabled"))).toBe(true);
});

test("form fields preserve names, default values, validation and optional upper bounds", () => {
  const children = createElement(NumberStepper, {
    id: "threshold",
    name: "minSeconds",
    label: "最短时长",
    description: "单位为秒",
    min: 0,
    defaultValue: 60,
    required: true,
    className: "duration",
  });
  const html = renderToStaticMarkup(createElement(MantineProvider, { children }));
  const input = html.match(/<input\b[^>]*>/)?.[0];
  expect(input).toContain('id="threshold"');
  expect(input).toContain('name="minSeconds"');
  expect(input).toContain('value="60"');
  expect(input).toContain("required");
  expect(input).not.toContain("max=");
  expect(html).toContain("单位为秒");
  expect(html).toContain("numberStepper duration");
  expect(html).not.toContain("disabled=");
  expect(stepper({ readOnly: true }).buttons.every((button) => button.includes("disabled"))).toBe(
    true,
  );
});

test("slider ticks remain aligned to their minimum across zero and fractional endpoints", () => {
  const range = numberScale(-0.3, 0.3, 0.1);
  expect(range.snap(-1)).toBe(-0.3);
  expect(range.snap(0)).toBe(0);
  expect(range.snap(0.15)).toBe(0.2);
  expect(range.snap(1)).toBe(0.3);
  expect(range.snap(Number.NaN)).toBe(0);
  expect(numberScale(0, 1, 1e-7).snap(0.00000028)).toBe(0.0000003);
  expect(numberScale(2, 8, 0).increment).toBe(1);
});

test("the native slider, visible reading and accessible value report the same tick", () => {
  const props = { label: "音量", min: 0, max: 100, step: 5, value: 49, onChange: () => {} };
  const html = renderToStaticMarkup(createElement(ValueSlider, { ...props, unit: "%" }));
  expect(html).toContain('type="range"');
  expect(html).toContain('aria-label="音量"');
  expect(html).toContain('value="50"');
  expect(html).toContain('aria-valuetext="50 %"');
  expect(html).toContain("--slider-fill:50%");
  expect(html).toContain(">50</span> %</output>");
  const fixed = renderToStaticMarkup(createElement(ValueSlider, { ...props, max: 0 }));
  expect(fixed).toContain("disabled");
  expect(fixed).not.toContain("NaN");
});

test("the last reachable tick finishes the track even if the limit is between steps", () => {
  const html = renderToStaticMarkup(
    createElement(ValueSlider, {
      label: "偏移量",
      min: 0.1,
      max: 1,
      step: 0.2,
      value: 1,
      onChange: () => {},
    }),
  );
  expect(html).toContain('max="0.9"');
  expect(html).toContain('value="0.9"');
  expect(html).toContain("--slider-fill:100%");
});
