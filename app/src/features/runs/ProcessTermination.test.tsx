import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { useProcessTermination } from "./ProcessTermination";

const status = "observe.termination_status";
const target = (startTimeMs: number) => ({ pid: 42, name: "worker", startTimeMs });
const receipt = (start: number) => screen.getByRole("region", { name: `PID 42 종료 상태 · 시작 ${start}ms` });
const checked = (process: string, ports: unknown[], observedMs = 12345) => ({ process, ports, observedMs });
const refresh = (region: HTMLElement) => within(region).getByRole("button", { name: "상태 다시 확인" });
const port = (port: number, state: string, pid: number | null = null) => ({ port, state, pid });

function Controls() {
  const actions = useProcessTermination();
  return (
    <>
      {actions.feedback}
      {[100, 200].map((at) => (
        <button key={at} type="button" disabled={actions.busy} onClick={() => actions.request(target(at))}>
          시작 {at}
        </button>
      ))}
    </>
  );
}

async function setup() {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <Controls />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return wire;
}
async function confirm(wire: ProjectWire, start: number) {
  const count = wire.requests("observe.kill").length;
  await waitFor(() => expect(screen.getByText(`시작 ${start}`)).toBeEnabled());
  fireEvent.click(screen.getByText(`시작 ${start}`));
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "종료" }));
  await waitFor(() => expect(wire.requests("observe.kill")).toHaveLength(count + 1));
  expect(wire.request("observe.kill", -1).params).toEqual({ pid: 42, signal: "term", expect: { startTimeMs: start } });
}
async function accepted(wire: ProjectWire, start: number, ports: number[] | null) {
  await confirm(wire, start);
  const before = wire.requests(status).length;
  await act(async () => wire.reply("observe.kill", { pid: 42, ports }));
  await waitFor(() => expect(wire.requests(status)).toHaveLength(before + 1));
  expect(wire.request(status, -1).params).toEqual({ pid: 42, startTimeMs: start, ports });
  return receipt(start);
}
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

test("request acceptance is not exit, a reused port is distinct from a released port", async () => {
  const wire = await setup();
  const row = await accepted(wire, 100, [3000, 3001]);
  expect(row).toHaveTextContent("종료 요청 접수");
  expect(row).not.toHaveTextContent("프로세스 종료 확인");
  await act(async () => wire.reply(status, checked("exited", [port(3000, "released"), port(3001, "reused", 91)])));
  expect(row).toHaveTextContent("프로세스 종료 확인");
  expect(row).toHaveTextContent("3000 · 해제 확인");
  expect(row).toHaveTextContent("3001 · 재점유 · PID 91");
  expect(wire.requests("observe.kill")).toHaveLength(1);
});

test("opaque socket identifiers survive every status read, inherited listeners are still in use", async () => {
  const wire = await setup();
  await confirm(wire, 100);
  const bindings = [
    { port: 3000, inode: "18446744073709551614" },
    { port: 3000, inode: "1234" },
  ];
  await act(async () => wire.reply("observe.kill", { pid: 42, ports: [3000], bindings }));
  await waitFor(() => expect(wire.requests(status)).toHaveLength(1));
  const expected = { pid: 42, startTimeMs: 100, ports: [3000], bindings };
  expect(wire.request(status).params).toEqual(expected);
  await act(async () => wire.reply(status, checked("exited", [port(3000, "listening", 77)])));
  const row = receipt(100);
  expect(row).toHaveTextContent("프로세스 종료 확인");
  expect(row).toHaveTextContent("3000 · 계속 사용 중 · PID 77");
  expect(row).not.toHaveTextContent("재점유");
  expect(row).not.toHaveTextContent(bindings[0]!.inode);
  fireEvent.click(refresh(row));
  await waitFor(() => expect(wire.requests(status)).toHaveLength(2));
  expect(wire.request(status, -1).params).toEqual(expected);
  expect(wire.requests("observe.kill")).toHaveLength(1);
});

test("a large set of original ports shows the unresolved and reused counts before expansion", async () => {
  const wire = await setup();
  const ports = Array.from({ length: 10 }, (_, i) => 3000 + i);
  const row = await accepted(wire, 100, ports);
  await act(async () =>
    wire.reply(
      status,
      checked("exited", [...ports.slice(0, 8).map((number) => port(number, "released")), port(3008, "reused", 95)]),
    ),
  );
  const summary = within(row).getByText(/WSL TCP 포트 10개/);
  expect(summary).toHaveTextContent("해제 8개");
  expect(summary).toHaveTextContent("재점유 1개");
  expect(summary).toHaveTextContent("확인 불가 1개");
  fireEvent.click(summary);
  expect(within(row).getByText("3008 · 재점유 · PID 95")).toBeVisible();
  expect(within(row).getByText("3009 · 확인 불가")).toBeVisible();
  fireEvent.click(within(row).getByRole("button", { name: "표시 닫기" }));
  expect(row).not.toBeInTheDocument();
});

