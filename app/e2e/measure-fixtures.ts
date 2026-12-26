import { execFileSync } from "node:child_process";
import { randomBytes, randomUUID } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import type { TestInfo } from "@playwright/test";
import type { Stack } from "./support";
import type { ViteCache } from "./workers";

export const measuring = process.env.DEVBOX_MEASURE === "1";

const git = (...args: string[]) => execFileSync("git", args, { encoding: "utf8" }).trim();
export function startRun() {
  const sha = git("rev-parse", "HEAD");
  const base = join(
    git("rev-parse", "--path-format=absolute", "--git-common-dir"),
    "devbox-verification/v110/pr17",
    sha,
  );
  mkdirSync(base, { recursive: true });
  const directory = join(base, randomUUID());
  mkdirSync(directory);
  process.env.DEVBOX_MEASURE_DIR = directory;
  console.log("Measurements", directory);
}

// The worker owns both the build and its random instance. Stack teardown completes
// before another test uses the build, and a failed worker takes its instance with it.
function buildPage(cacheDir: string) {
  const instance = "test-" + randomBytes(6).toString("hex");
  execFileSync(
    process.execPath,
    [resolve("node_modules/vite/bin/vite.js"), "build", "--config", "e2e/vite.config.ts"],
    {
      env: {
        ...process.env,
        DEVBOX_E2E_VITE_CACHE: cacheDir,
        DEVBOX_MEASURE: "1",
        DEVBOX_MEASURE_BUILD: "",
        VITE_DEVBOX_INSTANCE: instance,
        VITE_DEVBOX_WS: "",
      },
      stdio: "inherit",
    },
  );
  return instance;
}

// For several short runs, prepare once from app/ with node e2e/measure-fixtures.ts.
if (import.meta.main) {
  const dir = mkdtempSync(join(tmpdir(), "measured-"));
  const sha = git("rev-parse", "HEAD");
  const instance = buildPage(dir);
  writeFileSync(join(dir, "build.json"), JSON.stringify({ sha, instance }), { flag: "wx" });
  console.log("DEVBOX_MEASURE_BUILD=" + dir);
}

const prepared = process.env.DEVBOX_MEASURE_BUILD;
export function pageInstance(cache: ViteCache) {
  if (!prepared) return buildPage(cache.ownedPath());
  const { sha, instance } = JSON.parse(readFileSync(join(prepared, "build.json"), "utf8"));
  if (sha !== basename(dirname(process.env.DEVBOX_MEASURE_DIR!)) || !/^test-[a-f0-9]{12}$/.test(instance))
    throw Error("Wrong measurement build");
  return instance as string;
}

// A crash or failed cleanup leaves the instance unavailable.
export function reservePage() {
  if (prepared) writeFileSync(join(prepared, "active"), process.env.DEVBOX_MEASURE_DIR!, { flag: "wx" });
}

// The other measurements start with no projects. Tabs need the gamma repository
// for the CLI task and log, plus fifteen folders including two with the same name.
export async function tabProjects(stack: Stack) {
  const id = await stack.gammaProjectId();
  for (let index = 0; index < 15; index++) {
    const path = join(stack.home, "projects", index < 2 ? index + "/same" : "project-" + index);
    mkdirSync(path, { recursive: true });
    await stack.rpc("projects.add", { path });
  }
  return id;
}

export function recordOutcome(info: TestInfo, cleaned: boolean) {
  if (cleaned && prepared) unlinkSync(join(prepared, "active"));
  const dir = process.env.DEVBOX_MEASURE_DIR!;
  const outcome = {
    sha: basename(dirname(dir)),
    run: basename(dir),
    testId: info.testId,
    rows: {},
    failures: Number(info.status === "failed" || !cleaned),
    interruptions: Number(info.status === "interrupted" || info.status === "timedOut"),
  };
  writeFileSync(join(dir, "outcome-" + info.testId + ".json"), JSON.stringify(outcome) + "\n", { flag: "wx" });
}
