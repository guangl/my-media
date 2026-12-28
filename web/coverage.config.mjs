import { createInstrumenter } from "istanbul-lib-instrument";
import { relative } from "node:path";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Instrument original TS/JSX before Vite lowers it. Use the generated route
// tree from the normal build without splitting route components into virtual files.
export default defineConfig({
  // Additional browser fixtures and the UI gallery stay out of the production build.
  build: {
    rolldownOptions: {
      input: ["index.html", "tests/component-test.html", "tests/scenarios.html", "tests/ui.html"],
    },
  },
  plugins: [
    {
      name: "browser-coverage",
      enforce: "pre",
      transform(code, id) {
        const path = relative(process.cwd(), id);
        if (
          !path.startsWith("src/") ||
          path.startsWith("src/gen/") ||
          path.endsWith(".gen.ts") ||
          /\.test\.tsx?$/.test(path) ||
          !/\.tsx?$/.test(path)
        )
          return;
        return createInstrumenter({
          esModules: true,
          parserPlugins: ["typescript", "jsx"],
        }).instrumentSync(code, path);
      },
    },
    react(),
  ],
});
