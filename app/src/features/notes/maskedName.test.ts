import { expect, test, vi } from "vitest";
import type { RpcClient } from "../../rpc/client";
import { maskedName } from "./maskedName";

/** A daemon with the stored values `a  b` and `c d`. */
function daemon() {
  const call = vi.fn(async (_: string, { text }: { text: string }) => ({
    text: text.replaceAll("a  b", "[REDACTED]").replaceAll("c d", "[REDACTED]"),
  }));
  return { call, client: { call } as unknown as RpcClient };
}

test("a name is masked as it came and as the one line it becomes in the note", async () => {
  const { call, client } = daemon();
  expect(await maskedName(client, "a  b 고치기")).toBe("[REDACTED] 고치기");
  expect(call).toHaveBeenCalledTimes(1);
  expect(await maskedName(client, "c  d\t고치기")).toBe("[REDACTED] 고치기");
  expect(await maskedName(client, "c\u0007d")).toBe("[REDACTED]");
});
