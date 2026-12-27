import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { createServer as createHttpServer } from "node:http";
import type { Socket } from "node:net";
import { resolve } from "node:path";
import { stripVTControlCharacters } from "node:util";
import type { BrowserContext } from "@playwright/test";
import type { InlineConfig, ViteDevServer } from "vite";
import type { Stack } from "./support";
import type { endpoints, ViteCache } from "./workers";

type Web = ReturnType<typeof endpoints>;

export function viteAnnounced(log: string, port: number): boolean {
  // Strip after aggregation: a stream chunk may end halfway through an escape sequence.
  const plain = stripVTControlCharacters(log);
  return new RegExp(
    `^[\\t ]*(?:➜[\\t ]*)?Local:[\\t ]+http://(?:localhost|127\\.0\\.0\\.1):${port}/[\\t ]*\\r?$`,
    "m",
  ).test(plain);
}

/** Measurements use their original production preview. A standalone Stack
 * also keeps its own process and instance-specific Vite environment. */
export async function privateSite(stack: Stack, web: Web, cache: ViteCache, preview: boolean) {
  stack.start(
    "vite",
    process.execPath,
    [
      resolve("node_modules/vite/bin/vite.js"),
      ...(preview ? ["preview"] : []),
      "--config",
      "e2e/vite.config.ts",
      "--host",
      web.host,
      "--port",
      String(web.port),
      "--strictPort",
    ],
    {
      ...stack.env,
      DEVBOX_E2E_VITE_CACHE: cache.ownedPath(),
      VITE_DEVBOX_INSTANCE: stack.instance,
      VITE_DEVBOX_WS: stack.gatewayUrl,
    },
  );
  await stack.ready(async () => {
    if (!viteAnnounced(stack.logs.get("vite") ?? "", web.port)) throw new Error("Vite has not bound");
    const response = await fetch(web.origin, { signal: AbortSignal.timeout(1_000), redirect: "error" });
    if (!response.ok) throw new Error(`Vite status ${response.status}`);
    if (response.headers.get("X-Devbox-E2E-Instance") !== stack.instance) throw new Error("Unexpected Vite instance");
  });
}

const entry = "/src/main.tsx";
const header = "X-Devbox-E2E-Site";
const instance = "globalThis.__devboxInstance";
const gateway = "globalThis.__devboxGateway";

export interface Site {
  probe(web: Web): Promise<void>;
  bind(context: BrowserContext, instance: string, gateway: string): ReturnType<BrowserContext["addInitScript"]>;
}

/** Reuse Vite's transformed modules and watcher, never a browser context or a
 * daemon. Tests that dynamically import /src/ need the same module graph as App. */
export async function withSite(
  cache: ViteCache,
  web: Web,
  create: (options: InlineConfig) => Promise<ViteDevServer>,
  use: (site: Site) => Promise<void>,
) {
  const owner = randomUUID();
  // Vite's standalone server installs SIGTERM and stdin-end handlers that
  // exit the whole process. Playwright must finish the per-test stack first.
  const listener = createHttpServer();
  const sockets = new Set<Socket>();
  listener.on("connection", (socket) => {
    sockets.add(socket);
    socket.once("close", () => sockets.delete(socket));
  });
  const stopListener = async () => {
    if (!listener.listening) return;
    const closed = new Promise<void>((done, reject) => listener.close((error) => (error ? reject(error) : done())));
    for (const socket of sockets) socket.destroy();
    await closed;
  };
  const server = await create({
    configFile: resolve("vite.config.ts"),
    cacheDir: cache.ownedPath(),
    server: {
      host: web.host,
      port: web.port,
      strictPort: true,
      middlewareMode: true,
      // Also bind hot updates to this worker's port. Middleware mode would
      // otherwise start a second WebSocket listener shared by all workers.
      hmr: { server: listener },
      headers: { [header]: owner },
    },
    // Vite resolves these expressions in the page. Neither fixture value
    // enters the worker environment, the server, or the module cache.
    define: { "import.meta.env.VITE_DEVBOX_INSTANCE": instance, "import.meta.env.VITE_DEVBOX_WS": gateway },
  });
  try {
    listener.on("request", server.middlewares);
    const bound = once(listener, "listening");
    listener.listen({ host: web.host, port: web.port, exclusive: true });
    await bound;
    const client = server.environments.client;
    if (!(await client.transformRequest(entry))?.code) throw new Error("Missing Vite entry module");
    await client.waitForRequestsIdle();
    const app = await client.transformRequest("/src/App.tsx");
    if (!app?.code.includes(instance) || !app.code.includes(gateway)) throw new Error("Unbound Vite application");

    await use({
      async probe(slot) {
        cache.ownedPath();
        const address = listener.address();
        if (
          slot.origin !== web.origin ||
          !address ||
          typeof address === "string" ||
          address.address !== web.host ||
          address.port !== web.port
        )
          throw new Error("Unexpected Vite listener");
        const response = await fetch(web.origin + entry, { signal: AbortSignal.timeout(1_000), redirect: "error" });
        if (
          !response.ok ||
          response.headers.get(header) !== owner ||
          !response.headers.get("Content-Type")?.includes("javascript") ||
          !(await response.text()).trim()
        )
          throw new Error("Unexpected Vite entry module");
      },
      bind(context, instance, gateway) {
        // Runs before app modules on every page, including reloads and popouts.
        return context.addInitScript(
          ({ origin, instance, gateway }) => {
            if (location.origin !== origin) return;
            Object.defineProperties(globalThis, {
              __devboxInstance: { value: instance },
              __devboxGateway: { value: gateway },
            });
          },
          { origin: web.origin, instance, gateway },
        );
      },
    });
  } finally {
    const closed = await Promise.allSettled([stopListener(), server.close()]);
    const failure = closed.find((result) => result.status === "rejected");
    if (failure) {
      cache.preserve = true;
      throw failure.reason;
    }
  }
}
