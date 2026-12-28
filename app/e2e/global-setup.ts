import { execFileSync } from "node:child_process";
import { join } from "node:path";
import type { FullConfig } from "@playwright/test";
import { prepareApp } from "./app-bundle";
import { measuring, startRun } from "./measure-fixtures";
import { workerLimit } from "./workers";

// Both public entrypoints already hold the shared verification lock.
export default function globalSetup({ workers }: FullConfig) {
  if (!Number.isInteger(workers) || workers < 1 || workers > workerLimit())
    throw new Error("E2E workers exceed the verification budget");
  if (measuring) startRun();
  execFileSync("cargo", ["build", ...(measuring ? ["--release"] : []), "--locked", "-q", "-p", "devbox-cli"], {
    stdio: "inherit",
  });
  const meta = JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"]).toString());
  process.env.DEVBOX_E2E_BIN = join(meta.target_directory, measuring ? "release" : "debug", "devbox");
  // The editor shard mixes editor-page and real Stack tests in the same files.
  if (!measuring) return prepareApp();
}
