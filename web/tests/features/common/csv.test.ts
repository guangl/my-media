import { expect, test } from "vitest";
import { encodeCsv } from "../../../src/features/common/csv";

test("writes a UTF-8 BOM, CRLF records and quoted text without changing embedded delimiters", () => {
  function* records() {
    yield ["标题", "评分", "备注"];
    yield ['片屿, "故事"\n第二季', -1, ""];
  }
  expect(encodeCsv(records())).toBe(
    '\uFEFF"标题","评分","备注"\r\n"片屿, ""故事""\n第二季",-1,""\r\n',
  );
});

test.each([
  "=SUM(A1:A3)",
  " +123",
  "-1",
  "@SUM()",
  "\tleading tab",
  "\rleading CR",
  "\nleading LF",
  "\u200b  ＝7",
  "\u3000＋7",
  "－7",
  "＠7",
])("protects untrusted spreadsheet cells beginning with %j", (value) => {
  expect(encodeCsv([[value]])).toBe(`\uFEFF"'${value}"\r\n`);
});
