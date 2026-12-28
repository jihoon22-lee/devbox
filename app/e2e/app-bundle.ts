/** One Vite build per Playwright run. No per-test identity or gateway belongs in this tree. */
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { lstatSync, readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { Manifest } from "vite";
import { ViteCache } from "./workers";

/** Browser imports in note-views, noteLook, reconnect and folder-view. */
export const modules = [
  "src/workbench/open.ts",
  "src/features/documents/editorStates.ts",
  "src/rpc/client.ts",
  "src/rpc/transport-ws.ts",
];

export const bindings = {
  "import.meta.env.VITE_DEVBOX_INSTANCE": "globalThis.__devboxInstance",
  "import.meta.env.VITE_DEVBOX_WS": "globalThis.__devboxGateway",
};

export type AppFiles = ReadonlyMap<string, Buffer>;

function verifyPage(index: Buffer, manifest: Manifest, files: AppFiles) {
  // Vite can inline an import-only entry as several module scripts. In
  // that case there is no separate manifest entry for index.html.
  const emitted = new Map<string, Manifest[string]>();
  for (const chunk of Object.values(manifest)) {
    emitted.set("/" + chunk.file, chunk);
    for (const name of [chunk.file, ...(chunk.css ?? []), ...(chunk.assets ?? [])]) {
      const url = "/" + name;
      if (!files.has(url)) throw new Error("Missing E2E build asset: " + name);
    }
    for (const dependency of [...(chunk.imports ?? []), ...(chunk.dynamicImports ?? [])])
      if (!Object.hasOwn(manifest, dependency)) throw new Error("Missing E2E import: " + dependency);
  }
  const html = index.toString();
  const scripts = Array.from(html.matchAll(/<script\b[^>]*\ssrc="([^"]+)"/g), (match) => match[1]!);
  const links = Array.from(html.matchAll(/<link\b[^>]*\shref="([^"]+)"/g), (match) => match[1]!);
  if (
    !scripts.length ||
    scripts.some((url) => !url.endsWith(".js") || !emitted.has(url) || !files.get(url)?.length) ||
    links.some((url) => !files.has(url))
  )
    throw new Error("Wrong E2E index");
  const primary = manifest["index.html"];
  if (
    primary?.file.endsWith(".js") &&
    (!primary.isEntry || primary.src !== "index.html" || !scripts.includes("/" + primary.file))
  )
    throw new Error("Wrong E2E entry");
  // Both values must be available to the first mount. An unused or lazy
  // chunk containing the same strings does not establish that.
  const expressions = new Set(Object.values(bindings));
  const reachable = new Set(scripts);
  for (const url of reachable) {
    const body = files.get(url)!;
    for (const expression of expressions) if (body.includes(expression)) expressions.delete(expression);
    for (const key of emitted.get(url)!.imports ?? []) reachable.add("/" + manifest[key]!.file);
  }
  if (expressions.size) throw new Error("Unbound E2E application");
}

function readSite(cache: string) {
  const site = join(cache, "site");
  const assets = join(site, "assets");
  if (![cache, site, assets].every((directory) => lstatSync(directory).isDirectory()))
    throw new Error("Unexpected E2E build directory");

  const hash = createHash("sha256");
  const read = (name: string) => {
    const path = join(site, name);
    if (!lstatSync(path).isFile()) throw new Error("Unexpected E2E build entry");
    const body = readFileSync(path);
    hash.update(JSON.stringify([name, body.length])).update(body);
    return body;
  };
  const manifest: Manifest = JSON.parse(read("manifest.json").toString());
  const index = read("index.html");
  const files = new Map([["/index.html", index]]);
  // A worker emitted by Vite need not have its own manifest key. Include all
  // generated assets from this otherwise empty, private output directory.
  for (const name of readdirSync(assets).sort()) {
    const body = read("assets/" + name);
    files.set("/assets/" + name, body);
  }
  const entry = (src: string) => {
    const target = manifest[src];
    const url = "/" + target?.file;
    if (!target?.isEntry || target.src !== src || !url.endsWith(".js") || !files.get(url)?.length)
      throw new Error("Missing E2E application entry: " + src);
    return url;
  };
  verifyPage(index, manifest, files);
  for (const src of modules) {
    // Import the very same URL used by App. Serving a second copy of that JS
    // under /src would create a second editor registry or workbench store.
    files.set("/" + src, Buffer.from("export * from " + JSON.stringify(entry(src)) + ";\n"));
  }
  return { files, digest: hash.digest("hex") };
}

export function prepareApp() {
  const cache = new ViteCache();
  const previous = process.env.DEVBOX_E2E_APP;
  try {
    const path = cache.ownedPath();
    const env: NodeJS.ProcessEnv = { ...process.env, DEVBOX_E2E_VITE_CACHE: path };
    delete env.VITE_DEVBOX_INSTANCE;
    delete env.VITE_DEVBOX_WS;
    delete env.DEVBOX_E2E_APP;
    execFileSync(
      process.execPath,
      [resolve("node_modules/vite/bin/vite.js"), "build", "--config", "e2e/app.config.ts"],
      {
        env,
        stdio: "inherit",
      },
    );
    const { digest } = readSite(cache.ownedPath());
    process.env.DEVBOX_E2E_APP = JSON.stringify({ path, digest });
    return () => {
      if (previous === undefined) delete process.env.DEVBOX_E2E_APP;
      else process.env.DEVBOX_E2E_APP = previous;
      cache.close();
    };
  } catch (error) {
    cache.close();
    throw error;
  }
}

/** Snapshot once in each worker, including restarted workers. No URL is ever a filesystem path. */
export function appFiles(): AppFiles {
  const prepared = process.env.DEVBOX_E2E_APP;
  if (!prepared) throw new Error("Missing E2E application build");
  const { path, digest } = JSON.parse(prepared);
  const current = readSite(path);
  if (current.digest !== digest) throw new Error("Replaced E2E application build");
  return current.files;
}
