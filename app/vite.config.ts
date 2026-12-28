/// <reference types="vitest/config" />
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";
import { version } from "./package.json";
import { testGroups } from "./src/test-groups";

// Keep the small startup module executable while the static React graph loads in parallel.
export const entries = ["index.html", "src/startup.ts"];

export default defineConfig({
  build: { rollupOptions: { input: entries } },
  plugins: [
    react(),
    {
      name: "devbox-main-startup",
      apply: "build",
      transformIndexHtml(_, { path, bundle }) {
        if (path !== "/index.html" || !bundle) return;
        const entry = Object.values(bundle).find(
          (file) => file.type === "chunk" && file.isEntry && file.name === "startup",
        );
        if (!entry) throw new Error("Missing startup entry");
        return [
          {
            tag: "script",
            injectTo: "head-prepend",
            attrs: { type: "module", async: true, crossorigin: true, src: `/${entry.fileName}` },
          },
        ];
      },
    },
  ],
  define: { __APP_VERSION__: JSON.stringify(version) },
  clearScreen: false,
  server: { port: 1450, strictPort: true, fs: { allow: [".."] }, watch: { ignored: ["**/src-tauri/**"] } },
  test: {
    maxWorkers: Number(process.env.VITEST_MAX_WORKERS ?? 2),
    globals: true,
    projects: testGroups.map((test) => ({ extends: true, test })),
    // Above the wait of `test-setup.ts`, so that a text that never comes is named.
    testTimeout: 15_000,
  },
});
