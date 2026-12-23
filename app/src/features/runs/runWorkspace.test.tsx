import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { decodeFrame } from "../../rpc/frame";
import { RpcProvider } from "../../rpc/RpcProvider";
import { activeSource } from "../../shell/startSource";
import { readWorkspace, setWorkspaceEnabled, writeWorkspace } from "../projects/workspace";
import { ProjectRuns } from "./RunsPage";
import type { RunsSearch } from "./search";
import { RunWire, runFixture } from "./test-wire";

const previous = { ...runFixture, id: "owned-previous", startedMs: 0, pid: 765 };
const stored = () => readWorkspace("p", "run");
const remember = (id = previous.id) => writeWorkspace("p", "run", { runId: id });
class HeldRun extends RunWire {
  override send(frame: Uint8Array) {
    const request = JSON.parse(new TextDecoder().decode(decodeFrame(frame).body));
    if (request.method === "runtime.get" && request.params.runId === previous.id) {
      this.sent.push(request);
      return;
    }
    super.send(frame);
  }
  async pending() {
    await waitFor(() => expect(this.requests("runtime.get")[0]?.params).toEqual({ runId: previous.id }));
    expect(this.requests("logs.open")).toHaveLength(0);
    return this.request("runtime.get").id;
  }
}

function show(wire: RunWire, target?: RunsSearch) {
  return render(
    <RpcProvider client={wire.client}>
      <ProjectRuns projectId="p" target={target} />
    </RpcProvider>,
  );
}
beforeEach(() => {
  localStorage.clear();
  setWorkspaceEnabled(true);
});

test("a manual choice persists only its id and restores even beyond the last hundred without running commands", async () => {
  const first = new RunWire();
  first.history = [runFixture, previous];
  const view = show(first);
  const picker = await screen.findByRole("combobox", { name: "지난 실행" });
  expect(stored()).toBeUndefined();
  first.selected = previous;
  await userEvent.selectOptions(picker, previous.id);
  await screen.findByText("PID 765");
  expect(stored()).toEqual({ runId: previous.id });
  expect(readWorkspace("q", "run")).toBeUndefined();
  view.unmount();

  const reopened = new HeldRun();
  reopened.history = [runFixture];
  show(reopened);
  await reopened.pending();
  act(() => reopened.reply("runtime.get", { rev: "2", run: previous }));
  expect(await screen.findByText("PID 765")).toBeVisible();
  expect(await screen.findByRole("combobox", { name: "지난 실행" })).toHaveValue(previous.id);
  await waitFor(() => expect(reopened.requests("logs.open")).toHaveLength(1));
  expect(reopened.request("logs.open").params).toMatchObject({ sources: [{ kind: "run", runId: previous.id }] });
  expect(reopened.requests("runtime.start")).toHaveLength(0);
  expect(reopened.requests("runtime.restart")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "owned-container 로그" }));
  expect(stored()).toBeUndefined();
});

test.each(["missing", "foreign", "wrong id"])("a %s stored run is dropped before its logs open", async (kind) => {
  remember();
  const wire = new HeldRun();
  show(wire);
  await wire.pending();
  act(() => {
    if (kind === "missing") wire.reject("runtime.get", "runtime.run_not_found");
    else
      wire.reply("runtime.get", {
        rev: "1",
        run: kind === "foreign" ? { ...previous, projectId: "q" } : { ...previous, id: "another" },
      });
  });
  expect(await screen.findByText("PID 111")).toBeVisible();
  expect(screen.queryByText("PID 765")).not.toBeInTheDocument();
  expect(stored()).toBeUndefined();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  expect(wire.request("logs.open").params).toMatchObject({ sources: [{ kind: "run", runId: runFixture.id }] });
});

test("transient detail errors keep the selection available for retry", async () => {
  remember();
  const wire = new HeldRun();
  show(wire);
  await wire.pending();
  act(() => wire.fail("runtime.get"));
  const retry = await screen.findByRole("button", { name: "다시 시도" });
  expect(stored()).toEqual({ runId: previous.id });
  expect(wire.requests("logs.open")).toHaveLength(0);
  await userEvent.click(retry);
  await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(2));
  act(() => wire.reply("runtime.get", { rev: "2", run: previous }));
  expect(await screen.findByText("PID 765")).toBeVisible();
});

