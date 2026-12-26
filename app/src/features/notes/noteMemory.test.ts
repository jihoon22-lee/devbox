import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { MAX_FAVORITES, MAX_RECENT, MAX_VAULTS, noteMemory, useVaultNotes } from "./noteMemory";
import { noteKey } from "./notePaths";
import { NotesWire } from "./test-wire";

const KEY = "devbox.notes";
const stored = () => JSON.parse(localStorage.getItem(KEY)!) as { version: number; vaults: Record<string, never> };
const of = (vault: string) => stored().vaults[vault] as unknown as { favorites: string[]; recent: string[] };
const seed = (value: unknown) => localStorage.setItem(KEY, typeof value === "string" ? value : JSON.stringify(value));

beforeEach(() => localStorage.clear());
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

/** `useVaultNotes` of the vault `/v`. */
function hook() {
  const wire = new NotesWire();
  wire.handlers["system.info"] = () => ({ notesVaultReal: "/v" });
  const wrapper = ({ children }: { children: ReactNode }) =>
    createElement(RpcProvider, { client: wire.client, children });
  return { wire, ...renderHook(() => useVaultNotes(), { wrapper }) };
}

test("two vaults do not mix", () => {
  noteMemory.favorite("/a", "plan.md", true);
  noteMemory.opened("/b", "today.md");
  expect(stored().version).toBe(1);
  expect(of("/a")).toEqual({ favorites: ["plan.md"], recent: [] });
  expect(of("/b")).toEqual({ favorites: [], recent: ["today.md"] });
});

test("moving a folder moves what is inside it, and nothing that only starts with its name", () => {
  for (const path of ["운영계획.md", "운영/c.md", "운영/b.md", "운영/장애/a.md"]) noteMemory.favorite("/v", path, true);
  for (const path of ["운영/b.md", "운영/점검.md"]) noteMemory.opened("/v", path);
  const move = () => noteMemory.moved("/v", noteKey("운영"), noteKey("기록/운영"));
  move();
  const after = {
    favorites: ["기록/운영/장애/a.md", "기록/운영/b.md", "기록/운영/c.md", "운영계획.md"],
    recent: ["기록/운영/점검.md", "기록/운영/b.md"],
  };
  expect(of("/v")).toEqual(after);
  move();
  expect(of("/v")).toEqual(after);
});

test("a move onto a path that is already listed leaves one entry", () => {
  noteMemory.opened("/v", "b.md");
  noteMemory.opened("/v", "a.md");
  noteMemory.moved("/v", noteKey("a.md"), noteKey("b.md"));
  expect(of("/v").recent).toEqual(["b.md"]);
});

test("a move under another root changes nothing", () => {
  noteMemory.favorite("/v", "a.md", true);
  noteMemory.moved("/v", { root: "project", path: "a.md" }, { root: "project", path: "b.md" });
  expect(of("/v").favorites).toEqual(["a.md"]);
});

test("a version that is not known is neither read nor written over", async () => {
  const newer = JSON.stringify({ version: 2, vaults: { "/v": { favorites: ["a.md"], recent: [] } } });
  seed(newer);
  noteMemory.opened("/v", "b.md");
  noteMemory.favorite("/v", "b.md", true);
  noteMemory.forget("/v", "a.md");
  noteMemory.moved("/v", noteKey("a.md"), noteKey("c.md"));
  expect(localStorage.getItem(KEY)).toBe(newer);
  const { result, wire } = hook();
  await waitFor(() => expect(wire.requests("system.info")).toHaveLength(1));
  await waitFor(() => expect(result.current).toEqual({ vault: "/v", favorites: [], recent: [] }));
});

test("text that is not JSON starts from nothing, and only broken entries are dropped", () => {
  seed("{");
  noteMemory.opened("/v", "a.md");
  expect(of("/v").recent).toEqual(["a.md"]);
  seed({ version: 1, vaults: { "/v": { favorites: ["a.md", 3, "../x.md", "/x.md", "a.md", "b.md"], recent: "no" } } });
  noteMemory.opened("/v", "c.md");
  expect(of("/v")).toEqual({ favorites: ["a.md", "b.md"], recent: ["c.md"] });
});

test("a favourite another window added in between stays", () => {
  noteMemory.favorite("/v", "a.md", true);
  seed({ version: 1, vaults: { "/v": { favorites: ["b.md", "a.md"], recent: [] } } });
  noteMemory.favorite("/v", "c.md", true);
  expect(of("/v").favorites).toEqual(["c.md", "b.md", "a.md"]);
});

test("the oldest recent note and the vault longest unused are pushed out", () => {
  for (let i = 0; i <= MAX_RECENT; i++) noteMemory.opened("/0", `${i}.md`);
  expect(of("/0").recent).toHaveLength(MAX_RECENT);
  expect(of("/0").recent).not.toContain("0.md");
  for (let i = 1; i < MAX_VAULTS; i++) noteMemory.opened(`/${i}`, "a.md");
  noteMemory.opened("/0", "1.md");
  noteMemory.opened("/8", "a.md");
  expect(Object.keys(stored().vaults)).toEqual(["/2", "/3", "/4", "/5", "/6", "/7", "/0", "/8"]);
});

test("the favourite over the limit is refused", () => {
  for (let i = 0; i < MAX_FAVORITES; i++) expect(noteMemory.favorite("/v", `${i}.md`, true)).toBe(true);
  expect(noteMemory.favorite("/v", "more.md", true)).toBe(false);
  expect(noteMemory.favorite("/v", "0.md", true)).toBe(true);
  expect(noteMemory.favorite("/v", "0.md", false)).toBe(true);
  expect(of("/v").favorites).toHaveLength(MAX_FAVORITES - 1);
});

test("a popout writes nothing", () => {
  window.name = "popout-note-61";
  try {
    noteMemory.opened("/v", "a.md");
    expect(localStorage.getItem(KEY)).toBeNull();
  } finally {
    window.name = "";
  }
});

test("the lists are those of the vault the daemon names, and follow this and other windows", async () => {
  seed({ version: 1, vaults: { "/v": { favorites: ["a.md"], recent: [] } } });
  const { result } = hook();
  expect(result.current).toEqual({ favorites: [], recent: [] });
  await waitFor(() => expect(result.current).toEqual({ vault: "/v", favorites: ["a.md"], recent: [] }));
  act(() => noteMemory.opened("/v", "b.md"));
  expect(result.current.recent).toEqual(["b.md"]);
  act(() => {
    seed({ version: 1, vaults: { "/v": { favorites: [], recent: [] } } });
    window.dispatchEvent(new StorageEvent("storage", { key: KEY }));
  });
  expect(result.current.favorites).toEqual([]);
});

test("a store that cannot be written is remembered in this window only, without a word", () => {
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("full");
  });
  expect(noteMemory.favorite("/full", "a.md", true)).toBe(true);
  expect(noteMemory.favorite("/full", "b.md", true)).toBe(true);
  vi.restoreAllMocks();
  noteMemory.opened("/full", "c.md");
  expect(of("/full")).toEqual({ favorites: ["b.md", "a.md"], recent: ["c.md"] });
});
