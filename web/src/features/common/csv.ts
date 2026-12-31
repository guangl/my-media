type CsvRows = Iterable<readonly (string | number)[]>;

function cell(value: string | number) {
  if (typeof value === "number") return String(value);
  // Quoting alone does not stop spreadsheets from executing formulas in filenames or titles.
  const protect = /^[\s\p{Cc}\p{Cf}]*[=+@＝＋－＠-]|^[\t\r\n]/u.test(value);
  return '"' + (protect ? "'" : "") + value.replaceAll('"', '""') + '"';
}

export function encodeCsv(rows: CsvRows) {
  const lines = Array.from(rows, (row) => row.map(cell).join(",") + "\r\n");
  return "\uFEFF" + lines.join("");
}

export function downloadCsv(filename: string, rows: CsvRows) {
  const link = document.createElement("a");
  const url = URL.createObjectURL(new Blob([encodeCsv(rows)], { type: "text/csv;charset=utf-8" }));
  link.href = url;
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
