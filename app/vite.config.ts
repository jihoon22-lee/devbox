/// <reference types="vitest/config" />
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";
import { version } from "./package.json";
import { testGroups } from "./src/test-groups";

export default defineConfig({
  plugins: [react()],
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
