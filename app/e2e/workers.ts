import { closeSync, constants, fstatSync, lstatSync, mkdtempSync, openSync, rmSync } from "node:fs";
import { resolve } from "node:path";

export function workerLimit() {
  const limit = Math.min(
    2,
    Number(process.env.DEVBOX_VERIFY_WORKERS ?? 2),
    Number(process.env.VITEST_MAX_WORKERS ?? 2),
  );
  if (!Number.isInteger(limit) || limit < 1) throw new Error("Invalid E2E worker budget");
  return limit;
}

export function endpoints(parallelIndex: number) {
  // Slot numbers survive worker restarts. Never allocate another pair on a collision.
  if (!Number.isInteger(parallelIndex) || parallelIndex < 0 || parallelIndex >= workerLimit())
    throw new Error("Unexpected E2E worker slot");
  const host = "127.0.0.1";
  const port = 1460 + parallelIndex * 2;
  return { host, port, origin: `http://${host}:${port}`, gatewayPort: port + 1 };
}

/** Only prebundled dependencies survive between tests in this worker. */
export class ViteCache {
  readonly path = mkdtempSync(resolve("node_modules/.vite-e2e-"));
  // A deleted directory's inode can be reused immediately unless we keep it open.
  private descriptor: number | undefined = openSync(
    this.path,
    constants.O_RDONLY | constants.O_DIRECTORY | constants.O_NOFOLLOW,
  );
  preserve = false;

  ownedPath() {
    if (this.descriptor === undefined) throw new Error("E2E cache is closed");
    const original = fstatSync(this.descriptor, { bigint: true });
    const current = lstatSync(this.path, { bigint: true });
    if (!current.isDirectory() || current.dev !== original.dev || current.ino !== original.ino)
      throw new Error("Preserving replaced E2E cache");
    return this.path;
  }

  close() {
    const descriptor = this.descriptor;
    if (descriptor === undefined) return;
    try {
      if (!this.preserve) rmSync(this.ownedPath(), { recursive: true });
    } finally {
      this.descriptor = undefined;
      closeSync(descriptor);
    }
  }
}
