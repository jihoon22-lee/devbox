import { createCurrentProjectStore, scopeOf } from "./store";

const native = vi.hoisted(() => ({ label: "main" }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: native.label }) }));

test("selection survives reload, validates persisted type and tolerates blocked storage", () => {
  localStorage.clear();
  const first = createCurrentProjectStore();
  first.getState().set("owned-project");
  expect(createCurrentProjectStore().getState().id).toBe("owned-project");
  localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id: 3 }, version: 0 }));
  expect(createCurrentProjectStore().getState().id).toBeUndefined();
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw Error("blocked");
  });
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw Error("blocked");
  });
  const blocked = createCurrentProjectStore();
  expect(() => blocked.getState().set("safe")).not.toThrow();
  expect(blocked.getState().id).toBe("safe");
});

test("the scope is everything, unlinked or one project and survives reload", () => {
  localStorage.clear();
  const store = createCurrentProjectStore();
  const reloaded = () => scopeOf(createCurrentProjectStore().getState());
  expect(reloaded()).toEqual({ kind: "all" });
  store.getState().showUnlinked();
  expect(store.getState().id).toBeUndefined();
  expect(reloaded()).toEqual({ kind: "unlinked" });
  store.getState().set("a");
  expect(store.getState().unlinked).toBe(false);
  expect(reloaded()).toEqual({ kind: "project", id: "a" });
  store.getState().showUnlinked();
  store.getState().set(undefined);
  expect(reloaded()).toEqual({ kind: "all" });
  const saved = (state: unknown) => {
    localStorage.setItem("devbox.currentProject", JSON.stringify({ state, version: 0 }));
    return reloaded();
  };
  expect(saved({ id: "a", unlinked: true })).toEqual({ kind: "project", id: "a" });
  expect(saved({ id: " ", unlinked: "yes" })).toEqual({ kind: "all" });
});

test("a popout never writes the saved scope, the main window does", () => {
  localStorage.clear();
  const text = JSON.stringify({ state: { id: "gone" }, version: 0 });
  localStorage.setItem("devbox.currentProject", text);
  Object.assign(window, { __TAURI_INTERNALS__: {} });
  try {
    native.label = "popout-terminal-1";
    const popout = createCurrentProjectStore();
    // What the popout does when the project is gone from the list.
    popout.getState().set(undefined);
    expect(popout.getState().id).toBeUndefined();
    popout.persist.clearStorage();
    expect(localStorage.getItem("devbox.currentProject")).toBe(text);
    native.label = "main";
    createCurrentProjectStore().getState().set(undefined);
    expect(localStorage.getItem("devbox.currentProject")).not.toBe(text);
  } finally {
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  }
});
