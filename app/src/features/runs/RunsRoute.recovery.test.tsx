import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useToasts } from "../../ui";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { RunsRoute } from "./RunsRoute";
import { useRunFilters } from "./runFilterStore";
import { RunWire, runFixture, serviceDefinition } from "./test-wire";

beforeEach(() => {
  resetWorkbench();
  useCurrentProject.setState({ id: "p", unlinked: false });
  useRunFilters.getState().clear();
});
afterEach(() => {
  cleanup();
  resetWorkbench();
  useToasts.setState({ items: [] });
  useCurrentProject.setState({ id: undefined, unlinked: false });
});

class RestartWire extends RunWire {
  daemon = "before";
  override deliver(message: unknown) {
    if (message && typeof message === "object" && "type" in message && message.type === "welcome")
      return super.deliver({ ...message, daemonId: this.daemon });
    super.deliver(message);
  }
}

const list = () => within(screen.getByRole("complementary", { name: "목록" }));
const press = async (name: string) => userEvent.click(await list().findByRole("button", { name }));
const newRequest = "새 요청으로 전환";
const chooseNew = () => list().queryByRole("button", { name: newRequest });
const show = async (wire: RunWire) => {
  const view = renderSection(<RunsRoute />, { client: wire.client });
  await screen.findByRole("complementary", { name: "목록" });
  return view;
};

test.each(["restart", "expiry"])(
  "after %s the same live service can be stopped with an explicit new request",
  async (mode) => {
    const wire = new RestartWire();
    await show(wire);
    await press("web 중지");
    const first = wire.request("runtime.stop");
    await act(async () => wire.close());
    expect(await list().findByRole("alert")).toHaveTextContent("연결이 끊겨");
    if (mode === "restart") wire.daemon = "after";
    else {
      const now = Date.now;
      vi.spyOn(Date, "now").mockImplementation(() => now() + 600_000);
    }
    await act(async () => wire.connect());
    await press("web 중지");
    expect(await list().findByRole("alert")).toHaveTextContent("이전 요청의 결과를 확인하지 못했습니다");
    await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(1));
    expect(wire.request("runtime.get").params).toEqual({ runId: runFixture.id });
    await waitFor(() => expect(list().getByRole("alert")).toHaveTextContent(/web.*실행 중/));
    // The ordinary button still looks up the previous request. It cannot start a new one.
    await press("web 중지");
    await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(2));
    await press(newRequest);
    expect(wire.requests("runtime.stop")).toHaveLength(1);
    await press("web 중지");
    expect(wire.requests("runtime.stop")).toHaveLength(2);
    const next = wire.request("runtime.stop", 1);
    expect(next).toMatchObject({ type: "request", params: first.params });
    expect(next.clientRequestId).not.toBe(first.clientRequestId);
    await act(async () => wire.reply("runtime.stop", { ...runFixture, state: "stopped" }));
  },
);

test("a pending or failed read cannot unlock a start, and reconnecting needs another successful read", async () => {
  const wire = new RunWire();
  wire.runs = [];
  wire.holdList = true;
  await show(wire);
  await press("web 시작");
  await act(async () => wire.reject("runtime.start", "result_unknown"));
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(1));
  expect(wire.request("runtime.list").params).toEqual({ projectId: "p", cursor: null });
  expect(chooseNew()).toBeNull();
  await act(async () => wire.fail("runtime.list"));
  await waitFor(() => expect(list().getByRole("alert")).toHaveTextContent("현재 상태를 읽지 못했습니다"));
  expect(chooseNew()).toBeNull();
  wire.holdList = false;
  await press("상태 다시 확인");
  expect(await list().findByRole("button", { name: newRequest })).toBeEnabled();
  expect(wire.requests("runtime.start")).toHaveLength(1);
  wire.holdList = true;
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(3));
  expect(chooseNew()).toBeNull();
  await act(async () => wire.fail("runtime.list"));
  expect(chooseNew()).toBeNull();
  wire.holdList = false;
  await press("상태 다시 확인");
  await press(newRequest);
  expect(wire.requests("runtime.start")).toHaveLength(1);
  await press("web 시작");
  expect(wire.requests("runtime.start")).toHaveLength(2);
  expect(wire.request("runtime.start", 1)).toMatchObject({ type: "request", params: { id: "web", projectId: "p" } });
});

