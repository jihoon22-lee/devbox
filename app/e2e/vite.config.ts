import { defineConfig } from "vite";
import config from "../vite.config";

const cacheDir = process.env.DEVBOX_E2E_VITE_CACHE;
const instance = process.env.VITE_DEVBOX_INSTANCE;
if (!cacheDir || !instance) throw new Error("Missing E2E Vite fixture");

export default defineConfig({
  ...config,
  cacheDir,
  server: { ...config.server, headers: { "X-Devbox-E2E-Instance": instance } },
});
