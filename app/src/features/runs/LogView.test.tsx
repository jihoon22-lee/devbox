import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { streamFrame } from "../../rpc/frame";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { LogView } from "./LogView";

const source = { kind: "run" as const, runId: "r" };
beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(900);
  Object.defineProperty(HTMLElement.prototype, "scrollTo", { configurable: true, value: vi.fn() });
});
function deliver(wire: ProjectWire, text: string, stream = "stderr", id = 7) {
  const bytes = new TextEncoder().encode(
    `${JSON.stringify({ src: source, ts: "2026-10-20T00:00:00Z", stream, text })}\n`,
  );
  for (const cb of wire.frames) cb(streamFrame(id, 0, bytes));
}
async function setup() {
  const wire = new ProjectWire();
  const open = vi.fn();
  const view = render(
    <RpcProvider client={wire.client}>
      <LogView sources={[source]} onOpenLocation={open} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  await act(async () => wire.reply("logs.open", { streamId: 7 }));
  return { wire, view, open };
}

test("opening a finished run includes output written before the log view mounted", async () => {
  const { wire } = await setup();
  // The real file source starts tail at EOF; only an initial offset includes
  // the short task's already-persisted output.
  if ((wire.request("logs.open").params as { from: unknown }).from !== "tail") {
    act(() => deliver(wire, "completed before mount", "stdout"));
  }
  expect(await screen.findByText("completed before mount")).toBeVisible();
  expect(wire.request("logs.open").params).toMatchObject({ from: { offset: 0 } });
});

test.each(["batched", "separate"])("reopens once on same-daemon reconnect with %s React updates", async (timing) => {
  const { wire } = await setup();
  act(() => {
    deliver(wire, "old");
    deliver(wire, "pending");
  });
  expect(screen.getByText("old")).toBeVisible();
  if (timing === "batched") {
    await act(async () => {
      wire.close();
      wire.connect();
    });
  } else {
    await act(async () => wire.close());
    expect(wire.requests("logs.open")).toHaveLength(1);
    await act(async () => wire.connect());
  }
  expect(wire.client.state).toBe("ready");
  expect(wire.client.welcomeCount).toBe(2);
  expect(wire.requests("logs.open")).toHaveLength(2);
  await act(async () => wire.reply("logs.open", { streamId: 8 }));
  act(() => {
    deliver(wire, "new", "stdout", 8);
    deliver(wire, "late");
  });
  expect(screen.getByText("new")).toBeVisible();
  expect(screen.queryByText(/^(old|pending|late)$/)).toBeNull();
  expect(screen.queryByText(/스트림 종료/)).toBeNull();
  expect(wire.requests("logs.open")).toHaveLength(2);
});

test("file-only log views retain live-tail behavior", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <LogView sources={[{ kind: "file", path: "/owned/file.log" }]} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  expect(wire.request("logs.open").params).toMatchObject({ from: "tail" });
  await act(async () => wire.reply("logs.open", { streamId: 7 }));
});

test("uses actual log stream frames, credits bytes, renders safe ANSI and file locations, and closes on unmount", async () => {
  const { wire, view, open } = await setup();
  act(() => deliver(wire, "\x1b[31mfailed\x1b[0m src/app.ts:12:3"));
  expect((await screen.findByText("failed")).style.color).toBe("var(--log-ansi-red)");
  fireEvent.click(screen.getByRole("button", { name: "src/app.ts:12:3" }));
  expect(open).toHaveBeenCalledWith({ path: "src/app.ts", line: 12, column: 3, source });
  expect(wire.sent.some((m) => m.type === "streamCredit" && m.stream === 7)).toBe(true);
  // Close the consumer while the shared connection remains available. Unmounting
  // RpcProvider first stops the entire transport and disposes all streams there.
  view.rerender(
    <RpcProvider client={wire.client}>
      <div />
    </RpcProvider>,
  );
  expect(wire.client.state).toBe("ready");
  expect(wire.sent.filter((m) => m.type === "streamClose" && m.stream === 7)).toHaveLength(1);
  act(() => deliver(wire, "late data"));
  expect(screen.queryByText("late data")).not.toBeInTheDocument();
  view.unmount();
  expect(wire.frames.size).toBe(0);
});

test("scrolling up pauses follow and the bottom action resumes it", async () => {
  const { wire } = await setup();
  act(() => deliver(wire, "first"));
  const list = screen.getByRole("log");
  Object.defineProperties(list, {
    scrollHeight: { configurable: true, value: 1000 },
    clientHeight: { configurable: true, value: 200 },
    scrollTop: { configurable: true, writable: true, value: 100 },
  });
  fireEvent.scroll(list);
  expect(screen.getByRole("button", { name: "맨 아래로" })).toBeInTheDocument();
  act(() => deliver(wire, "second"));
  expect(screen.getByRole("button", { name: "맨 아래로" })).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "맨 아래로" }));
  expect(screen.queryByRole("button", { name: "맨 아래로" })).not.toBeInTheDocument();
});

