import { afterEach, vi } from "vitest";

const KEY = "devbox.toolFavourites";
const load = async () => {
  vi.resetModules();
  return (await import("./favourites")).useFavouriteTools;
};
afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
});

it("keeps favourites in the order they were added and saves them for this PC", async () => {
  const store = await load();
  store.getState().toggle("tool.claude");
  store.getState().toggle("tool.git");
  expect(store.getState().ids).toEqual(["tool.claude", "tool.git"]);
  expect((await load()).getState().ids).toEqual(["tool.claude", "tool.git"]);
  store.getState().toggle("tool.claude");
  expect(JSON.parse(localStorage.getItem(KEY)!)).toEqual({ state: { ids: ["tool.git"] }, version: 0 });
});

it("works in memory while the storage is blocked", async () => {
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new Error("blocked");
  });
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("blocked");
  });
  const store = await load();
  store.getState().toggle("tool.node");
  expect(store.getState().ids).toEqual(["tool.node"]);
});

it("reads a damaged value as no favourites", async () => {
  localStorage.setItem(KEY, JSON.stringify({ state: { ids: "tool.git" }, version: 0 }));
  expect((await load()).getState().ids).toEqual([]);
});
