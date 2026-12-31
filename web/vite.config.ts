import { defineConfig } from "vite";
import { tanstackRouter } from "@tanstack/router-plugin/vite";
import react from "@vitejs/plugin-react";
export default defineConfig({
  plugins: [tanstackRouter({ target: "react", autoCodeSplitting: true }), react()],
  build: {
    rolldownOptions: {
      output: {
        // Keep the React runtime cacheable across changes to the application shell.
        codeSplitting: {
          groups: [
            { name: "react", test: /[\\/]node_modules[\\/](react|react-dom|scheduler)[\\/]/ },
          ],
        },
      },
    },
  },
  server: {
    proxy: {
      "/api/local-media": "http://127.0.0.1:8787",
      "/api/subscriptions": "http://127.0.0.1:8787",
      "/mymedia.v1.SystemService": "http://127.0.0.1:8787",
    },
  },
});
