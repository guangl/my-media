import { expect, test } from "vitest";
import { exportText, status } from "../../../../src/features/subscriptions/novels/model";

test("export ordered chapters as UTF-8 with a safe filename", () => {
  expect(
    exportText({
      title: "秋/冬",
      chapters: [
        { title: "甲", body: "风来\n" },
        { title: "乙", body: "落雪" },
      ],
    }),
  ).toEqual({ name: "秋_冬.txt", text: "\uFEFF秋/冬\n\n甲\n\n风来\n\n乙\n\n落雪\n" });
});
test("pause and completion take precedence over old errors", () => {
  const row = {
    id: "x",
    url: "",
    title: "",
    enabled: true,
    finished: false,
    checking: false,
    checked: 1,
    next: 2,
    error: "",
    revision: 0,
    count: 0,
    latest: "",
  };
  expect(status(row)).toBe("追更中");
  expect(status({ ...row, checked: 0 })).toBe("等待同步");
  expect(status({ ...row, error: "网络" })).toBe("待重试");
  expect(status({ ...row, error: "网络", checking: true })).toBe("同步中");
  expect(status({ ...row, error: "网络", enabled: false })).toBe("已暂停");
  expect(status({ ...row, enabled: false, finished: true })).toBe("已完结");
});