test("a fresh read that finds the run stopped does not offer another stop, even if its row is stale", async () => {
  const wire = new RunWire();
  await show(wire);
  await press("web 중지");
  wire.selected = { ...runFixture, state: "stopped" };
  await act(async () => wire.reject("runtime.stop", "result_unknown"));
  await waitFor(() => expect(list().getByRole("alert")).toHaveTextContent(/web.*중지됨/));
  expect(chooseNew()).toBeNull();
  expect(wire.requests("runtime.stop")).toHaveLength(1);
});

const menu = async (name: string) => {
  await press("web 더 보기");
  await userEvent.click(await screen.findByRole("menuitem", { name }));
};

test("a new restart still uses the selected run and waits for another press in its menu", async () => {
  const wire = new RunWire();
  await show(wire);
  await menu("재시작");
  await act(async () => wire.reject("runtime.restart", "result_unknown"));
  await press(newRequest);
  expect(wire.requests("runtime.restart")).toHaveLength(1);
  await menu("재시작");
  expect(wire.requests("runtime.restart")).toHaveLength(2);
  expect(wire.request("runtime.restart", 1)).toMatchObject({ type: "request", params: { runId: runFixture.id } });
});

const confirmDelete = async () => {
  const dialog = await screen.findByRole("dialog", { name: "서비스 정의 삭제" });
  await userEvent.click(within(dialog).getByRole("button", { name: "삭제" }));
};

test("releasing a deletion still requires a new definition read and confirmation", async () => {
  const wire = new RunWire();
  wire.runs = [];
  await show(wire);
  await menu("삭제");
  await confirmDelete();
  await act(async () => wire.reject("runtime.undefine", "result_unknown"));
  await press(newRequest);
  expect(wire.requests("runtime.list")).toHaveLength(2);
  await menu("삭제");
  expect(wire.requests("runtime.undefine")).toHaveLength(1);
  await confirmDelete();
  expect(wire.requests("runtime.list")).toHaveLength(3);
  expect(wire.requests("runtime.undefine")).toHaveLength(2);
  expect(wire.request("runtime.undefine", 1)).toMatchObject({ type: "request", params: { expected: wire.defs[0] } });
});

test("unavailable Docker does not confirm a container action from the cached list", async () => {
  const wire = new RunWire();
  await show(wire);
  await press("owned-container 중지");
  wire.dockerMissing = "daemonUnavailable";
  await act(async () => wire.reject("runtime.container_action", "result_unknown"));
  await waitFor(() => expect(list().getByRole("alert")).toHaveTextContent("현재 상태를 읽지 못했습니다"));
  expect(chooseNew()).toBeNull();
  wire.dockerMissing = undefined;
  await press("상태 다시 확인");
  await press(newRequest);
  expect(wire.requests("runtime.container_action")).toHaveLength(1);
  await press("owned-container 중지");
  expect(wire.requests("runtime.container_action")).toHaveLength(2);
  expect(wire.request("runtime.container_action", 1)).toMatchObject({
    type: "request",
    params: { id: wire.containers[0]!.id, action: "stop", expect: { state: "running" } },
  });
});

test("a container that starts restarting after a disconnect still looks up the original restart", async () => {
  const wire = new RunWire();
  const method = "runtime.container_action";
  await show(wire);
  await press("owned-container 재시작");
  const first = wire.request(method);
  await act(async () => wire.close());
  expect(await list().findByRole("alert")).toHaveTextContent("연결이 끊겨");
  wire.containers[0]!.state = "restarting";
  await act(async () => wire.connect());
  await list().findByText(/재시작 중 ·/);
  await press("owned-container 재시작");
  const lookup = { type: "lookup", clientRequestId: first.clientRequestId, params: first.params };
  expect(wire.request(method, 1)).toMatchObject(lookup);
  await act(async () => wire.reject(method, "result_unknown"));
  await waitFor(() => expect(list().getByRole("alert")).toHaveTextContent(/owned-container.*재시작 중/));
  // A second lookup must still use the initial state, even after refreshing the row again.
  await press("owned-container 재시작");
  expect(wire.request(method, 2)).toMatchObject(lookup);
  wire.containers[0]!.state = "paused";
  await act(async () => wire.reject(method, "result_unknown"));
  await waitFor(() => expect(list().getByRole("alert")).toHaveTextContent(/owned-container.*일시중지됨/));
  await press(newRequest);
  expect(wire.requests(method)).toHaveLength(3);
  await list().findByText(/일시중지됨 ·/);
  await press("owned-container 재시작");
  expect(wire.request(method, 3)).toMatchObject({
    type: "request",
    params: { id: wire.containers[0]!.id, action: "restart", expect: { state: "paused" } },
  });
  expect(wire.request(method, 3).clientRequestId).not.toBe(first.clientRequestId);
});

