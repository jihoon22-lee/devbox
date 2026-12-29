import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { useSettingsUi } from "./open";
import { history, method, mount, region, sample } from "./performance-fixture";
import { RunStoragePanel, useStorageSample } from "./RunStoragePanel";

const measured = (rows: number) => ({
  rev: "1",
  active: 0,
  activeServices: 0,
  storage: { rows, logFiles: 1, logBytes: rows * 10, recordBytes: 1000, partial: false },
});

class Wire extends ProjectWire {
  daemon = "first";
  override deliver(message: unknown) {
    if (message && typeof message === "object" && "type" in message && message.type === "welcome")
      return super.deliver({ ...message, daemonId: this.daemon });
    super.deliver(message);
  }
}

const refresh = () => screen.getByRole("button", { name: "다시 측정" });

test("storage history and the original measurement time survive leaving and reopening performance settings", async () => {
  const wire = mount();
  const panel = () => screen.getByRole("region", { name: "실행 이력과 로그" });
  const cpu = async (request: number, rows?: number) => {
    await waitFor(() => expect(wire.requests(method)).toHaveLength(request));
    const previous = wire.requests(history).length;
    await act(async () => wire.reply(method, sample));
    if (rows !== undefined) {
      await waitFor(() => expect(wire.requests(history)).toHaveLength(previous + 1));
      await act(async () => wire.reply(history, measured(rows)));
    }
    await waitFor(() => expect(refresh()).toBeEnabled());
  };
  await cpu(1);
  const first = Date.UTC(2026, 11, 27, 12, 30);
  const now = vi.spyOn(Date, "now").mockReturnValue(first);
  fireEvent.click(refresh());
  await cpu(2, 26);
  act(() => useSettingsUi.getState().setTab("general"));
  expect(screen.queryByRole("region", { name: "실행 이력과 로그" })).toBeNull();
  now.mockReturnValue(first + 60_000);
  act(() => useSettingsUi.getState().setTab("performance"));
  await cpu(3);
  expect(wire.requests(history)).toHaveLength(1);
  expect(panel()).toHaveTextContent("26건");
  expect(panel().querySelector("time")).toHaveAttribute("datetime", new Date(first).toISOString());
  fireEvent.click(refresh());
  await cpu(4, 28);
  expect(panel()).toHaveTextContent("+2건");
  expect(panel()).toHaveTextContent("로그 +20 B");
  expect(panel().querySelector("time")).toHaveAttribute("datetime", new Date(first + 60_000).toISOString());
});

test("a failed CPU sample still allows a separate storage result from the same click", async () => {
  const wire = mount();
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  await act(async () => wire.reply(method, sample));
  await screen.findByText("40.00 MiB");
  fireEvent.click(refresh());
  await waitFor(() => expect(wire.requests(method)).toHaveLength(2));
  expect(wire.requests(history)).toHaveLength(0);
  await act(async () => wire.fail(method));
  expect(await region("데몬 자원").findByRole("alert")).toHaveTextContent("데몬 자원을 측정하지 못했습니다");
  expect(wire.requests(history)).toHaveLength(1);
  expect(refresh()).toBeDisabled();
  await act(async () => wire.reply(history, measured(19)));
  expect(region("실행 이력과 로그").getByText("실행 기록 19건")).toBeVisible();
  expect(refresh()).toBeEnabled();
});

test.each(["hide", "leave tab", "reconnect", "replace daemon"])(
  "a manual CPU request abandoned on %s cannot start a storage scan after returning",
  async (scenario) => {
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
    const wire = new Wire();
    mount(wire);
    await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
    await act(async () => wire.reply(method, sample));
    await screen.findByText("40.00 MiB");
    fireEvent.click(refresh());
    await waitFor(() => expect(refresh()).toBeDisabled());
    const { id } = wire.request(method, 1);
    if (scenario === "hide") {
      visibility.mockReturnValue("hidden");
      fireEvent(document, new Event("visibilitychange"));
      expect(wire.sent).toContainEqual({ type: "cancel", id });
      visibility.mockReturnValue("visible");
      fireEvent(document, new Event("visibilitychange"));
    } else if (scenario === "leave tab") {
      act(() => useSettingsUi.getState().setTab("general"));
      expect(wire.sent).toContainEqual({ type: "cancel", id });
      act(() => useSettingsUi.getState().setTab("performance"));
    } else {
      act(() => wire.close());
      if (scenario === "replace daemon") wire.daemon = "second";
      act(() => wire.connect());
    }
    await waitFor(() => expect(wire.requests(method)).toHaveLength(3));
    await act(async () => wire.reply(method, { ...sample, cpuPercent: 3 }));
    expect(await screen.findByText("3.00%")).toBeVisible();
    await act(async () => wire.deliver({ type: "response", id, result: { ...sample, cpuPercent: 999 } }));
    expect(screen.getByText("3.00%")).toBeVisible();
    expect(wire.requests(history)).toHaveLength(0);
    expect(refresh()).toBeEnabled();
    fireEvent.click(refresh());
    await waitFor(() => expect(wire.requests(method)).toHaveLength(4));
    await act(async () => wire.reply(method, sample));
    await waitFor(() => expect(wire.requests(history)).toHaveLength(1));
    await act(async () => wire.reply(history, measured(23)));
    expect(region("실행 이력과 로그").getByText("실행 기록 23건")).toBeVisible();
  },
);

