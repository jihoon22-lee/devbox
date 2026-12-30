import { join } from "node:path";
import { defineConfig } from "vite";
import config, { entries } from "../vite.config";
import { bindings, modules } from "./app-bundle";

const cacheDir = process.env.DEVBOX_E2E_VITE_CACHE;
if (!cacheDir) throw new Error("Missing E2E build directory");

export default defineConfig({
  ...config,
  cacheDir,
  envDir: false,
  publicDir: false,
  define: { ...config.define, ...bindings },
  build: {
    outDir: join(cacheDir, "site"),
    emptyOutDir: false,
    manifest: "manifest.json",
    rollupOptions: { input: [...entries, ...modules], preserveEntrySignatures: "strict" },
  },
});