test("a container stop cannot be released while a fresh read finds it stopped", async () => {
  const wire = new RunWire();
  await show(wire);
  await press("owned-container 중지");
  wire.containers[0]!.state = "exited";
  await act(async () => wire.reject("runtime.container_action", "result_unknown"));
  await waitFor(() => expect(list().getByRole("alert")).toHaveTextContent(/owned-container.*중지됨/));
  expect(chooseNew()).toBeNull();
  wire.containers[0]!.state = "restarting";
  await press("상태 다시 확인");
  await list().findByRole("button", { name: newRequest });
  expect(wire.requests("runtime.container_action")).toHaveLength(1);
});

// Docker lists a short ID. The daemon checks that exact row and gives undo the full ID.
const shownId = "0123456789ab";
const fullId = shownId + "a".repeat(52);
const fullUndo = { id: fullId, action: "start", expect: { state: "exited" } };
const containerMethod = "runtime.container_action";

const stopWithUndo = async (wire: RunWire) => {
  await press("owned-container 중지");
  expect(wire.request(containerMethod, -1)).toMatchObject({
    type: "request",
    params: { id: shownId, action: "stop" },
  });
  wire.containers[0]!.state = "exited";
  await act(async () => wire.reply(containerMethod, { id: shownId, action: "stop", undo: fullUndo }));
  return screen.findByRole("button", { name: "되돌리기" });
};

test("a full ID undo still checks the unresolved start of the listed short ID", async () => {
  const wire = new RunWire();
  const row = wire.containers[0]!;
  row.id = shownId;
  row.state = "created";
  await show(wire);
  await press("owned-container 시작");
  const first = wire.request(containerMethod);
  row.state = "running";
  await act(async () => wire.reject(containerMethod, "result_unknown"));
  await list().findByText(/실행 중 · Up/);
  await userEvent.click(await stopWithUndo(wire));
  expect(wire.request(containerMethod, 2)).toMatchObject({
    type: "lookup",
    clientRequestId: first.clientRequestId,
    params: first.params,
  });
});

test("a lost full ID undo recovers on the listed short ID and preserves the full lookup params", async () => {
  const wire = new RunWire();
  wire.containers[0]!.id = shownId;
  await show(wire);
  await userEvent.click(await stopWithUndo(wire));
  const undo = wire.request(containerMethod, 1);
  expect(undo).toMatchObject({ type: "request", params: fullUndo });
  await act(async () => wire.reject(containerMethod, "result_unknown"));
  await waitFor(() => expect(list().getByRole("alert")).not.toHaveTextContent("현재 상태 확인 중"));
  expect.soft(list().getByRole("alert")).toHaveTextContent(/owned-container.*시작.*중지됨/);
  expect.soft(chooseNew()).toBeEnabled();
  await press("owned-container 시작");
  expect(wire.request(containerMethod, 2)).toMatchObject({
    type: "lookup",
    clientRequestId: undo.clientRequestId,
    params: fullUndo,
  });
  await act(async () => wire.reject(containerMethod, "result_unknown"));
  await press(newRequest);
  expect(wire.requests(containerMethod)).toHaveLength(3);
  await press("owned-container 시작");
  expect(wire.request(containerMethod, 3)).toMatchObject({
    type: "request",
    params: { id: shownId, action: "start", expect: { state: "exited" } },
  });
});

test("two listed full IDs with the same prefix keep separate starts", async () => {
  const wire = new RunWire();
  const row = wire.containers[0]!;
  row.id = fullId;
  row.state = "exited";
  const sibling = { ...row, name: "sibling", id: shownId + "b".repeat(52) };
  wire.containers.push(sibling);
  await show(wire);
  await press("owned-container 시작");
  await act(async () => wire.reject(containerMethod, "result_unknown"));
  await list().findByRole("button", { name: newRequest });
  await press("sibling 시작");
  expect(wire.request(containerMethod, 1)).toMatchObject({
    type: "request",
    params: { id: sibling.id, action: "start" },
  });
});

