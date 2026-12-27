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

test("releasing a deletion still requires a new definition read and confirmation", async () => {
  const wire = new RunWire();
  wire.runs = [];
  await show(wire);
  const confirm = async () => {
    const dialog = await screen.findByRole("dialog", { name: "서비스 정의 삭제" });
    await userEvent.click(within(dialog).getByRole("button", { name: "삭제" }));
  };
  await menu("삭제");
  await confirm();
  await act(async () => wire.reject("runtime.undefine", "result_unknown"));
  await press(newRequest);
  expect(wire.requests("runtime.list")).toHaveLength(2);
  await menu("삭제");
  expect(wire.requests("runtime.undefine")).toHaveLength(1);
  await confirm();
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