test("applies server filters, merges sources and reports search failure", async () => {
  const { wire } = await setup();
  fireEvent.change(screen.getByLabelText("로그 검색"), { target: { value: "failure" } });
  fireEvent.click(screen.getByLabelText("정규식"));
  fireEvent.change(screen.getByLabelText("스트림"), { target: { value: "stderr" } });
  fireEvent.click(screen.getByRole("button", { name: "필터 적용" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  expect(wire.request("logs.open", -1).params).toEqual({
    sources: [source],
    from: { offset: 0 },
    filter: { regex: "failure", streams: ["stderr"] },
  });
  await act(async () => wire.reply("logs.open", { streamId: 8 }));
  fireEvent.click(screen.getByRole("button", { name: "지난 로그 검색" }));
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  expect(wire.request("logs.search").params).toEqual({ sources: [source], query: "failure", regex: true, limit: 200 });
  await act(async () => wire.fail("logs.search"));
  expect(await screen.findByRole("alert")).toHaveTextContent("로그를 검색하지 못했습니다");
  const addSource = screen.getByRole("button", { name: "소스 추가" });
  expect(addSource).toHaveAttribute("aria-expanded", "false");
  fireEvent.click(addSource);
  expect(addSource).toHaveAttribute("aria-expanded", "true");
  fireEvent.change(screen.getByLabelText("소스 종류"), { target: { value: "file" } });
  fireEvent.change(screen.getByLabelText("소스 경로 또는 ID"), { target: { value: "/var/log/test.log" } });
  fireEvent.click(screen.getByRole("button", { name: "추가" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(3));
  expect(wire.request("logs.open", -1).params).toMatchObject({
    sources: [source, { kind: "file", path: "/var/log/test.log" }],
  });
});

test("disposes streams whose open response arrives after unmount", async () => {
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <LogView sources={[source]} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  view.rerender(
    <RpcProvider client={wire.client}>
      <div />
    </RpcProvider>,
  );
  await act(async () => wire.reply("logs.open", { streamId: 9 }));
  expect(wire.sent.some((m) => m.type === "streamClose" && m.stream === 9)).toBe(true);
});

test("closes malformed streams and offers a retry without rendering unvalidated data", async () => {
  const { wire } = await setup();
  const line = { src: source, ts: "2026-10-20T00:00:00Z", stream: "stdout", text: "last valid line" };
  const bytes = new TextEncoder().encode(`${JSON.stringify(line)}\n{"text":"not a log"}\n`);
  act(() => {
    for (const cb of wire.frames) cb(streamFrame(7, 0, bytes));
  });
  expect(await screen.findByRole("alert")).toHaveTextContent("로그를 읽지 못했습니다");
  expect(wire.sent.filter((m) => m.stream === 7)).toEqual([
    { type: "streamCredit", stream: 7, bytes: bytes.length },
    { type: "streamClose", stream: 7 },
  ]);
  expect(screen.getByText("last valid line")).toBeVisible();
  expect(screen.queryByText("not a log")).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "다시 연결" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  expect(screen.queryByText("last valid line")).not.toBeInTheDocument();
});

test("the previous page stays visible after the text cap, and live output still follows the tail", async () => {
  const { wire } = await setup();
  act(() => deliver(wire, "live row"));
  fireEvent.change(screen.getByLabelText("로그 검색"), { target: { value: "match" } });
  const ts = "2026-10-20T00:00:00Z";
  const row = (page: number, index: number) => ({
    src: source,
    ts,
    stream: "stderr",
    text: `match ${page}/${index} `.padEnd(3000, "x"),
  });
  for (let page = 1; page <= 8; page++) {
    fireEvent.click(screen.getByText(page === 1 ? "지난 로그 검색" : "이전 결과"));
    expect(wire.request("logs.search", -1).params).toMatchObject({
      limit: 200,
      ...(page === 1 ? {} : { before: { sources: [{ offset: 9 - page }] } }),
    });
    await act(async () =>
      wire.reply("logs.search", {
        items: Array.from({ length: 200 }, (_, i) => row(page, i)),
        nextCursor: page === 8 ? null : { sources: [{ source, identity: "a", stream: "stdout", offset: 8 - page }] },
      }),
    );
  }
  expect(screen.getByRole("log").textContent?.includes("match 8/199 ")).toBe(true);
  expect(screen.getByText(/최근 검색 결과 \d+줄/)).toBeVisible();
  expect(screen.queryByText("이전 결과")).toBeNull();
  fireEvent.click(screen.getByText("실시간 로그"));
  expect(screen.queryByText(/최근 검색 결과/)).toBeNull();
  expect(screen.getByText("live row")).toBeVisible();
});

test("a filtered-out page advances the cursor without resetting the visible results", async () => {
  const { wire } = await setup();
  fireEvent.change(screen.getByLabelText("로그 검색"), { target: { value: "match" } });
  fireEvent.change(screen.getByLabelText("스트림"), { target: { value: "stderr" } });
  const page = async (offset: number, stream: string) => {
    fireEvent.click(screen.getByText(offset === 2 ? "지난 로그 검색" : "이전 결과"));
    await act(async () =>
      wire.reply("logs.search", {
        items: [{ src: source, ts: "2026-10-20T00:00:00Z", text: `match ${offset}`, stream }],
        nextCursor: offset ? { sources: [{ source, identity: "a", stream: "stdout", offset }] } : null,
      }),
    );
  };
  await page(2, "stderr");
  const log = screen.getByRole("log");
  await page(1, "stdout");
  expect(screen.getByRole("log")).toBe(log);
  expect(log).toHaveTextContent("match 2");
  await page(0, "stderr");
  expect(wire.request("logs.search", -1).params).toMatchObject({ before: { sources: [{ offset: 1 }] } });
  expect(screen.getByRole("log")).toHaveTextContent(/match 0.*match 2/);
  expect(screen.queryByText("match 1")).toBeNull();
});

test("search stream filtering is local and changing sources ignores a pending search response", async () => {
  const { wire } = await setup();
  fireEvent.change(screen.getByLabelText("로그 검색"), { target: { value: "match" } });
  fireEvent.change(screen.getByLabelText("스트림"), { target: { value: "stderr" } });
  fireEvent.click(screen.getByRole("button", { name: "지난 로그 검색" }));
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  const line = { src: source, ts: "2026-10-20T00:00:00Z", stream: "stdout", text: "hidden match" };
  await act(async () =>
    wire.reply("logs.search", {
      items: [line, { ...line, stream: "stderr", text: "visible match" }],
      nextCursor: null,
    }),
  );
  expect(await screen.findByText("visible match")).toBeInTheDocument();
  expect(screen.queryByText("hidden match")).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "지난 로그 검색" }));
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(2));
  fireEvent.click(screen.getByRole("button", { name: "run:r 소스 제거" }));
  await act(async () =>
    wire.reply("logs.search", { items: [{ ...line, stream: "stderr", text: "stale match" }], nextCursor: null }),
  );
  expect(screen.queryByText("stale match")).not.toBeInTheDocument();
  expect(screen.getByText("로그 소스를 추가해 주세요.")).toBeInTheDocument();
});

test("log source picker lists runs and containers by friendly name and labels added chips", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <LogView sources={[source]} owner={{ kind: "project", id: "p" }} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  await act(async () => wire.reply("logs.open", { streamId: 7 }));
  fireEvent.click(screen.getByRole("button", { name: "소스 추가" }));
  await waitFor(() => expect(wire.requests("runtime.runs")).toHaveLength(1));
  await act(async () =>
    wire.reply("runtime.runs", {
      rev: "1",
      items: [
        {
          id: "run-99990000",
          projectId: "p",
          defId: "api-server",
          kind: "service",
          state: "running",
          target: "linux",
          pid: 10,
          attemptId: "a1",
          restarts: 0,
          startedMs: 1,
          endedMs: null,
          ready: true,
          exit: null,
          ports: [],
          windows: null,
          worktree: null,
          agentId: null,
        },
      ],
    }),
  );
  const runPicker = await screen.findByLabelText("실행 선택");
  fireEvent.change(runPicker, { target: { value: "run-99990000" } });
  fireEvent.click(screen.getByRole("button", { name: "추가" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  expect(screen.getByText("api-server (run-9999)")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "소스 추가" }));
  fireEvent.change(screen.getByLabelText("소스 종류"), { target: { value: "container" } });
  await waitFor(() => expect(wire.requests("runtime.containers")).toHaveLength(1));
  await act(async () =>
    wire.reply("runtime.containers", {
      available: true,
      items: [{ id: "cid-1", name: "postgres-dev", state: "running", image: "postgres", projectId: "p" }],
    }),
  );
  const containerPicker = await screen.findByLabelText("컨테이너 선택");
  fireEvent.change(containerPicker, { target: { value: "cid-1" } });
  fireEvent.click(screen.getByRole("button", { name: "추가" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(3));
  expect(screen.getByText("컨테이너: postgres-dev")).toBeInTheDocument();
});

test("removing output colours toggles the rendered stream and preserves the preference on remount", async () => {
  const first = await setup();
  const toggle = screen.getByRole("button", { name: "출력 색상 끄기" });
  fireEvent.click(toggle);
  try {
    expect(toggle).toHaveAttribute("aria-pressed", "true");
    expect(localStorage.getItem("devbox.logColors")).toBe("off");
    act(() => deliver(first.wire, "\x1b[1;31mred\x1b[0m"));
    const output = await screen.findByText("red");
    expect(output.style.color).toBe("");
    expect(output.style.fontWeight).toBe("bold");
    first.view.unmount();
    await setup();
    expect(screen.getByRole("button", { name: "출력 색상 끄기" })).toHaveAttribute("aria-pressed", "true");
  } finally {
    fireEvent.click(screen.getByRole("button", { name: "출력 색상 끄기" }));
  }
});
