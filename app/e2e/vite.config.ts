import { join } from "node:path";
import { defineConfig } from "vite";
import config, { entries } from "../vite.config";

const cacheDir = process.env.DEVBOX_E2E_VITE_CACHE;
const instance = process.env.VITE_DEVBOX_INSTANCE;
if (!cacheDir || !instance) throw new Error("Missing E2E Vite fixture");

export default defineConfig({
  ...config,
  cacheDir,
  ...(process.env.DEVBOX_MEASURE === "1" && {
    define: { ...config.define, __DEVBOX_MEASURE__: true },
    build: {
      outDir: join(process.env.DEVBOX_MEASURE_BUILD || cacheDir, "site"),
      rollupOptions: { input: [...entries, "e2e/commands.html"] },
    },
    preview: { headers: { "X-Devbox-E2E-Instance": instance } },
  }),
  server: { ...config.server, headers: { "X-Devbox-E2E-Instance": instance } },
});