function Meter({ name, visible = true }: { name: string; visible?: boolean }) {
  const { sample, measure } = useStorageSample(visible);
  return (
    <section aria-label={name}>
      <button type="button" onClick={measure}>
        {name}
      </button>
      <RunStoragePanel sample={sample} />
    </section>
  );
}

test("hiding during a refresh preserves the displayed change or partial warning", async () => {
  const wire = new ProjectWire();
  const meter = (visible: boolean) => (
    <RpcProvider client={wire.client}>
      <Meter name="측정" visible={visible} />
    </RpcProvider>
  );
  const view = render(meter(true));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const read = () => fireEvent.click(screen.getByRole("button", { name: "측정" }));
  const finish = async (rows: number, partial = false) => {
    read();
    const value = measured(rows);
    value.storage.partial = partial;
    await act(async () => wire.reply(history, value));
  };
  const panel = screen.getByRole("region", { name: "실행 이력과 로그" });
  const interrupt = async () => {
    const shown = panel.textContent;
    read();
    const id = wire.request(history, -1).id;
    view.rerender(meter(false));
    expect(wire.sent).toContainEqual({ type: "cancel", id });
    view.rerender(meter(true));
    await act(async () => wire.deliver({ type: "response", id, result: measured(80) }));
    expect.soft(panel.textContent).toBe(shown);
  };
  await finish(26);
  await finish(28);
  expect(panel).toHaveTextContent("로그 +20 B");
  await interrupt();
  await finish(29, true);
  expect(panel).toHaveTextContent("일부 로그");
  await interrupt();
  await finish(31);
  expect(panel).toHaveTextContent("로그 +30 B");
  expect(wire.requests(history)).toHaveLength(6);
});