test("a container stop undo does not start anything on a replacement daemon", async () => {
  const wire = new RestartWire();
  wire.containers[0]!.id = shownId;
  await show(wire);
  await stopWithUndo(wire);
  await act(async () => wire.close());
  wire.daemon = "after";
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.client.daemonId).toBe("after");
  await userEvent.click(screen.getByRole("button", { name: "되돌리기" }));
  expect(wire.requests(containerMethod)).toHaveLength(1);
  expect(await screen.findByText(/연결이 바뀌어 중지를 되돌리지 않았습니다/)).toBeVisible();
});

const expectPastSuccess = async () => {
  await waitFor(() => expect(useToasts.getState().items).toHaveLength(1));
  const toast = useToasts.getState().items[0]!;
  expect.soft(toast.title).toMatch(/이전.*요청.*성공.*확인/);
  expect(toast.undo).toBeUndefined();
};

test.each(["stop", "restart", "start"] as const)(
  "container %s lookup reports the previous success without a new undo",
  async (action) => {
    const wire = new RunWire();
    const method = "runtime.container_action";
    const id = wire.containers[0]!.id;
    if (action === "start") wire.containers[0]!.state = "exited";
    const label = `owned-container ${{ stop: "중지", restart: "재시작", start: "시작" }[action]}`;
    await show(wire);
    await press(label);
    await act(async () => wire.reject(method, "result_unknown"));
    await list().findByRole("button", { name: newRequest });
    await press(label);
    expect(wire.request(method, 1).type).toBe("lookup");
    const undo = action === "stop" ? { id, action: "start", expect: { state: "exited" } } : null;
    await act(async () => wire.reply(method, { id, action, undo }));
    await expectPastSuccess();
  },
);

test.each(["start", "restart"])("a %s lookup cannot open an earlier run as a new one", async (kind) => {
  const wire = new RunWire();
  const method = `runtime.${kind}`;
  const run = () => (kind === "start" ? press("web 시작") : menu("재시작"));
  if (kind === "start") wire.runs = [];
  await show(wire);
  await run();
  await act(async () => wire.reject(method, "result_unknown"));
  await list().findByRole("button", { name: newRequest });
  await run();
  expect(wire.request(method, 1).type).toBe("lookup");
  await act(async () => wire.reply(method, { ...runFixture, id: "earlier" }));
  await expectPastSuccess();
  expect(wire.requests("runtime.get")).toHaveLength(0);
});

test("a trust refusal from an earlier start lookup cannot open the approval retry", async () => {
  const wire = new RunWire();
  wire.runs = [];
  await show(wire);
  await press("web 시작");
  await act(async () => wire.reject("runtime.start", "result_unknown"));
  await list().findByRole("button", { name: newRequest });
  await press("web 시작");
  expect(wire.request("runtime.start", 1).type).toBe("lookup");
  await act(async () => wire.reject("runtime.start", "projects.trust_required"));
  await list().findByRole("alert");
  expect(wire.requests("projects.trust_preview")).toHaveLength(0);
  expect(wire.requests("runtime.start")).toHaveLength(2);
});

test("looking up a successful stop cannot offer to undo it now", async () => {
  const wire = new RunWire();
  await show(wire);
  await press("web 중지");
  await act(async () => wire.reject("runtime.stop", "result_unknown"));
  await list().findByRole("button", { name: newRequest });
  await press("web 중지");
  expect(wire.request("runtime.stop", 1).type).toBe("lookup");
  await act(async () => wire.reply("runtime.stop", { ...runFixture, state: "stopped" }));
  await expectPastSuccess();
});

test("a deletion lookup confirms a past success even when the definition exists again", async () => {
  const wire = new RunWire();
  wire.runs = [];
  await show(wire);
  await menu("삭제");
  await confirmDelete();
  await act(async () => wire.reject("runtime.undefine", "result_unknown"));
  await list().findByRole("button", { name: newRequest });
  await menu("삭제");
  await confirmDelete();
  expect(wire.request("runtime.undefine", 1).type).toBe("lookup");
  await act(async () => wire.reply("runtime.undefine", { rev: "2" }));
  await expectPastSuccess();
});

