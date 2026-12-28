import { existsSync, globSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { expect, test } from "vitest";

const core = dirname(createRequire(import.meta.url).resolve("@mantine/core/styles.css"));
const styles = readFileSync("src/mantine.css", "utf8");
const imports = [...styles.matchAll(/@mantine\/core\/styles\/(.+?)\.css/g)].map(
  (match) => match[1],
);
const file = (name) => join(core, "styles", name + ".css");
const fixtures = ["tests/scenarios.jsx", "tests/ui.jsx", "tests/component-test.html"];

test("component styles follow Mantine's original cascade", () => {
  const full = readFileSync(join(core, "styles.css"), "utf8");
  let previous = -1;
  for (const name of imports) {
    const offset = full.indexOf(readFileSync(file(name), "utf8").trim());
    expect(offset, name).toBeGreaterThan(previous);
    previous = offset;
  }
});

test("new Mantine components with standalone styles are included", () => {
  const used = new Set();
  for (const path of globSync(["src/**/*.tsx", ...fixtures])) {
    const source = readFileSync(path, "utf8");
    for (const [, names] of source.matchAll(/import\s*\{([^}]+)\}\s*from\s*"@mantine\/core"/g)) {
      for (const entry of names.split(",")) {
        const name = entry.trim().split(/\s+/)[0];
        if (name && existsSync(file(name))) used.add(name);
      }
    }
  }
  expect(imports).toEqual(expect.arrayContaining([...used]));
});

test("production and browser fixtures load the same Mantine styles before app overrides", () => {
  for (const path of ["src/main.tsx", ...fixtures]) {
    const source = readFileSync(path, "utf8");
    expect(source, path).not.toContain("@mantine/core/styles.css");
    expect(source, path).toMatch(/import "[^"]*\/mantine\.css";\s*import "[^"]*\/style\.css";/);
  }
});
