// @vitest-environment node
import * as childProcess from "node:child_process";
import { EventEmitter } from "node:events";
import {
  closeSync,
  constants,
  existsSync,
  fstatSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  renameSync,
  rmdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createServer as createHttpServer } from "node:http";
import { tmpdir } from "node:os";
import { resolve } from "node:path";
import { runInNewContext } from "node:vm";
import type { BrowserContext, FullConfig } from "@playwright/test";
import globalSetup from "../e2e/global-setup";
import { test as fixtureTest, Stack } from "../e2e/support";
import { type Site, withSite } from "../e2e/vite-readiness";
import { endpoints, ViteCache, workerLimit } from "../e2e/workers";

const cargo = vi.hoisted(() =>
  vi.fn(() => {
    throw new Error("mocked build");
  }),
);
vi.mock("node:child_process", async (load) => {
  const original = await load<typeof import("node:child_process")>();
  return {
    ...original,
    execFileSync: (program: string, ...args: unknown[]) =>
      program === "cargo" ? cargo() : Reflect.apply(original.execFileSync, null, [program, ...args]),
    spawn: () => {
      throw new Error("unexpected service launch");
    },
  };
});
vi.mock("node:fs", async (load) => {
  const original = await load<typeof import("node:fs")>();
  return { ...original, openSync: vi.fn(original.openSync), closeSync: vi.fn(original.closeSync) };
});
vi.mock("node:http", async (load) => ({ ...(await load<typeof import("node:http")>()), createServer: vi.fn() }));
vi.mock("@playwright/test", () => ({
  defineConfig: (value: unknown) => value,
  test: { extend: (fixtures: unknown) => fixtures },
  expect: vi.fn(),
}));

type Use<T> = (value: T) => Promise<void>;
const fixtures = fixtureTest as unknown as {
  baseURL: (args: object, use: Use<string>, info: { parallelIndex: number }) => Promise<void>;
  viteCache: [(args: object, use: Use<ViteCache>) => Promise<void>, { scope: string }];
  site: [unknown, { scope: string; timeout?: number }];
  stack: (
    args: { viteCache: ViteCache; runtimeEnabled: boolean; site?: Site; context?: BrowserContext },
    use: Use<Stack>,
    info: { parallelIndex: number; attach: () => Promise<void> },
  ) => Promise<void>;
};

