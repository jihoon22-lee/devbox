import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { UserUnitInfo } from "../../rpc/gen/rpc";
import { METHOD_INFO } from "../../rpc/gen/rpc";
import { activePane } from "../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { RunsRoute } from "./RunsRoute";
import { useRunFilters } from "./runFilterStore";
import { useSystemView } from "./systemView";
import { RunWire } from "./test-wire";
import { UnitSection } from "./UnitSection";

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useRunFilters.getState().clear();
  useSystemView.setState({ view: "ports" });
  useCurrentProject.setState({ id: undefined, unlinked: false });
});
afterEach(() => {
  resetWorkbench();
  useCurrentProject.setState({ id: undefined, unlinked: false });
});

const unit = (name: string, over: Partial<UserUnitInfo> = {}): UserUnitInfo => ({
  name,
  description: "",
  loadState: "loaded",
  activeState: "active",
  subState: "running",
  kind: "service",
  ...over,
});
const units = [
  unit("app-web.service", { projectId: "p" }),
  unit("app-backup.timer", {
    kind: "timer",
    subState: "waiting",
    nextElapseMs: new Date(2026, 11, 25, 9, 5).getTime(),
  }),
  unit("broken.service", { activeState: "failed", subState: "failed" }),
];
function show(over: Partial<RunWire["units"]> = {}) {
  const wire = new RunWire();
  wire.containers = [];
  wire.projects = [{ id: "p", name: "alpha", path: "/work/alpha", favorite: false, addedMs: 1 }];
  wire.units = { available: true, items: units, projectsUnavailable: false, truncated: false, ...over };
  renderSection(<RunsRoute />, { client: wire.client });
  return wire;
}
const section = () => screen.findByRole("region", { name: "사용자 서비스" });
const names = () =>
  within(screen.getByRole("region", { name: "사용자 서비스" }))
    .queryAllByRole("button")
    .map((item) => item.textContent);

test("units are listed last with their state, next time and project, and only their names can be pressed", async () => {
  const wire = show();
  const found = await section();
  expect(within(found).getByRole("heading", { name: "사용자 서비스 3" })).toBeVisible();
  expect(within(found).getByText("서비스 · 실행 중 (active/running) · alpha")).toBeVisible();
  expect(within(found).getByText("타이머 · 대기 중 (active/waiting) · 다음 12월 25일 09:05")).toBeVisible();
  expect(names()).toEqual(["app-web.service", "app-backup.timer", "broken.service"]);
  expect(within(found).queryByRole("group")).toBeNull();
  const all = screen.getAllByRole("region").map((region) => region.getAttribute("aria-label"));
  expect(all.indexOf("사용자 서비스")).toBeGreaterThan(all.indexOf("컨테이너"));

  await userEvent.click(within(found).getByRole("button", { name: "app-web.service" }));
  expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "page", name: "system" });
  expect(useSystemView.getState().view).toBe("units");
  const sent = wire.sent.map((message) => message.method as keyof typeof METHOD_INFO | undefined);
  expect(sent.filter((method) => method && METHOD_INFO[method]?.kind === "mutation")).toEqual([]);
});

test("a scope keeps its own units, and a scope without any draws no group", async () => {
  useCurrentProject.setState({ id: "p" });
  show();
  await section();
  expect(names()).toEqual(["app-web.service"]);
  act(() => useCurrentProject.getState().showUnlinked());
  expect(names()).toEqual(["app-backup.timer", "broken.service"]);
  act(() => useCurrentProject.setState({ id: "q", unlinked: false }));
  expect(screen.queryByRole("region", { name: "사용자 서비스" })).toBeNull();
});

test.each([
  [{ state: "live" }, ["app-web.service"]],
  [{ state: "failed" }, ["broken.service"]],
  [{ state: "other" }, ["app-backup.timer"]],
  [{ text: "BACK", kind: "unit" }, ["app-backup.timer"]],
] as const)("the filter %o acts on units", async (filter, expected) => {
  show();
  await section();
  act(() => useRunFilters.getState().set(filter));
  expect(names()).toEqual(expected);
});

test("a truncated list says so", async () => {
  show({ truncated: true });
  expect(await within(await section()).findByText("서비스와 타이머가 많아 일부만 표시합니다.")).toBeVisible();
});

test.each([undefined, "p"])("an unread project list is one group of unknown owner (scope %s)", async (id) => {
  useCurrentProject.setState({ id });
  show({ projectsUnavailable: true, items: units.slice(1) });
  expect(await within(await section()).findByText("소속 확인 불가 2개")).toBeVisible();
  expect(names()).toEqual(["app-backup.timer", "broken.service"]);
});

test("[미연결] with an unread project list lists no unit and claims nothing", async () => {
  useCurrentProject.getState().showUnlinked();
  show({ projectsUnavailable: true });
  const found = await section();
  expect(
    await within(found).findByText("프로젝트 목록을 읽지 못해 어느 서비스가 미연결인지 알 수 없습니다."),
  ).toBeVisible();
  expect(names()).toEqual([]);
  expect(screen.queryByText("미연결 항목이 없습니다.")).toBeNull();
});

test("an unreachable manager is said, and the earlier rows stay", async () => {
  const wire = show();
  await section();
  wire.units = {
    available: false,
    reason: "managerUnavailable",
    items: [],
    projectsUnavailable: false,
    truncated: false,
  };
  act(() => useRunFilters.getState().set({ kind: "service" }));
  await waitFor(() => expect(screen.queryByRole("region", { name: "사용자 서비스" })).toBeNull());
  act(() => useRunFilters.getState().set({ kind: "" }));
  expect(await within(await section()).findByText(/systemd 사용자 관리자에 연결하지 못해/)).toBeVisible();
  expect(names()).toEqual(["app-web.service", "app-backup.timer", "broken.service"]);
});

test("a failed read says what the system pane says, with [다시 시도]", async () => {
  const wire = new RunWire();
  wire.unitsError = "observe.source_unavailable";
  renderSection(<RunsRoute />, { client: wire.client });
  const found = await section();
  expect(
    await within(found).findByText(
      "systemd 사용자 관리자가 제때 답하지 않았거나 답을 읽지 못해 사용자 서비스를 불러오지 못했습니다",
    ),
  ).toBeVisible();
  expect(within(found).getByText("systemctl --user status", { selector: "code" })).toBeVisible();
  wire.unitsError = undefined;
  wire.units = { available: true, items: units, projectsUnavailable: false, truncated: false };
  await userEvent.click(within(found).getByRole("button", { name: "다시 시도" }));
  expect(await within(found).findByRole("button", { name: "app-web.service" })).toBeVisible();
});

test("a held service name cannot follow an owner replacement", async () => {
  const page = (projectId: string) => (
    <UnitSection
      projects={[]}
      read={{ retry: () => {} }}
      view={{ unknown: false, rows: [unit("web.service", { projectId })] }}
    />
  );
  const view = render(page("p"));
  const user = userEvent.setup();
  const before = screen.getByRole("button", { name: "web.service" });
  before.focus();
  await user.keyboard("[Space>]");
  view.rerender(page("q"));
  await user.keyboard("[/Space]");
  expect(screen.getByRole("button", { name: "web.service" })).not.toBe(before);
  expect(useSystemView.getState().view).toBe("ports");
});
