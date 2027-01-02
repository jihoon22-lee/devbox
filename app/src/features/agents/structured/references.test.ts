import type { RpcClient } from "../../../rpc/client";
import { openTarget } from "../../../workbench/open";
import { openReference } from "./references";

vi.mock("../../../shell/mainWindow", () => ({ mainWindow: () => true }));
vi.mock("../../../workbench/open", () => ({ openTarget: vi.fn(() => true) }));
const source = { id: "origin", generation: 1, workdir: "/repo" };
function stub() {
  const call = vi.fn();
  return {
    call,
    client: { call, state: "ready", welcomeCount: 4 } as unknown as RpcClient,
    files: { inside: (p: string) => (p === "src/app.rs" ? p : undefined), open: vi.fn(() => true) },
  };
}
beforeEach(() => vi.clearAllMocks());

test("file references check the work folder, line and actual tab admission before closing a card", async () => {
  const { call, client, files } = stub();
  const read = (value = "src/app.rs") =>
    openReference(client, files, source, { kind: "reference", target: "file", value, line: 2 }, () => true);
  expect(await read("../elsewhere")).toBe(false);
  expect(call).not.toHaveBeenCalled();
  call.mockResolvedValueOnce({ id: "v1", path: "/other" });
  expect(await read()).toBe(false);
  call.mockResolvedValueOnce({ id: "v1", path: "/repo" }).mockResolvedValueOnce({ text: "one", unreadable: null });
  expect(await read()).toBe(false);
  expect(files.open).not.toHaveBeenCalled();
  for (const accepted of [false, true]) {
    files.open.mockReturnValueOnce(accepted);
    call
      .mockResolvedValueOnce({ id: "v1", path: "/repo" })
      .mockResolvedValueOnce({ text: "one\ntwo", unreadable: null });
    expect(await read()).toBe(accepted);
    expect(files.open).toHaveBeenLastCalledWith("src/app.rs", 2);
  }
});

test("task and run references resolve exact IDs and never navigate after the reader leaves", async () => {
  const { call, client, files } = stub();
  const view = (target: "task" | "run") =>
    openReference(client, files, source, { kind: "reference", target, value: "x" }, () => true);
  call.mockResolvedValueOnce({ id: "y" }).mockResolvedValueOnce({ run: { id: "y" } });
  expect(await view("task")).toBe(false);
  expect(await view("run")).toBe(false);
  const delayed = view("task");
  client.welcomeCount++;
  expect(await delayed).toBe(false);
  expect(openTarget).not.toHaveBeenCalled();
  call.mockResolvedValueOnce({ id: "x" }).mockResolvedValueOnce({ run: { id: "x" } });
  expect(await view("task")).toBe(true);
  expect(openTarget).toHaveBeenCalledWith({ kind: "agent", id: "x" });
  expect(await view("run")).toBe(true);
  expect(openTarget).toHaveBeenLastCalledWith({ kind: "run", id: "x" });
});
