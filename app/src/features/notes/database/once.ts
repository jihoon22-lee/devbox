import { type RpcClient, RpcError } from "../../../rpc/client";

type Checked<T> = { done: T } | { absent: true } | { unsure: true };

async function ready(client: RpcClient, signal?: AbortSignal) {
  if (client.state === "ready" || signal?.aborted) return;
  await new Promise<void>((resolve) => {
    const finish = () => {
      off();
      signal?.removeEventListener("abort", finish);
      resolve();
    };
    const off = client.onState((state) => {
      if (state === "ready") finish();
    });
    signal?.addEventListener("abort", finish);
  });
}

/** Subscribe before asking so a scan finishing during the read cannot be missed. */
export async function checkOnce<T>(
  client: RpcClient,
  check: () => Promise<T | null>,
  signal?: AbortSignal,
): Promise<Checked<T>> {
  if (signal?.aborted) return { unsure: true };
  let finish!: () => void;
  const scanned = new Promise<void>((resolve) => {
    finish = resolve;
  });
  signal?.addEventListener("abort", finish);
  const off = client.subscribe(
    "notes.changed",
    (_, event) => {
      if (event.databases) finish();
    },
    finish,
  );
  try {
    let value: T | null;
    try {
      value = await check();
    } catch (error) {
      if (!(error instanceof RpcError && error.code === "notes.scanning")) return { unsure: true };
      await scanned;
      if (signal?.aborted) return { unsure: true };
      value = await check();
    }
    return value === null ? { absent: true } : { done: value };
  } catch {
    return { unsure: true };
  } finally {
    signal?.removeEventListener("abort", finish);
    off();
  }
}

export async function once<T>(
  client: RpcClient,
  send: () => Promise<T>,
  check: () => Promise<T | null>,
  signal?: AbortSignal,
): Promise<Checked<T> | { refused: RpcError }> {
  try {
    return { done: await send() };
  } catch (error) {
    if (!(error instanceof RpcError)) return { unsure: true };
    if (error.code === "connection_lost") await ready(client, signal);
    else if (error.code !== "internal" && error.code !== "result_unknown") return { refused: error };
    return checkOnce(client, check, signal);
  }
}
