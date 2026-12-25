import { invoke } from "@tauri-apps/api/core";
import { renderHook } from "@testing-library/react";
import type { RpcClient } from "../../rpc/client";
import { useLogLocationOpener } from "./openLogLocation";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(undefined) }));

test("in an external editor a late first answer opens nothing over the last click", async () => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
  const answers: ((value: unknown) => void)[] = [];
  const call = vi.fn(() => new Promise((resolve) => answers.push(resolve)));
  const { result } = renderHook(() => useLogLocationOpener({ call } as unknown as RpcClient, "vscode"));
  const at = (path: string) => ({ path, line: 1, source: { kind: "run" as const, runId: "r" } });
  try {
    const first = result.current(at("a.ts"));
    const last = result.current(at("b.ts"));
    answers[1]?.({ path: "/owned/b.ts", line: 1, column: 1 });
    await last;
    answers[0]?.({ path: "/owned/a.ts", line: 1, column: 1 });
    await first;
    expect(vi.mocked(invoke)).toHaveBeenCalledExactlyOnceWith("open_file_location", {
      editor: "vscode",
      path: "/owned/b.ts",
      line: 1,
      column: 1,
    });
  } finally {
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  }
});
