import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { McpViewInput } from "../../../../../rpc/gen/rpc";
import { RpcProvider } from "../../../../../rpc/RpcProvider";
import { ProjectWire } from "../../../../projects/test-wire";
import { ApiBackendProvider } from "../../backend";
import { useApiTabs } from "../../store";
import { FakeBackend } from "../../test-backend";
import { McpPanel } from "../McpPanel";
import type { NativeEvent, WindowAction } from "./native";
import { PROTOCOL } from "./protocol";

const port = vi.hoisted(() => ({
  open: vi.fn(async (_receive: (event: NativeEvent) => void) => {}),
  action: vi.fn(async (_action: WindowAction) => {}),
}));
vi.mock("./native", () => ({ nativeWindow: () => port }));
vi.mock("./link", async (original) => ({ ...(await original<typeof import("./link")>()), supportsViews: () => true }));
afterEach(() => {
  cleanup();
  useApiTabs.getState().reset();
  vi.clearAllMocks();
});
const uri = "ui://dashboard";
const view = "v1";
const html = "<p>untrusted view</p>";
const button = (name: string) => screen.getByRole("button", { name });
const click = async (name: string) => {
  const b = await screen.findByRole("button", { name });
  await waitFor(() => expect(b).toBeEnabled());
  await act(async () => {
    fireEvent.click(b);
  });
};
async function start() {
  const backend = new FakeBackend();
  const wire = new ProjectWire();
  const page = render(
    <RpcProvider client={wire.client}>
      <ApiBackendProvider backend={backend}>
        <McpPanel roots={[]} />
      </ApiBackendProvider>
    </RpcProvider>,
  );
  fireEvent.change(screen.getByLabelText("연결 방식"), { target: { value: "http" } });
  fireEvent.change(screen.getByLabelText("MCP 주소"), { target: { value: "https://tools.example.invalid/mcp" } });
  await click("연결 열기");
  await waitFor(() => expect(backend.mcp).toHaveLength(1));
  const stream = backend.mcp[0]!;
  const calls = () => stream.sent.filter((r) => r.type === "view").map((r) => r.action);
  const next = async (type: McpViewInput["type"]) => {
    await waitFor(() => expect(calls().at(-1)?.type).toBe(type));
    return stream.sent.at(-1)!.id;
  };
  act(() =>
    stream.emit({
      type: "ready",
      serverName: "Owned",
      serverVersion: "1",
      protocolVersion: "2026-07-28",
      capabilitiesJson: "{}",
    }),
  );
  await waitFor(() => expect(stream.sent).toHaveLength(1));
  act(() =>
    stream.emit({
      type: "result",
      id: stream.sent[0]!.id,
      json: JSON.stringify({ tools: [{ name: "draw", _meta: { ui: { resourceUri: uri } } }] }),
    }),
  );
  fireEvent.click(await screen.findByRole("option", { name: "draw" }));
  await click("도구 호출");
  const resultId = stream.sent[1]!.id;
  act(() =>
    stream.emit({ type: "result", id: resultId, json: '{"content":[{"type":"text","text":"original-result"}]}' }),
  );
  expect(await screen.findByText(/original-result/)).toBeVisible();
  expect(port.open).not.toHaveBeenCalled();
  expect(calls()).toEqual([]);
  await click("격리된 앱 열기");
  const id = await next("open");
  expect(calls()).toEqual([{ type: "open", resultId, uri }]);
  act(() =>
    stream.emit({
      type: "view",
      id,
      event: { type: "opened", view, uri, html, tool: "draw", inputJson: "{}", resultJson: '{"content":[]}' },
    }),
  );
  await waitFor(() => expect(port.open).toHaveBeenCalledTimes(1));
  const push = async (method: string, params: unknown = {}, id?: number) => {
    await act(async () =>
      port.open.mock.calls[0]![0]({ type: "message", json: JSON.stringify({ jsonrpc: "2.0", method, params, id }) }),
    );
  };
  const init = async () => {
    await push("ui/notifications/sandbox-proxy-ready");
    await push(
      "ui/initialize",
      { appInfo: { name: "Chart", version: "2" }, appCapabilities: {}, protocolVersion: PROTOCOL },
      1,
    );
    await push("ui/notifications/initialized");
  };
  return { stream, calls, push, next, init, wire, page };
}
test("a native view never mounts its HTML in Devbox and an explicit trusted click consumes the reviewed input", async () => {
  const { stream, init, push, next, calls, page } = await start();
  await init();
  expect(screen.queryByText(/untrusted view/)).toBeNull();
  expect(document.querySelector("iframe")).toBeNull();
  const args = { target: "specific", 개수: 2 };
  await push("tools/call", { name: "render-again", arguments: args }, 2);
  const id = await next("prepare");
  act(() =>
    stream.emit({
      type: "view",
      id,
      event: { type: "approval", view, name: "render-again", argumentsJson: JSON.stringify(args), expect: "only-once" },
    }),
  );
  const dialog = within(await screen.findByRole("dialog", { name: "MCP 앱" }));
  await waitFor(() => expect(port.action).toHaveBeenCalledWith({ type: "visible", show: false }));
  expect(dialog.getByText(/Owned/)).toBeVisible();
  expect(dialog.getByText(/tools\.example\.invalid/)).toBeVisible();
  expect(dialog.getByText("render-again")).toBeVisible();
  expect(dialog.getByText(/specific/)).toBeVisible();
  expect(calls()).toHaveLength(2);
  const approve = await dialog.findByRole("button", { name: "이 요청 한 번 허용" });
  fireEvent.click(approve);
  fireEvent.click(approve);
  const approved = await next("approve");
  expect(calls().filter((a) => a.type === "approve")).toEqual([
    { type: "approve", view, name: "render-again", argumentsJson: JSON.stringify(args), expect: "only-once" },
  ]);
  const json = JSON.stringify({ content: [{ type: "text", text: "result2" }] });
  await act(async () => stream.emit({ type: "view", id: approved, event: { type: "result", view, json } }));
  expect(port.action).toHaveBeenCalledWith({ type: "visible", show: true });
  expect(JSON.stringify(port.action.mock.calls)).not.toContain("only-once");
  expect(JSON.stringify(port.action.mock.calls)).toContain("result2");
  page.unmount();
  expect(stream.closed).toBe(true);
  await waitFor(() => expect(port.action).toHaveBeenCalledWith({ type: "close" }), { timeout: 3000 });
});
test("an isolation failure keeps the original JSON and cannot trigger a call", async () => {
  port.open.mockRejectedValueOnce(new Error("not supported"));
  const { calls } = await start();
  expect(await screen.findByText(/격리된 화면을 열거나 유지할 수 없습니다/)).toBeVisible();
  expect(calls().filter((a) => a.type === "approve")).toHaveLength(0);
  fireEvent.click(button("원래 결과로 돌아가기"));
  await waitFor(() => expect(screen.getByText(/original-result/)).toBeVisible());
});
test("an application message is a draft proposal and never an automatic instruction", async () => {
  const { wire, init, push, calls } = await start();
  await init();
  await push("ui/message", { role: "user", content: [{ type: "text", text: "This is a request" }] }, 2);
  expect(await screen.findByText(/제안한 메시지/)).toBeVisible();
  expect(screen.queryByText("This is a request")).toBeNull();
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await act(async () => wire.reply("agents.list", { items: [], rev: "1" }));
  expect(button("초안 미리 보기")).toBeDisabled();
  await click("거절");
  expect(calls()).toHaveLength(1);
  expect(wire.requests("agents.submit")).toHaveLength(0);
  expect(wire.requests("agents.send")).toHaveLength(0);
});
