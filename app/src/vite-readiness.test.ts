// @vitest-environment node
import { existsSync, mkdirSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { FullConfig } from "@playwright/test";
import { appFiles } from "../e2e/app-bundle";
import globalSetup from "../e2e/global-setup";
import { viteAnnounced } from "../e2e/vite-readiness";

const run = vi.hoisted(() => ({ build: vi.fn(), measure: false, start: vi.fn() }));
vi.mock("node:child_process", async (load) => ({
  ...(await load<typeof import("node:child_process")>()),
  execFileSync(program: string, args: string[], options?: { env: NodeJS.ProcessEnv }) {
    if (program === "cargo") return Buffer.from(JSON.stringify({ target_directory: "/temp" }));
    if (program !== process.execPath) throw Error("Unexpected process");
    run.build(args, options?.env);
  },
}));
vi.mock("../e2e/measure-fixtures", () => ({
  get measuring() {
    return run.measure;
  },
  startRun: run.start,
}));

const imports = [
  "src/workbench/open.ts",
  "src/features/documents/editorStates.ts",
  "src/rpc/client.ts",
  "src/rpc/transport-ws.ts",
];
const setup = (...args: string[]) =>
  globalSetup({ workers: 2, argv: ["node", "playwright", "test", "--reporter=list", ...args] } as FullConfig);

function output(cache: string) {
  const dir = join(cache, "site");
  mkdirSync(join(dir, "assets"), { recursive: true });
  const manifest = Object.fromEntries(
    ["index.html", ...imports].map((src, i) => {
      const file = "assets/chunk-" + i + ".js";
      writeFileSync(join(dir, file), i === 0 ? "globalThis.__devboxInstance;globalThis.__devboxGateway" : "export {}");
      return [src, { src, isEntry: true, file }];
    }),
  );
  writeFileSync(join(dir, "index.html"), '<script type="module" src="/assets/chunk-0.js"></script>');
  writeFileSync(join(dir, "assets/styles.css"), "body {}");
  writeFileSync(join(dir, "assets/font.woff2"), "font");
  writeFileSync(join(dir, "manifest.json"), JSON.stringify(manifest));
}

beforeEach(() => {
  run.measure = false;
  run.build
    .mockReset()
    .mockImplementation((_args: string[], env: NodeJS.ProcessEnv) => output(env.DEVBOX_E2E_VITE_CACHE!));
  run.start.mockClear();
  vi.stubEnv("DEVBOX_VERIFY_WORKERS", "2");
  vi.stubEnv("VITEST_MAX_WORKERS", "2");
  vi.stubEnv("DEVBOX_E2E_BIN", undefined);
  vi.stubEnv("DEVBOX_E2E_APP", undefined);
});
afterEach(() => vi.unstubAllEnvs());

test("global setup builds one app for both workers and removes it after the run", () => {
  vi.stubEnv("VITE_DEVBOX_INSTANCE", "parent-instance");
  vi.stubEnv("VITE_DEVBOX_WS", "parent-token");
  const finish = setup();
  let cache = "";
  try {
    expect(run.build).toHaveBeenCalledOnce();
    const [args, env] = run.build.mock.calls[0]!;
    expect(args).toEqual([resolve("node_modules/vite/bin/vite.js"), "build", "--config", "e2e/app.config.ts"]);
    expect(env.VITE_DEVBOX_WS).toBeUndefined();
    expect(env.VITE_DEVBOX_INSTANCE).toBeUndefined();
    cache = env.DEVBOX_E2E_VITE_CACHE;
    expect(existsSync(cache)).toBe(true);
    expect(process.env.DEVBOX_E2E_APP).toBeTruthy();
    expect(process.env.VITE_DEVBOX_WS).toBe("parent-token");
  } finally {
    finish?.();
  }
  expect(process.env.DEVBOX_E2E_APP).toBeUndefined();
  expect(existsSync(cache)).toBe(false);
});

test.each(["complete", "missing chunk", "unlisted chunk", "missing css", "external"])(
  "an import-only HTML entry validates each linked module without an index manifest row: %s",
  (mode) => {
    run.build.mockImplementationOnce((_args, env) => {
      const cache = env.DEVBOX_E2E_VITE_CACHE!;
      output(cache);
      const site = join(cache, "site");
      const path = join(site, "manifest.json");
      const manifest = JSON.parse(readFileSync(path, "utf8"));
      delete manifest["index.html"];
      if (mode !== "unlisted chunk") manifest["_app.js"] = { file: "assets/chunk-0.js" };
      if (mode === "missing chunk") unlinkSync(join(site, "assets/chunk-0.js"));
      if (mode === "missing css") manifest["_app.js"].css = ["assets/missing.css"];
      writeFileSync(path, JSON.stringify(manifest));
      const source = mode === "external" ? "https://example.invalid/app.js" : "/assets/chunk-0.js";
      writeFileSync(
        join(site, "index.html"),
        `<script type="module" crossorigin src="${source}"></script>\n<script type="module" crossorigin src="/assets/chunk-1.js"></script>`,
      );
    });
    if (mode !== "complete") {
      expect(() => setup()?.()).toThrow();
      return;
    }
    const done = setup();
    try {
      expect(appFiles().get("/index.html")?.toString()).toContain("/assets/chunk-0.js");
    } finally {
      done?.();
    }
  },
);

test.each(["direct import", "not imported", "dynamic only", "unknown dependency", "wrong entry"])(
  "the page can reach both runtime bindings on initial load: %s",
  (mode) => {
    run.build.mockImplementationOnce((_args, env) => {
      const cache = env.DEVBOX_E2E_VITE_CACHE!;
      output(cache);
      const site = join(cache, "site");
      const path = join(site, "manifest.json");
      const manifest = JSON.parse(readFileSync(path, "utf8"));
      const entry = manifest["index.html"];
      if (mode === "wrong entry") entry.src = "old.html";
      manifest["_app.js"] = { file: "assets/chunk-0.js", imports: ["index.html"] };
      writeFileSync(join(site, "assets/bootstrap.js"), "import './chunk-0.js'");
      entry.file = "assets/bootstrap.js";
      if (mode === "direct import" || mode === "wrong entry") entry.imports = ["_app.js"];
      if (mode === "dynamic only") entry.dynamicImports = ["_app.js"];
      if (mode === "unknown dependency") entry.imports = ["_missing.js"];
      writeFileSync(path, JSON.stringify(manifest));
      writeFileSync(join(site, "index.html"), '<script type="module" src="/assets/bootstrap.js"></script>');
    });
    if (mode === "direct import") {
      const done = setup();
      done?.();
    } else {
      expect(() => setup()?.()).toThrow();
    }
  },
);

test("the Vite build preserves browser imports and binds only per-page globals", async () => {
  vi.stubEnv("DEVBOX_E2E_VITE_CACHE", resolve("node_modules/test-app-cache"));
  const { default: config } = await import("../e2e/app.config");
  expect(config.publicDir).toBe(false);
  expect(config.envDir).toBe(false);
  expect(config.define?.__APP_VERSION__).toBeTruthy();
  expect(config.define).toMatchObject({
    "import.meta.env.VITE_DEVBOX_INSTANCE": "globalThis.__devboxInstance",
    "import.meta.env.VITE_DEVBOX_WS": "globalThis.__devboxGateway",
  });
  expect(config.build).toMatchObject({
    manifest: "manifest.json",
    rollupOptions: { input: ["index.html", "src/startup.ts", ...imports], preserveEntrySignatures: "strict" },
  });
});

test("restarted workers use the identical app graph and detect changes before listening", () => {
  const finish = setup("/e2e/note-editor-", "/e2e/chat[.-]");
  try {
    const first = appFiles();
    const second = appFiles();
    expect(run.build).toHaveBeenCalledOnce();
    expect(first).toEqual(second);
    for (const [i, src] of imports.entries()) {
      const url = "/assets/chunk-" + (i + 1) + ".js";
      expect(first.get("/" + src)?.toString()).toBe('export * from "' + url + '";\n');
      expect(first.has(url)).toBe(true);
    }
    expect(first.get("/assets/styles.css")?.toString()).toBe("body {}");
    expect(first.get("/assets/font.woff2")?.toString()).toBe("font");
    expect(first.has("/manifest.json")).toBe(false);
    const cache = run.build.mock.calls[0]![1].DEVBOX_E2E_VITE_CACHE;
    writeFileSync(join(cache, "site/assets/chunk-1.js"), "replaced");
    expect(() => appFiles()).toThrow(/Replaced/);
    expect(first.get("/assets/chunk-1.js")?.toString()).toBe("export {}");
  } finally {
    finish?.();
  }
  expect(() => appFiles()).toThrow(/Missing/);
});

test.each(["failed build", "missing module", "missing binding", "wrong index", "wrong manifest"])(
  "%s is rejected during setup and its private output is cleaned",
  (failure) => {
    let cache = "";
    run.build.mockImplementationOnce((_args, env) => {
      cache = env.DEVBOX_E2E_VITE_CACHE;
      if (failure === "failed build") throw new Error("fixture build");
      output(cache);
      const site = join(cache, "site");
      if (failure === "missing module") unlinkSync(join(site, "assets/chunk-4.js"));
      if (failure === "missing binding") writeFileSync(join(site, "assets/chunk-0.js"), "globalThis.__devboxInstance");
      if (failure === "wrong index") writeFileSync(join(site, "index.html"), "old app");
      if (failure === "wrong manifest") writeFileSync(join(site, "manifest.json"), "{}");
    });
    expect(() => setup()?.()).toThrow();
    expect(cache).not.toBe("");
    expect(existsSync(cache)).toBe(false);
    expect(process.env.DEVBOX_E2E_APP).toBeUndefined();
  },
);

test.each(["/e2e/note-editor-", "note-editor-drawn.spec.ts", "e2e/note-editor-folds.spec.ts"])(
  "the mixed editor selector %s still prepares the app for tests with a daemon",
  (path) => {
    const finish = setup(path);
    try {
      expect(run.build).toHaveBeenCalledOnce();
      expect(appFiles().has("/index.html")).toBe(true);
      expect(process.env.DEVBOX_E2E_BIN).toBe("/temp/debug/devbox");
    } finally {
      finish?.();
    }
  },
);

test("measurements retain the isolated release preview", () => {
  run.measure = true;
  expect(setup()).toBeUndefined();
  expect(run.start).toHaveBeenCalledOnce();
  expect(run.build).not.toHaveBeenCalled();
  expect(process.env.DEVBOX_E2E_BIN).toBe("/temp/release/devbox");
});

const colored =
  "\u001b[32m  ➜\u001b[39m  \u001b[1mLocal:\u001b[22m   \u001b[36mhttp://localhost:\u001b[1m1460\u001b[22m/\u001b[39m\n";

test("Vite listener announcement survives ANSI sequences split across output chunks", () => {
  expect(viteAnnounced(colored, 1460)).toBe(true);
  for (let split = 0; split < colored.length; split++) {
    const chunks = [colored.slice(0, split), colored.slice(split)];
    expect(viteAnnounced(chunks.join(""), 1460)).toBe(true);
  }
  expect(viteAnnounced("  ➜  Local:   http://127.0.0.1:1450/\n", 1450)).toBe(true);
});

test.each([
  "  ➜  Local: http://localhost:1461/\n",
  "  ➜  Local: http://localhost:14600/\n",
  "Local:\nhttp://localhost:1460/\n",
  "Local: error\nNetwork: http://localhost:1460/\n",
  "Local: http://foreign.example:1460/\n",
  "Local: http://localhost:1460/extra\n",
  "Local: http://localhost:1460",
])("rejects a different or malformed announcement: %s", (log) => {
  expect(viteAnnounced(log, 1460)).toBe(false);
});
