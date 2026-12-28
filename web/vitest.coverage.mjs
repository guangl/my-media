import { defineConfig } from "vitest/config";
import browser from "./coverage.config.mjs";

// Use the same pre-transform as Chrome so statement and branch IDs agree.
export default defineConfig({
  plugins: [browser.plugins[0]],
  test: {
    fileParallelism: false,
    setupFiles: ["./tests/coverage-unit.mjs"],
  },
});