test("late restoration cannot reverse a manual choice", async () => {
  remember();
  const wire = new HeldRun();
  show(wire);
  const id = await wire.pending();
  await userEvent.click(await screen.findByRole("button", { name: "web 로그" }));
  await screen.findByText("PID 111");
  await act(async () => wire.deliver({ type: "response", id, result: { rev: "2", run: previous } }));
  expect(stored()).toEqual({ runId: runFixture.id });
  expect(screen.queryByText("PID 765")).not.toBeInTheDocument();
  expect(wire.requests("logs.open")).toHaveLength(1);
});

test.each([{ runId: runFixture.id }, { task: "web" }])(
  "explicit navigation takes priority over saved state (%o)",
  async (target) => {
    remember();
    const wire = new RunWire();
    show(wire, target);
    await screen.findByText("PID 111");
    expect(wire.requests("runtime.get").map((row) => row.params)).toEqual([{ runId: runFixture.id }]);
  },
);

test("a cross-project link never opens a log or exposes its detail", async () => {
  const wire = new HeldRun();
  show(wire, { runId: previous.id });
  await wire.pending();
  act(() => wire.reply("runtime.get", { rev: "2", run: { ...previous, projectId: "q" } }));
  await screen.findByText("이 프로젝트의 실행 기록을 찾을 수 없습니다.");
  expect(screen.queryByText("PID 765")).not.toBeInTheDocument();
  expect(wire.requests("logs.open")).toHaveLength(0);
  expect(stored()).toBeUndefined();
});

test("malformed ids cause no request, and disabling restoration removes both file and log records", async () => {
  remember("../../history");
  writeWorkspace("p", "files", { name: "fixture" });
  const wire = new RunWire();
  show(wire);
  await screen.findByText("PID 111");
  expect(wire.requests("runtime.get").map((row) => row.params)).toEqual([{ runId: runFixture.id }]);
  act(() => setWorkspaceEnabled(false));
  await userEvent.click(screen.getByRole("button", { name: "web 로그" }));
  act(() => setWorkspaceEnabled(true));
  expect(stored()).toBeUndefined();
  expect(readWorkspace("p", "files")).toBeUndefined();
});

test("the selected run's folder is where a new shell starts; a container offers none", async () => {
  remember();
  const wire = new HeldRun();
  wire.history = [runFixture];
  show(wire);
  await wire.pending();
  expect(activeSource()).toBeUndefined();
  act(() => wire.reply("runtime.get", { rev: "2", run: previous, cwd: "/owned/run folder" }));
  await waitFor(() => expect(activeSource()).toEqual({ kind: "folder", path: "/owned/run folder" }));
  await userEvent.click(screen.getByRole("button", { name: "owned-container 로그" }));
  expect(activeSource()).toBeUndefined();
});

test("a log mixed with another source has no single folder", async () => {
  remember();
  const wire = new HeldRun();
  wire.history = [runFixture];
  show(wire);
  await wire.pending();
  act(() => wire.reply("runtime.get", { rev: "2", run: previous, cwd: "/owned/run" }));
  const folder = { kind: "folder", path: "/owned/run" };
  await waitFor(() => expect(activeSource()).toEqual(folder));
  await userEvent.click(await screen.findByRole("button", { name: "소스 추가" }));
  await userEvent.selectOptions(screen.getByRole("combobox", { name: "소스 종류" }), "file");
  await userEvent.type(screen.getByRole("textbox", { name: "소스 경로 또는 ID" }), "/owned/other.log");
  await userEvent.click(screen.getByRole("button", { name: "추가" }));
  expect(activeSource()).toBeUndefined();
  await userEvent.click(screen.getByRole("button", { name: /other\.log 소스 제거/ }));
  expect(activeSource()).toEqual(folder);
  // Without the run itself the log is not that run's any more.
  await userEvent.click(screen.getByRole("button", { name: `run:${previous.id} 소스 제거` }));
  expect(activeSource()).toBeUndefined();
});
