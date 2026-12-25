import { act, cleanup, render } from "@testing-library/react";
import type { UnavailableReason } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useLayout } from "../../shell/layout";
import type { Scope } from "../projects/store";
import { unreadText } from "./overview";
import type { RunFilter } from "./runFilterStore";
import { RunWire } from "./test-wire";
import { useOverview } from "./useOverview";

let hidden = false;
let latest: ReturnType<typeof useOverview>;
const everything: Scope = { kind: "all" };
const none: RunFilter = { text: "", state: "", kind: "" };
const at = new Date(2026, 11, 24, 15, 12).getTime();
const missed = [
  { owner: { kind: "project" as const, id: "a" }, reason: { kind: "notReached" as const }, lastReadMs: at },
];

beforeEach(() => {
  vi.useFakeTimers();
  hidden = false;
  useLayout.setState({ listCollapsed: false, listAutoCollapsed: false });
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => (hidden ? "hidden" : "visible"));
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

async function wait(ms = 1) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

function Screen() {
  latest = useOverview(everything, none);
  return <span>{latest.data?.rows.length}</span>;
}
async function mount(wire = new RunWire()) {
  render(
    <RpcProvider client={wire.client}>
      <Screen />
    </RpcProvider>,
  );
  await wait();
  await wait(2_000);
  return wire;
}
const reads = (wire: RunWire) => wire.requests("runtime.overview").length;
/** The daemon's answer changes, and its event asks for it. */
async function changed(wire: RunWire, rev: string) {
  wire.readMs++;
  await act(async () => wire.changed(rev));
  await wait();
}
async function setHidden(value: boolean) {
  await act(async () => {
    hidden = value;
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await wait();
}
const collapse = async (value: boolean) => {
  await act(async () => useLayout.setState({ listCollapsed: value }));
  await wait();
};

test.each([
  ["a hidden window", setHidden],
  ["a collapsed list", collapse],
] as const)("%s reads nothing, and showing it again reads once", async (_, leave) => {
  for (const change of [false, true]) {
    const wire = await mount();
    const before = reads(wire);
    await leave(true);
    if (change) await changed(wire, "2");
    await wait(60_000);
    expect(reads(wire)).toBe(before);
    await leave(false);
    await wait(5_000);
    expect(reads(wire)).toBe(before + 1);
    cleanup();
  }
});

test.each([
  ["a hidden window", setHidden],
  ["a collapsed list", collapse],
] as const)("%s answers no reveal with the rows it read before", async (_, leave) => {
  await mount();
  expect(latest.fetching).toBe(false);
  await leave(true);
  expect(latest.data).toBeDefined();
  expect(latest.fetching).toBe(true);
});

test("retry() after an action reads at once, inside the interval", async () => {
  const wire = await mount();
  await changed(wire, "2");
  const before = reads(wire);
  await act(async () => latest.retry());
  await wait();
  expect(reads(wire)).toBe(before + 1);
});

test("while a project is unread the list is read every 30 seconds, and no longer once all are read", async () => {
  const wire = new RunWire();
  wire.unavailable = [{ owner: { kind: "project", id: "a" }, reason: { kind: "config" } }];
  await mount(wire);
  expect(latest.unread).toHaveLength(1);
  const before = reads(wire);
  wire.readMs++;
  // The interval began with the first answer, two seconds ago.
  await wait(27_000);
  expect(reads(wire)).toBe(before);
  await wait(2_000);
  expect(reads(wire)).toBe(before + 1);
  wire.unavailable = [];
  wire.readMs++;
  await wait(30_000);
  expect(latest.unread).toEqual([]);
  const after = reads(wire);
  await wait(120_000);
  expect(reads(wire)).toBe(after);
});

test("a project that was not reached once is read again within a second and said nothing about", async () => {
  const wire = await mount();
  const before = reads(wire);
  wire.unavailable = missed;
  wire.readMs++;
  // The answer of this read is the first to miss the project; the one after it finds it.
  await act(async () => latest.retry());
  wire.holdOverview = true;
  await wait(1_000);
  expect(latest.unread).toEqual([]);
  expect(reads(wire)).toBe(before + 2);
  await act(async () =>
    wire.reply("runtime.overview", {
      ...wire.overview(wire.request("runtime.overview").params as never),
      unavailable: [],
      readMs: 100,
    }),
  );
  await wait(60_000);
  expect(latest.unread).toEqual([]);
  expect(reads(wire)).toBe(before + 2);
});

test("a project not reached twice in a row is unread, and then read every 30 seconds", async () => {
  const wire = await mount();
  const before = reads(wire);
  wire.unavailable = missed;
  wire.readMs++;
  await act(async () => latest.retry());
  wire.readMs++;
  await wait(1_100);
  expect(reads(wire)).toBe(before + 2);
  expect(latest.unread).toEqual(missed);
  expect(unreadText(latest.unread[0]!, "alpha")).toBe("alpha: 아직 읽지 못했습니다. 15:12에 읽은 목록입니다.");
  await wait(29_000);
  expect(reads(wire)).toBe(before + 2);
  wire.readMs++;
  await wait(1_500);
  expect(reads(wire)).toBe(before + 3);
});

test.each<[UnavailableReason, string]>([
  [{ kind: "folder" }, "프로젝트 폴더를 열 수 없습니다."],
  [{ kind: "config" }, ".devbox/devbox.toml을 읽을 수 없습니다."],
  [
    { kind: "definition", id: "web", reason: "dependency cycle" },
    "‘web’ 정의가 올바르지 않습니다. 명령과 의존 관계, 예약 시각을 확인해 주세요.",
  ],
  [{ kind: "timeout" }, "폴더가 제때 답하지 않았습니다."],
  [{ kind: "failed" }, "실행 설정을 읽지 못했습니다."],
])("why %o could not be read", (reason, text) => {
  const owner = { kind: "project" as const, id: "a" };
  expect(unreadText({ owner, reason, lastReadMs: at }, "alpha")).toBe(`alpha: ${text} 15:12에 읽은 목록입니다.`);
  expect(unreadText({ owner, reason })).toBe(`a: ${text} 실행 중인 것만 보입니다.`);
});
