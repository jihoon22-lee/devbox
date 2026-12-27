import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { createServer as createHttpServer } from "node:http";
import type { Socket } from "node:net";
import { extname, resolve } from "node:path";
import { stripVTControlCharacters } from "node:util";
import type { BrowserContext } from "@playwright/test";
import { type AppFiles, modules } from "./app-bundle";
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

const entry = "/" + modules[0];
const header = "X-Devbox-E2E-Site";
const types: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".ts": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".woff2": "font/woff2",
  ".woff": "font/woff",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".wasm": "application/wasm",
};

export interface Site {
  probe(web: Web): Promise<void>;
  bind(context: BrowserContext, instance: string, gateway: string): ReturnType<BrowserContext["addInitScript"]>;
}

/** A worker owns only this loopback listener. Playwright keeps control of
 * SIGTERM and can finish per-test fixture cleanup before the worker exits. */
export async function withSite(cache: ViteCache, web: Web, files: AppFiles, use: (site: Site) => Promise<void>) {
  const owner = randomUUID();
  const host = new URL(web.origin).host;
  const expected = files.get(entry)?.toString();
  if (!expected) throw new Error("Missing E2E entry");
  const listener = createHttpServer();
  listener.on("request", (request, response) => {
    if (request.headers.host !== host || (request.method !== "GET" && request.method !== "HEAD")) {
      response.writeHead(403).end();
      return;
    }
    let path = request.url?.split("?", 1)[0] ?? "";
    // Only page navigations get the SPA fallback. A missing asset or module
    // must fail, never return index.html with a successful script status.
    // Note and source keys are single URI-encoded segments. They can
    // include dots, spaces or a folder separator encoded as %2F.
    const page = /^\/[\w/-]+$/.test(path) || /^\/popout\/(?:note|code)\/[^/?#]+$/.test(path);
    if (path === "/" || (request.headers["sec-fetch-mode"] === "navigate" && page)) path = "/index.html";
    const body = files.get(path);
    if (!body) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, {
      [header]: owner,
      "Content-Type": types[extname(path)] ?? "application/octet-stream",
      "Content-Length": body.length,
      "Cache-Control": path.startsWith("/assets/") ? "private, max-age=31536000, immutable" : "no-store",
    });
    response.end(request.method === "HEAD" ? undefined : body);
  });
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
  try {
    const bound = once(listener, "listening");
    listener.listen({ host: web.host, port: web.port, exclusive: true });
    await bound;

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
          (await response.text()) !== expected
        )
          throw new Error("Unexpected Vite entry module");
      },
      bind(context, instance, gateway) {
        return context.addInitScript(
          ({ origin, instance, gateway }) => {
            // Chromium can run this in a popout's initial about:blank.
            // Its Window inherits the opener's origin while location.origin is "null".
            if (globalThis.origin !== origin) return;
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
    try {
      await stopListener();
    } catch (error) {
      cache.preserve = true;
      throw error;
    }
  }
}
