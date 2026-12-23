import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { useCurrentProject } from "../features/projects/store";
import {
  forgetWorkspace,
  readWorkspace,
  setWorkspaceEnabled,
  useWorkspace,
  writeWorkspace,
} from "../features/projects/workspace";
import { bindProjectPanels, useLayout } from "./layout";
import { useAutoCollapse } from "./useAutoCollapse";

const switchTo = (id: string | undefined) => useCurrentProject.getState().set(id);
let unbind: (() => void) | undefined;
beforeEach(() => {
  localStorage.clear();
  setWorkspaceEnabled(true);
  switchTo(undefined);
  vi.stubGlobal("innerHeight", 900);
  useLayout.setState({
    listWidth: 254,
    listCollapsed: false,
    listAutoCollapsed: false,
    bottomOpen: false,
    restoreBottom: false,
    bottomTab: "terminal",
    bottomHeight: 220,
  });
});
afterEach(() => {
  unbind?.();
  unbind = undefined;
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});
test("switch, reload and leave a project without mixing its panels with global preferences", () => {
  unbind = bindProjectPanels();
  switchTo("a");
  useLayout.getState().setListWidth(327);
  useLayout.getState().toggleList();
  useLayout.getState().setBottomHeight(377);
  useLayout.getState().setBottomTab("logs");
  useLayout.getState().toggleBottom();
  useLayout.setState({ listAutoCollapsed: true });
  expect(readWorkspace("a", "panels")).toEqual({
    listWidth: 327,
    listCollapsed: true,
    bottomHeight: 377,
    bottomTab: "logs",
    bottomOpen: true,
  });
  switchTo("b");
  expect(useLayout.getState()).toMatchObject({
    listWidth: 254,
    bottomOpen: false,
    bottomTab: "terminal",
    listAutoCollapsed: true,
  });
  useLayout.getState().setListWidth(440);
  useLayout.getState().toggleBottom();
  switchTo("a");
  expect(useLayout.getState()).toMatchObject({
    listWidth: 327,
    bottomTab: "logs",
    bottomHeight: 377,
    bottomOpen: true,
    restoreBottom: true,
  });
  unbind();
  unbind = bindProjectPanels();
  expect(useLayout.getState().bottomHeight).toBe(377);
  switchTo("b");
  expect(useLayout.getState()).toMatchObject({
    listWidth: 440,
    bottomTab: "terminal",
    bottomOpen: true,
    restoreBottom: true,
  });
  switchTo(undefined);
  expect(useLayout.getState()).toMatchObject({
    listWidth: 254,
    bottomOpen: false,
    bottomTab: "terminal",
    bottomHeight: 220,
  });
  expect(JSON.parse(localStorage.getItem("devbox.layout")!).state.listWidth).toBe(254);
});
test("a stored panel cannot replace functions, bypass clamping or trigger automatic creation", () => {
  writeWorkspace("invalid", "panels", {
    listWidth: 5,
    bottomHeight: 9999,
    bottomTab: "unsafe",
    listAutoCollapsed: true,
    bottomOpen: true,
    restoreBottom: false,
    toggleList: 0,
  });
  switchTo("invalid");
  unbind = bindProjectPanels();
  expect(useLayout.getState()).toMatchObject({
    listWidth: 180,
    bottomHeight: 600,
    bottomTab: "terminal",
    listAutoCollapsed: false,
    restoreBottom: true,
  });
  expect(typeof useLayout.getState().toggleList).toBe("function");
  forgetWorkspace("invalid");
  switchTo(undefined);
  expect(readWorkspace("invalid", "panels")).toBeUndefined();
});
test.each([
  [900, 600, false],
  [690, 810, true],
] as const)("switching uses the observed frame at UI zoom (%i, %i)", (viewport, frameHeight, expected) => {
  vi.stubGlobal("innerHeight", viewport);
  const frame = document.createElement("div");
  Object.defineProperty(frame, "clientHeight", { value: frameHeight });
  const ref = { current: frame };
  const view = renderHook(() => useAutoCollapse(ref));
  writeWorkspace("zoom", "panels", { bottomOpen: true, bottomTab: "logs" });
  unbind = bindProjectPanels();
  switchTo("other");
  switchTo("zoom");
  expect(useLayout.getState().bottomOpen).toBe(expected);
  view.unmount();
});
test("a narrow window hides the bottom panel without overwriting the saved choice", () => {
  vi.stubGlobal("innerHeight", 690);
  writeWorkspace("a", "panels", { bottomOpen: true, bottomTab: "problems" });
  unbind = bindProjectPanels();
  switchTo("a");
  expect(useLayout.getState().bottomOpen).toBe(false);
  useLayout.getState().setListWidth(320);
  switchTo("b");
  vi.stubGlobal("innerHeight", 870);
  switchTo("a");
  expect(useLayout.getState()).toMatchObject({ bottomOpen: true, bottomTab: "problems" });
});
test.each([null, "devbox.workspace.enabled"])("clearing preferences elsewhere is not an opt-in (%s)", (key) => {
  unbind = bindProjectPanels();
  setWorkspaceEnabled(false);
  if (key) localStorage.removeItem(key);
  else localStorage.clear();
  window.dispatchEvent(new StorageEvent("storage", { key, newValue: null }));
  expect(useWorkspace.getState().enabled).toBe(false);
});