const twoStarts = () => {
  const wire = new RunWire();
  wire.runs = [];
  wire.defs.push({ ...serviceDefinition, def: { ...serviceDefinition.def, id: "api" } });
  return wire;
};

test("a failed status read on web and a refused start of api cannot turn web into a new request", async () => {
  const wire = twoStarts();
  wire.holdList = true;
  await show(wire);
  await press("web 시작");
  const first = wire.request("runtime.start");
  await act(async () => wire.reject("runtime.start", "result_unknown"));
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(1));
  await act(async () => wire.fail("runtime.list"));
  await list().findByRole("button", { name: "상태 다시 확인" });
  await press("api 시작");
  await act(async () => wire.reject("runtime.start", "runtime.dependency_failed"));
  await press("web 시작");
  expect(wire.request("runtime.start", 2)).toMatchObject({
    type: "lookup",
    params: first.params,
    clientRequestId: first.clientRequestId,
  });
});

test("choosing a new request releases only the selected run", async () => {
  const wire = new RunWire();
  wire.defs.push({ ...serviceDefinition, def: { ...serviceDefinition.def, id: "api" } });
  const second = { ...runFixture, defId: "api", id: "run-2" };
  wire.runs.push(second);
  wire.records[second.id] = second;
  await show(wire);
  await press("web 중지");
  const first = wire.request("runtime.stop");
  await act(async () => wire.reject("runtime.stop", "result_unknown"));
  await list().findByRole("button", { name: newRequest });
  await press("api 중지");
  await act(async () => wire.reject("runtime.stop", "result_unknown"));
  await press(newRequest);
  await press("api 중지");
  expect(wire.request("runtime.stop", 2)).toMatchObject({ type: "request", params: { runId: second.id } });
  await act(async () => wire.reply("runtime.stop", { ...second, state: "stopped" }));
  await press("web 중지");
  expect(wire.request("runtime.stop", 3)).toMatchObject({
    type: "lookup",
    params: first.params,
    clientRequestId: first.clientRequestId,
  });
});

test("leaving the section keeps a pending start busy and reports an unknown outcome received while away", async () => {
  const wire = new RunWire();
  wire.runs = [];
  const { router } = await show(wire);
  const leave = () => act(() => router.navigate({ to: "/notes" }));
  const back = () => act(() => router.navigate({ to: "/runs" }));
  await press("web 시작");
  const first = wire.request("runtime.start");
  await leave();
  expect(screen.queryByRole("button", { name: "web 시작" })).toBeNull();
  await back();
  expect(await list().findByRole("button", { name: "web 시작" })).toBeDisabled();
  await leave();
  await act(async () => wire.reject("runtime.start", "result_unknown"));
  await back();
  await list().findByRole("button", { name: newRequest });
  expect(wire.requests("runtime.start")).toHaveLength(1);
  await press("web 시작");
  expect(wire.request("runtime.start", 1)).toMatchObject({
    type: "lookup",
    params: first.params,
    clientRequestId: first.clientRequestId,
  });
});

test("a disconnect while the run list is hidden keeps the original request for lookup", async () => {
  const wire = new RunWire();
  wire.runs = [];
  const { router } = await show(wire);
  await press("web 시작");
  const first = wire.request("runtime.start");
  await act(() => router.navigate({ to: "/notes" }));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await act(() => router.navigate({ to: "/runs" }));
  await press("web 시작");
  expect(wire.request("runtime.start", 1)).toMatchObject({
    type: "lookup",
    params: first.params,
    clientRequestId: first.clientRequestId,
  });
});

test("a trust refusal received offscreen does not leave the next visit waiting for a hidden approval", async () => {
  const wire = new RunWire();
  wire.runs = [];
  const { router } = await show(wire);
  await press("web 시작");
  await act(() => router.navigate({ to: "/notes" }));
  await act(async () => wire.reject("runtime.start", "projects.trust_required"));
  await act(() => router.navigate({ to: "/runs" }));
  expect(await list().findByRole("button", { name: "web 시작" })).toBeEnabled();
  expect(wire.requests("projects.trust_preview")).toHaveLength(0);
  expect(wire.requests("runtime.start")).toHaveLength(1);
});