test("storage history ignores a late earlier request and never follows a client to a different daemon", async () => {
  const wire = new Wire();
  const meters = (names: string[]) => (
    <RpcProvider client={wire.client}>
      {names.map((name) => (
        <Meter key={name} name={name} />
      ))}
    </RpcProvider>
  );
  const view = render(meters(["A", "B"]));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const ask = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
  const finish = (index: number, rows: number) =>
    act(async () => wire.deliver({ type: "response", id: wire.requests(history)[index]!.id, result: measured(rows) }));
  // Equal wall-clock times cannot order concurrent requests.
  vi.spyOn(Date, "now").mockReturnValue(Date.UTC(2026, 11, 27, 12, 30));
  ask("A");
  ask("B");
  await finish(1, 80);
  await finish(0, 12);
  expect(screen.getByRole("region", { name: "A" })).toHaveTextContent("80건");
  view.rerender(meters(["C"]));
  expect(wire.requests(history)).toHaveLength(2);
  ask("C");
  await finish(2, 85);
  expect(screen.getByRole("region", { name: "C" })).toHaveTextContent("+5건");
  view.rerender(meters([]));
  act(() => wire.close());
  wire.daemon = "second";
  act(() => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  view.rerender(meters(["D"]));
  expect(screen.getByRole("region", { name: "D" })).not.toHaveTextContent("85건");
  ask("D");
  await finish(3, 100);
  expect(screen.getByRole("region", { name: "D" })).toHaveTextContent("100건");
  expect(screen.queryByText(/직전 전체 측정/)).toBeNull();
  ask("D");
  act(() => wire.close());
  wire.daemon = "third";
  act(() => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await finish(4, 101);
  ask("D");
  await act(async () => wire.fail(history));
  expect(screen.getByRole("alert")).toBeVisible();
  expect(screen.getByRole("region", { name: "D" }).querySelector("time")).toBeNull();
  ask("D");
  await finish(6, 120);
  expect(screen.getByRole("region", { name: "D" })).toHaveTextContent("120건");
  expect(screen.queryByText(/직전 전체 측정/)).toBeNull();
});

test("refresh keeps the last storage reading and change through a timeout, failure and retry", async () => {
  vi.useFakeTimers();
  try {
    const wire = mount();
    const panel = () => screen.getByRole("region", { name: "실행 이력과 로그" });
    const advance = async (ms = 50) =>
      act(async () => {
        await vi.advanceTimersByTimeAsync(ms);
      });
    const request = async () => {
      expect(refresh()).toBeEnabled();
      fireEvent.click(refresh());
      await advance();
      wire.reply(method, sample);
      await advance();
    };
    await advance();
    wire.reply(method, sample);
    await advance();
    for (const rows of [26, 28]) {
      await request();
      await act(async () => wire.reply(history, measured(rows)));
    }
    const at = panel().querySelector("time")?.dateTime;
    expect(at).toBeTruthy();
    const previous = () => {
      expect.soft(panel()).toHaveTextContent("28건");
      expect.soft(panel()).toHaveTextContent("로그 +20 B");
      expect.soft(panel().querySelector("time")?.dateTime).toBe(at);
    };
    await request();
    expect(within(panel()).getByRole("status")).toBeVisible();
    previous();
    const late = wire.request(history, -1);
    await advance(5100);
    expect(within(panel()).getByRole("alert")).toBeVisible();
    previous();
    await request();
    expect(within(panel()).queryByRole("alert")).toBeNull();
    await act(async () => wire.fail(history));
    expect(within(panel()).getByRole("alert")).toBeVisible();
    previous();
    await request();
    await act(async () => wire.deliver({ type: "response", id: late.id, result: measured(50) }));
    previous();
    await act(async () => wire.reply(history, measured(31)));
    expect(panel()).toHaveTextContent("31건");
    expect(panel()).toHaveTextContent("로그 +30 B");
    expect(within(panel()).queryByRole("alert")).toBeNull();
    expect(refresh()).toBeEnabled();
  } finally {
    vi.useRealTimers();
  }
});

test("run storage is read on demand and growth only compares complete measurements", async () => {
  const wire = mount();
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  await act(async () => wire.reply(method, sample));
  await screen.findByText("40.00 MiB");
  expect(wire.requests(history)).toHaveLength(0);
  const measure = async (request: number, rows: number, logBytes: number, partial = false) => {
    fireEvent.click(refresh());
    await waitFor(() => expect(wire.requests(method)).toHaveLength(request + 1));
    expect(wire.requests(history)).toHaveLength(request - 1);
    await act(async () => wire.reply(method, sample));
    await waitFor(() => expect(wire.requests(history)).toHaveLength(request));
    expect(wire.requests(history).at(-1)?.params).toEqual({ storage: true });
    await act(async () => {
      wire.reply(history, {
        rev: "1",
        active: 1,
        activeServices: 0,
        storage: { rows, logFiles: 3, logBytes, recordBytes: 1024, partial },
      });
    });
    await waitFor(() => expect(refresh()).toBeEnabled());
    return screen.getByRole("region", { name: "실행 이력과 로그" });
  };
  const mib = 1024 * 1024;
  expect(await measure(1, 23, 2 * mib)).toHaveTextContent("23건");
  expect(await measure(2, 24, 3 * mib)).toHaveTextContent("+1건");
  expect(await measure(3, 25, 5 * mib, true)).toHaveTextContent("일부");
  const latest = await measure(4, 26, 6 * mib);
  expect(latest).toHaveTextContent("+2건");
  expect(latest).toHaveTextContent("+3.00 MiB");
  act(() => wire.close());
  expect(latest).not.toHaveTextContent("26건");
});

test("log growth under one KiB survives hiding the same window without duplicating a walk", async () => {
  let visibility: DocumentVisibilityState = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visibility);
  vi.useFakeTimers();
  try {
    const wire = mount();
    const settle = async () =>
      act(async () => {
        await vi.advanceTimersByTimeAsync(45);
      });
    await settle();
    wire.reply(method, sample);
    await settle();
    for (const logBytes of [900, 937]) {
      fireEvent.click(refresh());
      await settle();
      wire.reply(method, sample);
      await settle();
      expect.soft(refresh()).toBeDisabled();
      wire.reply(history, {
        rev: "1",
        active: 0,
        activeServices: 0,
        storage: { rows: 1, logFiles: 1, logBytes, recordBytes: 4000, partial: false },
      });
      await settle();
      if (logBytes === 900) {
        visibility = "hidden";
        fireEvent(document, new Event("visibilitychange"));
        visibility = "visible";
        fireEvent(document, new Event("visibilitychange"));
        await settle();
        if (wire.requests(method).length === 3) wire.reply(method, sample);
        await settle();
        expect(wire.requests(history)).toHaveLength(1);
      }
    }
    expect(region("실행 이력과 로그").getByText(/직전 전체 측정/)).toHaveTextContent("로그 +37 B");
  } finally {
    vi.useRealTimers();
  }
});
