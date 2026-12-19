import { defineConfig } from "@playwright/test";
import { workerLimit } from "./e2e/workers";

export default defineConfig({
  testDir: "e2e",
  fullyParallel: false,
  workers: workerLimit(),
  retries: 0,
  timeout: 45_000,
  globalSetup: "./e2e/global-setup.ts",
  use: {
    locale: "ko-KR",
    viewport: { width: 1280, height: 800 },
    trace: "retain-on-failure",
  },
});