test("a change in another window blocks pending writes even before the preference event arrives", () => {
  unbind = bindProjectPanels();
  switchTo("p");
  localStorage.setItem("devbox.workspace.enabled", "false");
  useLayout.getState().setListWidth(394);
  writeWorkspace("p", "files", { tabs: [{ path: "private.md" }] });
  writeWorkspace("p", "run", { runId: "late" });
  expect(Object.keys(localStorage).filter((key) => key.startsWith("devbox.workspace.v1."))).toEqual([]);
  window.dispatchEvent(new StorageEvent("storage", { key: "devbox.workspace.enabled", newValue: "false" }));
  expect(useWorkspace.getState().enabled).toBe(false);
  localStorage.setItem("devbox.workspace.enabled", "true");
  window.dispatchEvent(new StorageEvent("storage", { key: "devbox.workspace.enabled", newValue: "true" }));
  expect(useWorkspace.getState().enabled).toBe(true);
  useLayout.getState().setListWidth(302);
  expect(readWorkspace("p", "panels")).toMatchObject({ listWidth: 302 });
});

test("a disabled or inaccessible store never prevents a switch", () => {
  unbind = bindProjectPanels();
  switchTo("a");
  useLayout.getState().setListWidth(390);
  setWorkspaceEnabled(false);
  switchTo("b");
  useLayout.getState().setListWidth(290);
  switchTo("a");
  expect(useLayout.getState().listWidth).toBe(290);
  expect(localStorage.getItem("devbox.workspace.v1.panels.a")).toBeNull();
  setWorkspaceEnabled(true);
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw Error("denied");
  });
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw Error("denied");
  });
  expect(() => {
    switchTo("b");
    useLayout.getState().setListWidth(444);
  }).not.toThrow();
  expect(useLayout.getState().listWidth).toBe(444);
  expect(useWorkspace.getState().unavailable).toBe(true);
});
test("limit saved entries, tolerate corrupt data, and reject unsafe keys", () => {
  for (let i = 0; i < 70; i++) writeWorkspace("p" + i, "panels", { listWidth: 180 + i });
  expect(Object.keys(localStorage).filter((key) => key.startsWith("devbox.workspace.v1.panels."))).toHaveLength(64);
  expect(readWorkspace("p69", "panels")).toEqual({ listWidth: 249 });
  writeWorkspace("../bad", "panels", {});
  expect(readWorkspace("../bad", "panels")).toBeUndefined();
  localStorage.setItem("devbox.workspace.v1.panels.b", "[]!");
  expect(readWorkspace("b", "panels")).toBeUndefined();
});

test("leaving a project with remembering switched off counts an open bottom panel as restored", () => {
  setWorkspaceEnabled(false);
  unbind = bindProjectPanels();
  switchTo("a");
  useLayout.getState().toggleBottom();
  expect(useLayout.getState()).toMatchObject({ bottomOpen: true, restoreBottom: false });
  switchTo(undefined);
  // Restored, so the panel starts no shell by itself.
  expect(useLayout.getState()).toMatchObject({ bottomOpen: true, restoreBottom: true });
});