beforeEach(() => {
  vi.stubEnv("DEVBOX_VERIFY_WORKERS", "2");
  vi.stubEnv("VITEST_MAX_WORKERS", "2");
  vi.stubGlobal("fetch", vi.fn());
  cargo.mockClear();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

test("file parallelism uses two slots and refuses larger CLI overrides before building", async () => {
  const { default: config } = await import("../playwright.config");
  expect(config.workers).toBe(2);
  expect(config.fullyParallel).toBe(false);
  expect(config.retries).toBe(0);
  expect(config.timeout).toBe(45_000);
  expect(fixtures.site[1]).toEqual({ scope: "worker", timeout: 120_000 });
  expect(config.use?.locale).toBe("ko-KR");
  expect(() => globalSetup({ workers: 3 } as FullConfig)).toThrow(/workers/);
  expect(() => endpoints(2)).toThrow(/worker slot/);
  expect(cargo).not.toHaveBeenCalled();
  expect(() => globalSetup({ workers: 1 } as FullConfig)).toThrow("mocked build");
});

test.each(["DEVBOX_VERIFY_WORKERS", "VITEST_MAX_WORKERS"])("%s bounds the number of slots", (name) => {
  vi.stubEnv(name, "4");
  expect(workerLimit()).toBe(2);
  vi.stubEnv(name, "1");
  expect(workerLimit()).toBe(1);
  expect(() => globalSetup({ workers: 2 } as FullConfig)).toThrow(/workers/);
  expect(() => endpoints(1)).toThrow(/worker slot/);
  expect(cargo).not.toHaveBeenCalled();
});

test("both worker slots ignore parent Git overrides when staging their own fixture", async () => {
  const parent = mkdtempSync(resolve(tmpdir(), "devbox-e2e-parent-"));
  const inherited = {
    GIT_INDEX_FILE: resolve(parent, "index"),
    GIT_CONFIG_GLOBAL: resolve(parent, ".gitconfig"),
    GIT_CONFIG_NOSYSTEM: "0",
    GIT_DIR: resolve(parent, "repo.git"),
    GIT_OBJECT_DIRECTORY: resolve(parent, "objects"),
    GIT_CONFIG_COUNT: "1",
    GIT_CONFIG_KEY_0: "user.name",
    GIT_CONFIG_VALUE_0: "parent",
    DEVBOX_E2E_SENTINEL: "keep",
  };
  const stacks: Stack[] = [];
  const staged: [string | undefined, NodeJS.ProcessEnv][] = [];
  const gitEnv = (env: NodeJS.ProcessEnv) =>
    Object.fromEntries(Object.entries(env).filter(([key]) => key.startsWith("GIT_")));
  const owned = (home: string) => ({ GIT_CONFIG_GLOBAL: resolve(home, ".gitconfig"), GIT_CONFIG_NOSYSTEM: "1" });
  try {
    for (const key of Object.keys(process.env)) if (key.startsWith("GIT_")) vi.stubEnv(key, undefined);
    for (const [key, value] of Object.entries(inherited)) vi.stubEnv(key, value);
    const run = childProcess.execFileSync;
    vi.spyOn(childProcess, "execFileSync").mockImplementation((program, args, options) => {
      if (program !== "git") return run(program, args, options);
      if (args?.[2] === "add") staged.push([args[1], gitEnv(options?.env ?? process.env)]);
      return Buffer.alloc(0);
    });
    for (const parallelIndex of [0, 1]) stacks.push(new Stack({ parallelIndex }));
    expect(stacks[0]!.home).not.toBe(stacks[1]!.home);
    expect(staged).toStrictEqual(stacks.map(({ home }) => [resolve(home, "projects/gamma"), owned(home)]));
    for (const { env, home } of stacks) {
      expect(gitEnv(env)).toStrictEqual(owned(home));
      expect(env.DEVBOX_E2E_SENTINEL).toBe("keep");
    }
    for (const [key, value] of Object.entries(inherited)) expect(process.env[key]).toBe(value);
  } finally {
    rmSync(parent, { recursive: true, force: true });
    await Promise.all(stacks.map((stack) => stack.close()));
  }
});

function simulateLaunch(stack: Stack, gateway: string, port: number) {
  vi.spyOn(stack, "startDaemon").mockResolvedValue();
  vi.spyOn(stack, "ready").mockImplementation(async (probe) => {
    await probe();
  });
  return vi.spyOn(stack, "start").mockImplementation((name) => {
    stack.logs.set(name, name === "gateway" ? `dev-gateway ${gateway}\n` : `Local: http://127.0.0.1:${port}/\n`);
    return {} as childProcess.ChildProcess;
  });
}

test.each([0, 1])("slot %i keeps the browser, gateway, Vite and its probe together", async (parallelIndex) => {
  const stack = new Stack({ parallelIndex });
  const port = 1460 + parallelIndex * 2;
  const origin = `http://127.0.0.1:${port}`;
  const gateway = `ws://127.0.0.1:${port + 1}/ws?token=${stack.token}`;
  const start = simulateLaunch(stack, gateway, port);
  vi.mocked(fetch).mockResolvedValue(new Response(null, { headers: { "X-Devbox-E2E-Instance": stack.instance } }));
  let cache = "";
  try {
    const use = vi.fn().mockResolvedValue(undefined);
    await fixtures.baseURL({}, use, { parallelIndex });
    expect(use).toHaveBeenCalledExactlyOnceWith(origin);
    expect(stack.gatewayUrl).toBe(gateway);
    await stack.launch();
    expect(start.mock.calls[0]?.[2]).toEqual([
      "dev-gateway",
      "--port",
      String(port + 1),
      "--token",
      stack.token,
      "--origin",
      origin,
    ]);
    const [, , args, env] = start.mock.calls[1]!;
    expect(args).toContain("--strictPort");
    expect(args[args.indexOf("--config") + 1]).toBe("e2e/vite.config.ts");
    expect(args[args.indexOf("--port") + 1]).toBe(String(port));
    expect(args[args.indexOf("--host") + 1]).toBe("127.0.0.1");
    expect(env?.VITE_DEVBOX_WS).toBe(gateway);
    expect(env?.VITE_DEVBOX_INSTANCE).toBe(stack.instance);
    cache = env?.DEVBOX_E2E_VITE_CACHE ?? "";
    expect(cache.startsWith(resolve("node_modules/.vite-e2e-"))).toBe(true);
    expect(existsSync(cache)).toBe(true);
    expect(fetch).toHaveBeenCalledExactlyOnceWith(origin, expect.objectContaining({ redirect: "error" }));
    expect(stack.diagnostics()).not.toContain(stack.token);
  } finally {
    await stack.close();
  }
  expect(existsSync(stack.home)).toBe(false);
  expect(existsSync(cache)).toBe(false);
});

test("a gateway prefix with a different token is rejected before Vite starts", async () => {
  const stack = new Stack();
  const start = simulateLaunch(stack, `${stack.gatewayUrl}a`, 1460);
  try {
    await expect(stack.launch()).rejects.toThrow("Gateway has not bound");
    expect(start).toHaveBeenCalledTimes(1);
    expect(fetch).not.toHaveBeenCalled();
  } finally {
    await stack.close();
  }
});

test("a different slot's Vite announcement cannot start the probe", async () => {
  const stack = new Stack({ parallelIndex: 1 });
  simulateLaunch(stack, stack.gatewayUrl, 1460);
  try {
    await expect(stack.launch()).rejects.toThrow("Vite has not bound");
    expect(fetch).not.toHaveBeenCalled();
  } finally {
    await stack.close();
  }
});

test("a different server returning 200 cannot pass readiness", async () => {
  const stack = new Stack();
  simulateLaunch(stack, stack.gatewayUrl, 1460);
  vi.mocked(fetch).mockResolvedValue(new Response(null, { headers: { "X-Devbox-E2E-Instance": "test-foreign" } }));
  try {
    await expect(stack.launch()).rejects.toThrow("Unexpected Vite instance");
  } finally {
    await stack.close();
  }
});

test("a worker can only clean its own Vite cache after fixture failure", async () => {
  const [worker, options] = fixtures.viteCache;
  expect(options.scope).toBe("worker");
  let cache = "";
  await worker({}, async (outer) => {
    await expect(
      worker({}, async (inner) => {
        cache = inner.path;
        expect(inner.path).not.toBe(outer.path);
        expect(existsSync(inner.path)).toBe(true);
        throw new Error("fixture launch failed");
      }),
    ).rejects.toThrow("fixture launch failed");
    expect(existsSync(cache)).toBe(false);
    expect(existsSync(outer.path)).toBe(true);
    cache = outer.path;
  });
  expect(existsSync(cache)).toBe(false);
});

test("only dependencies carry over between fixtures on the same worker", async () => {
  const [worker] = fixtures.viteCache;
  await worker({}, async (viteCache) => {
    const first = new Stack({ viteCache });
    const second = new Stack({ viteCache });
    try {
      expect(second.token).not.toBe(first.token);
      expect(second.instance).not.toBe(first.instance);
      expect(second.home).not.toBe(first.home);
      for (const stack of [first, second]) {
        const start = simulateLaunch(stack, stack.gatewayUrl, 1460);
        vi.mocked(fetch).mockResolvedValue(
          new Response(null, { headers: { "X-Devbox-E2E-Instance": stack.instance } }),
        );
        await stack.launch();
        const env = start.mock.calls[1]?.[3];
        expect(env?.DEVBOX_E2E_VITE_CACHE).toBe(viteCache.path);
        expect(env?.VITE_DEVBOX_WS).toBe(stack.gatewayUrl);
        expect(env?.VITE_DEVBOX_INSTANCE).toBe(stack.instance);
        await stack.close();
        expect(existsSync(viteCache.path)).toBe(true);
      }
    } finally {
      await Promise.all([first.close(), second.close()]);
    }
  });
});

test("the dedicated Vite configuration keeps the app setup and identifies the current server", async () => {
  const cache = new ViteCache();
  try {
    vi.stubEnv("DEVBOX_E2E_VITE_CACHE", cache.path);
    vi.stubEnv("VITE_DEVBOX_INSTANCE", "test-owned");
    const { default: vite } = await import("../e2e/vite.config");
    expect(vite.cacheDir).toBe(cache.path);
    expect(vite.server?.headers).toEqual({ "X-Devbox-E2E-Instance": "test-owned" });
    expect(vite.server?.strictPort).toBe(true);
    expect(vite.define?.__APP_VERSION__).toBeTruthy();
  } finally {
    cache.close();
  }
});

test("a replacement Vite cache is neither used nor removed", async () => {
  const cache = new ViteCache();
  const stack = new Stack({ viteCache: cache });
  const start = simulateLaunch(stack, stack.gatewayUrl, 1460);
  vi.mocked(fetch).mockResolvedValue(new Response(null, { headers: { "X-Devbox-E2E-Instance": stack.instance } }));
  const moved = cache.path + "-moved";
  renameSync(cache.path, moved);
  mkdirSync(cache.path);
  try {
    await expect(stack.launch()).rejects.toThrow(/replaced/);
    expect(start.mock.calls.some(([name]) => name === "vite")).toBe(false);
    expect(() => cache.close()).toThrow(/replaced/);
    expect(existsSync(cache.path)).toBe(true);
  } finally {
    await stack.close();
    rmSync(moved, { recursive: true });
    rmSync(cache.path, { recursive: true });
  }
});

test("recreating a deleted empty Vite cache cannot recycle its identity", () => {
  const cache = new ViteCache();
  const marker = resolve(cache.path, "replacement");
  try {
    rmdirSync(cache.path);
    mkdirSync(cache.path);
    writeFileSync(marker, "unowned", { flag: "wx" });
    expect.soft(() => cache.ownedPath()).toThrow(/replaced/);
    expect.soft(() => cache.close()).toThrow(/replaced/);
    expect(existsSync(marker)).toBe(true);
  } finally {
    rmSync(cache.path, { recursive: true, force: true });
  }
});

test.each(["remove", "preserve", "missing"])("the Vite cache closes its descriptor once on %s", (mode) => {
  vi.mocked(openSync).mockClear();
  vi.mocked(closeSync).mockClear();
  const cache = new ViteCache();
  try {
    expect(openSync).toHaveBeenCalledExactlyOnceWith(
      cache.path,
      constants.O_RDONLY | constants.O_DIRECTORY | constants.O_NOFOLLOW,
    );
    const descriptor = vi.mocked(openSync).mock.results[0]!.value;
    expect(fstatSync(descriptor).isDirectory()).toBe(true);
    cache.preserve = mode === "preserve";
    if (mode === "missing") {
      rmdirSync(cache.path);
      expect(() => cache.close()).toThrow(/ENOENT/);
    } else cache.close();
    expect(existsSync(cache.path)).toBe(cache.preserve);
    cache.close();
    expect(closeSync).toHaveBeenCalledExactlyOnceWith(descriptor);
    expect(() => cache.ownedPath()).toThrow(/closed/);
  } finally {
    rmSync(cache.path, { recursive: true, force: true });
  }
});

test("failed standalone fixture cleanup releases the cache descriptor while preserving evidence", async () => {
  const stack = new Stack();
  const ownedPath = vi.spyOn(ViteCache.prototype, "ownedPath");
  simulateLaunch(stack, stack.gatewayUrl, 1460);
  vi.mocked(fetch).mockResolvedValue(new Response(null, { headers: { "X-Devbox-E2E-Instance": stack.instance } }));
  await stack.launch();
  const path = ownedPath.mock.results[0]!.value;
  vi.spyOn(stack.tmux, "capture").mockImplementationOnce(() => {
    throw new Error("simulated cleanup failure");
  });
  vi.mocked(closeSync).mockClear();
  try {
    await expect(stack.close()).rejects.toThrow("simulated cleanup failure");
    expect(existsSync(path)).toBe(true);
    expect(closeSync).toHaveBeenCalledOnce();
  } finally {
    rmSync(path, { recursive: true, force: true });
    rmSync(stack.home, { recursive: true, force: true });
  }
});

test("occupied ports fail startup and close the fixture before exposing it to a test", async () => {
  const use = vi.fn();
  const attach = vi.fn().mockResolvedValue(undefined);
  let home = "";
  vi.spyOn(Stack.prototype, "startDaemon").mockResolvedValue();
  vi.spyOn(Stack.prototype, "start").mockImplementation(function (this: Stack) {
    home = this.home;
    const child = { exitCode: 1, signalCode: null } as childProcess.ChildProcess;
    this.children.push(child);
    return child;
  });
  await fixtures.viteCache[0]({}, async (viteCache) => {
    await expect(
      fixtures.stack({ runtimeEnabled: false, viteCache }, use, { parallelIndex: 1, attach }),
    ).rejects.toThrow("Child exited");
    expect(existsSync(viteCache.path)).toBe(true);
  });
  expect(home).not.toBe("");
  expect(existsSync(home)).toBe(false);
  expect(use).not.toHaveBeenCalled();
  expect(fetch).not.toHaveBeenCalled();
  expect(attach).toHaveBeenCalledOnce();
});

function siteServer() {
  const web = endpoints(1);
  const events = new EventEmitter();
  const listen = vi.fn(() => queueMicrotask(() => events.emit("listening")));
  const stop = vi.fn((done: (error?: Error) => void) => done());
  const address = vi.fn(() => ({ address: web.host, port: web.port }));
  const listener = Object.assign(events, { listen, close: stop, address, listening: true });
  vi.mocked(createHttpServer).mockReturnValue(listener as unknown as ReturnType<typeof createHttpServer>);
  const probe = "/src/workbench/open.ts";
  const files = new Map([
    ["/index.html", Buffer.from("<html>app</html>")],
    ["/assets/abc.js", Buffer.from("export const x = 1")],
    [probe, Buffer.from('export * from "/assets/abc.js";')],
  ]);
  const reply = (url = probe, method = "GET", host = "127.0.0.1:1462", mode = "navigate") => {
    let init: ResponseInit = {};
    let out: Response | undefined;
    const response = {
      writeHead(status: number, headers: HeadersInit) {
        init = { status, headers };
        return response;
      },
      end(bytes?: Buffer) {
        out = new Response(bytes && new Uint8Array(bytes), init);
      },
    };
    listener.emit("request", { url, method, headers: { host, "sec-fetch-mode": mode } }, response);
    return out!;
  };
  return { web, files, listen, address, reply, listener, stop, probe };
}

test("the Playwright worker owns signal handling and closes the listener and its sockets on interruption", async () => {
  const server = siteServer();
  const cache = new ViteCache();
  const destroy = vi.fn();
  try {
    await expect(
      withSite(cache, server.web, server.files, async () => {
        expect(server.listen).toHaveBeenCalledWith({ host: server.web.host, port: server.web.port, exclusive: true });
        server.listener.emit("connection", Object.assign(new EventEmitter(), { destroy }));
        throw new Error("worker interrupted");
      }),
    ).rejects.toThrow("worker interrupted");
    expect(destroy).toHaveBeenCalledOnce();
    expect(server.stop).toHaveBeenCalledOnce();
  } finally {
    cache.close();
  }
});

test("a worker that fails to bind its slot never exposes a stack or closes a foreign listener", async () => {
  const server = siteServer();
  server.listener.listening = false;
  server.listen.mockImplementation(() => queueMicrotask(() => server.listener.emit("error", new Error("occupied"))));
  const cache = new ViteCache();
  const expose = vi.fn();
  try {
    await expect(withSite(cache, server.web, server.files, expose)).rejects.toThrow("occupied");
    expect(expose).not.toHaveBeenCalled();
    expect(server.stop).not.toHaveBeenCalled();
  } finally {
    cache.close();
  }
});

test("the app listener only exposes generated assets, import aliases and page navigations", async () => {
  const { web, files, reply } = siteServer();
  const cache = new ViteCache();
  try {
    await withSite(cache, web, files, async () => {
      const popout = "/popout/note/" + encodeURIComponent("폴더/일지.md");
      for (const path of [
        "/",
        "/notes?gateway=fixture",
        "/settings",
        "/index.html",
        "/popout/note/Page.md",
        popout,
        "/popout/code/" + encodeURIComponent("src/names with spaces.ts:34"),
      ]) {
        expect(await reply(path).text()).toBe("<html>app</html>");
      }
      expect(await reply("/assets/abc.js").text()).toBe("export const x = 1");
      expect(await reply().text()).toBe('export * from "/assets/abc.js";');
      expect(await reply("/assets/abc.js", "HEAD").text()).toBe("");
      expect(reply("/notes", "POST").status).toBe(403);
      expect(reply("/", "GET", "localhost:1460").status).toBe(403);
      for (const path of ["/src/main.tsx", "/@vite/client", "/manifest.json", "/assets/../.env", "/assets/missing.js"])
        expect(reply(path).status).toBe(404);
      expect(reply("/notes", "GET", undefined, "cors").status).toBe(404);
      expect(reply(popout, "GET", undefined, "cors").status).toBe(404);
      expect(reply("/popout/note/extra/Page.md").status).toBe(404);
      expect(reply("/assets/unknown.js", "GET", undefined, "cors").status).toBe(404);
    });
  } finally {
    cache.close();
  }
});

test("only each stack's origin and its initial about:blank popouts get the browser bindings", async () => {
  const server = siteServer();
  const cache = new ViteCache();
  try {
    await withSite(cache, server.web, server.files, async (site) => {
      expect(server.listen).toHaveBeenCalledOnce();
      vi.mocked(fetch).mockImplementation(async () => server.reply());
      const seen = new Set<string>();
      for (let turn = 0; turn < 2; turn++) {
        const stack = new Stack({ parallelIndex: 1, viteCache: cache });
        const start = simulateLaunch(stack, stack.gatewayUrl, server.web.port);
        const addInitScript = vi.fn();
        try {
          await stack.launch(site);
          await stack.bindContext({ addInitScript } as unknown as BrowserContext);
          expect(start.mock.calls.map(([name]) => name)).toEqual(["gateway"]);
          expect(fetch).toHaveBeenLastCalledWith(
            server.web.origin + server.probe,
            expect.objectContaining({ redirect: "error" }),
          );
          const [install, data] = addInitScript.mock.calls[0]!;
          const script = "(" + install.toString() + ")(" + JSON.stringify(data) + ")";
          for (const origin of [server.web.origin, endpoints(0).origin, "https://unrelated.invalid", "null"]) {
            for (const address of [origin, "null", server.web.origin]) {
              const page = { origin, location: { origin: address } };
              runInNewContext(script, page);
              const bound = origin === server.web.origin;
              expect(Reflect.get(page, "__devboxInstance")).toBe(bound ? stack.instance : undefined);
              expect(Reflect.get(page, "__devboxGateway")).toBe(bound ? stack.gatewayUrl : undefined);
            }
          }
          for (const value of [stack.instance, stack.token]) {
            expect(seen.has(value)).toBe(false);
            seen.add(value);
            for (const bytes of server.files.values()) expect(bytes.includes(value)).toBe(false);
          }
        } finally {
          await stack.close();
        }
      }
      expect(server.stop).not.toHaveBeenCalled();
    });
    expect(server.stop).toHaveBeenCalledOnce();
  } finally {
    cache.close();
  }
});

test.each(["wrong port", "wrong body", "foreign identity", "HTML fallback"])(
  "the worker rejects %s and closes its own server",
  async (problem) => {
    const server = siteServer();
    const cache = new ViteCache();
    if (problem === "wrong port") server.address.mockReturnValue({ address: server.web.host, port: 1460 });
    vi.mocked(fetch).mockImplementation(async () => {
      const reply = server.reply();
      if (problem === "wrong body") return new Response("wrong", { headers: reply.headers });
      if (problem === "foreign identity") reply.headers.set("X-Devbox-E2E-Site", "foreign");
      if (problem === "HTML fallback") reply.headers.set("Content-Type", "text/html");
      return reply;
    });
    const expose = vi.fn();
    try {
      await expect(
        withSite(cache, server.web, server.files, async (site) => {
          await site.probe(server.web);
          expose();
        }),
      ).rejects.toThrow();
      expect(expose).not.toHaveBeenCalled();
      expect(server.stop).toHaveBeenCalledOnce();
    } finally {
      cache.close();
    }
  },
);

test("a failed stack releases its own browser script before the next test", async () => {
  const cache = new ViteCache();
  vi.spyOn(Stack.prototype, "startDaemon").mockResolvedValue();
  vi.spyOn(Stack.prototype, "start").mockImplementation(function (this: Stack) {
    this.logs.set("gateway", "dev-gateway " + this.gatewayUrl);
    return {} as childProcess.ChildProcess;
  });
  const dispose = vi.fn().mockResolvedValue(undefined);
  const site = { probe: vi.fn().mockResolvedValue(undefined), bind: vi.fn().mockResolvedValue({ dispose }) };
  const context = {} as BrowserContext;
  try {
    await expect(
      fixtures.stack(
        { site, runtimeEnabled: false, viteCache: cache, context },
        async (stack) => {
          expect(site.bind).toHaveBeenCalledExactlyOnceWith(context, stack.instance, stack.gatewayUrl);
          expect(dispose).not.toHaveBeenCalled();
          throw new Error("interrupted test");
        },
        { parallelIndex: 0, attach: vi.fn() },
      ),
    ).rejects.toThrow("interrupted test");
    expect(dispose).toHaveBeenCalledOnce();
  } finally {
    cache.close();
  }
});