test("the same PID with another start time has independent replies and no inferred free port", async () => {
  const wire = await setup();
  const first = await accepted(wire, 100, null);
  const late = wire.request(status);
  const next = await accepted(wire, 200, []);
  await act(async () => wire.reply(status, checked("alive", [])));
  await act(async () =>
    wire.deliver({ type: "response", id: late.id, result: { process: "replaced", ports: null, observedMs: 2 } }),
  );
  expect(first).toHaveTextContent("PID 재사용");
  expect(first).toHaveTextContent("요청 전 포트 확인 불가");
  expect(first).not.toHaveTextContent("해제 확인");
  expect(next).toHaveTextContent("아직 실행 중");
  expect(next).toHaveTextContent("요청 전 열린 TCP 포트 없음");
  expect(next).not.toHaveTextContent("PID 재사용");
});

test("automatic reads stop after five attempts, a manual read never repeats the signal", async () => {
  const wire = await setup();
  const row = await accepted(wire, 100, [3000]);
  vi.useFakeTimers();
  for (let read = 1; read <= 5; read++) {
    expect(wire.requests(status)).toHaveLength(read);
    await act(async () => wire.reply(status, checked("alive", [port(3000, "listening", 42)])));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
  }
  expect(row).toHaveTextContent("3000 · 계속 사용 중");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(60_000);
  });
  expect(wire.requests(status)).toHaveLength(5);
  fireEvent.click(refresh(row));
  expect(wire.requests(status)).toHaveLength(6);
  await act(async () => wire.reply(status, checked("exited", [port(3000, "released")])));
  expect(row).toHaveTextContent("3000 · 해제 확인");
  expect(wire.requests("observe.kill")).toHaveLength(1);
});

test("a failed read or disconnected session never leaves a release looking current", async () => {
  const wire = await setup();
  const row = await accepted(wire, 100, [3000]);
  await act(async () => wire.reply(status, checked("exited", [port(3000, "released")])));
  fireEvent.click(refresh(row));
  await act(async () => wire.fail(status));
  expect(row).toHaveTextContent("종료 상태를 확인하지 못했습니다");
  expect(row).not.toHaveTextContent("해제 확인");
  await act(async () => wire.close());
  expect(row).toHaveTextContent("연결 후 다시 확인");
  expect(refresh(row)).toBeDisabled();
  expect(screen.getByText("시작 200")).toBeDisabled();
  await act(async () => wire.connect());
  await waitFor(() => expect(refresh(row)).toBeEnabled());
  fireEvent.click(refresh(row));
  await act(async () => wire.reply(status, checked("unknown", [])));
  expect(row).toHaveTextContent("프로세스 확인 불가");
  expect(row).toHaveTextContent("3000 · 확인 불가");
  expect(wire.requests("observe.kill")).toHaveLength(1);
});

test("permission denial does not create an observation or retry termination", async () => {
  const wire = await setup();
  await confirm(wire, 100);
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("observe.kill").id,
      error: { code: "observe.permission_denied" },
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent("종료할 권한이 없습니다");
  expect(screen.getByRole("alert")).toHaveTextContent("PID 42 · 시작 100ms");
  expect(wire.requests(status)).toHaveLength(0);
  expect(wire.requests("observe.kill")).toHaveLength(1);
});

test("a delayed result after the read deadline cannot overwrite a manual observation", async () => {
  const wire = await setup();
  const row = await accepted(wire, 100, [3000]);
  await act(async () => wire.reply(status, checked("exited", [port(3000, "released")])));
  vi.useFakeTimers();
  fireEvent.click(refresh(row));
  const old = wire.request(status, -1);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(5000);
  });
  expect(row).toHaveTextContent("종료 상태를 확인하지 못했습니다");
  fireEvent.click(refresh(row));
  await act(async () => wire.reply(status, checked("replaced", [port(3000, "reused", 42)])));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: old.id,
      result: checked("exited", [port(3000, "released")], 1),
    }),
  );
  expect(row).toHaveTextContent("PID 재사용");
  expect(row).toHaveTextContent("3000 · 재점유 · PID 42");
  expect(row).not.toHaveTextContent("해제 확인");
  expect(wire.requests("observe.kill")).toHaveLength(1);
});
