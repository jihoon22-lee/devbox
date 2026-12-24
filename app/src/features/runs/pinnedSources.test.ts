import { createPinnedLogSourcesStore, scopeOwner } from "./pinnedSources";

const KEY = "devbox.pinnedLogSources.v2";
const OLD = "devbox.pinnedLogSources";
const file = (path: string) => ({ kind: "file" as const, path });
const saved = () => JSON.parse(localStorage.getItem(KEY) ?? "null");
const seedOld = (byProject: unknown) => localStorage.setItem(OLD, JSON.stringify({ state: { byProject }, version: 0 }));

beforeEach(() => localStorage.clear());
afterEach(() => vi.restoreAllMocks());

test("a scope names the list it pins to", () => {
  expect(scopeOwner({ kind: "project", id: "a" })).toBe("project:a");
  expect(scopeOwner({ kind: "all" })).toBe("personal");
  expect(scopeOwner({ kind: "unlinked" })).toBe("personal");
});

test("pins persist by owner, without duplicates and without mixing", () => {
  const store = createPinnedLogSourcesStore();
  store.getState().set("project:alpha", [
    { kind: "run", runId: "r" },
    { kind: "run", runId: "r" },
  ]);
  store.getState().set("personal", [file("/me.log")]);
  store.getState().set("project:beta", [file("/beta.log")]);
  expect(saved()).toEqual({
    state: {
      byOwner: {
        "project:alpha": [{ kind: "run", runId: "r" }],
        personal: [file("/me.log")],
        "project:beta": [file("/beta.log")],
      },
    },
    version: 0,
  });
  const restored = createPinnedLogSourcesStore();
  restored.getState().clear("project:alpha");
  expect(createPinnedLogSourcesStore().getState().byOwner).toEqual({
    personal: [file("/me.log")],
    "project:beta": [file("/beta.log")],
  });
});

test("invalid persisted entries are discarded and oversized lists are bounded", () => {
  localStorage.setItem(
    KEY,
    JSON.stringify({
      state: {
        byOwner: {
          "project:p": [
            { kind: "file", path: "" },
            { kind: "unknown", id: "x" },
            { kind: "run", runId: 5 },
          ],
          "project:q": Array.from({ length: 12 }, (_, i) => ({ kind: "run", runId: String(i) })),
          q: [file("/no-owner.log")],
        },
      },
      version: 0,
    }),
  );
  const { byOwner } = createPinnedLogSourcesStore().getState();
  expect(Object.keys(byOwner)).toEqual(["project:q"]);
  expect(byOwner["project:q"]).toHaveLength(8);
});

test("old pins move to their projects and the old key goes", () => {
  seedOld({ a: [file("/a.log")], b: [file("/b.log")] });
  const moved = { "project:a": [file("/a.log")], "project:b": [file("/b.log")] };
  expect(createPinnedLogSourcesStore().getState().byOwner).toEqual(moved);
  expect(saved()).toEqual({ state: { byOwner: moved }, version: 0 });
  expect(localStorage.getItem(OLD)).toBeNull();
});

test("a write that throws keeps the old key and uses the pins in memory", () => {
  seedOld({ a: [file("/a.log")] });
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("full");
  });
  expect(createPinnedLogSourcesStore().getState().byOwner).toEqual({ "project:a": [file("/a.log")] });
  expect(localStorage.getItem(OLD)).not.toBeNull();
  expect(localStorage.getItem(KEY)).toBeNull();
});

test("with the new key the old one is not read", () => {
  seedOld({ a: [file("/a.log")] });
  localStorage.setItem(KEY, JSON.stringify({ state: { byOwner: { personal: [file("/me.log")] } }, version: 0 }));
  const read = vi.spyOn(Storage.prototype, "getItem");
  expect(createPinnedLogSourcesStore().getState().byOwner).toEqual({ personal: [file("/me.log")] });
  expect(read).not.toHaveBeenCalledWith(OLD);
});

test("storage failures preserve in-memory pins", () => {
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new Error("blocked");
  });
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("blocked");
  });
  const store = createPinnedLogSourcesStore();
  store.getState().set("project:p", [{ kind: "run", runId: "r" }]);
  expect(store.getState().byOwner["project:p"]).toEqual([{ kind: "run", runId: "r" }]);
});
