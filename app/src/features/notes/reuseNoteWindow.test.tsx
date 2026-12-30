import { EditorView } from "@codemirror/view";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { TooltipProvider } from "../../ui";
import { keyId, memoryJournal } from "../documents/offlineJournal";
import { type DocumentsStore, useDocuments } from "../documents/store";
import { nativePopoutLabel, popoutLabel } from "../terminal/popout";
import * as peerBody from "./NoteBody";
import { requestNoteHandoff } from "./noteHandoff";
import { noteKey } from "./notePaths";
import { PopoutNote } from "./PopoutNote";
import { NotesSession } from "./session";
import { drawLines, NotesWire } from "./test-wire";

const native = vi.hoisted(() => ({
  label: "",
  windows: [] as string[],
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
  emitTo: vi.fn(async (label: string, event: string, payload: unknown) => {
    native.listeners.get(`${label}:${event}`)?.({ payload });
  }),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (name: string) => {
    if (name !== "popout_create") return;
    native.windows.push(native.label);
    return native.label;
  }),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ label: native.label, onCloseRequested: async () => () => {} }),
  getAllWindows: async () => native.windows.map((label) => ({ label })),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (event: string, callback: (event: { payload: unknown }) => void, { target }: { target: string }) => {
    const key = `${target}:${event}`;
    native.listeners.set(key, callback);
    return () => native.listeners.delete(key);
  },
  emitTo: native.emitTo,
}));

const key = noteKey("자료/개발 주간 회의 정리 2026.md");
const other = noteKey("다른 노트.md");
const peer = () => useDocuments.getState();
const editor = () => screen.getByRole("textbox", { name: "노트 편집기" });
const geometry = ["getClientRects", "getBoundingClientRect"] as const;
const saved = geometry.map((name) => Object.getOwnPropertyDescriptor(Range.prototype, name));
let wire: NotesWire;
let main: DocumentsStore;
let journal: ReturnType<typeof memoryJournal>;
let stop: () => void;
let openNotePopout: typeof import("./openNoteWindow").openNotePopout;

beforeAll(() => {
  // The sender resets its modules below. The lazy body must use the receiver's real RPC and document stores.
  vi.doMock(import("./NoteBody"), () => peerBody);
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
});
afterAll(() => {
  vi.doUnmock(import("./NoteBody"));
  geometry.forEach((name, i) => {
    const original = saved[i];
    if (original) Object.defineProperty(Range.prototype, name, original);
    else Reflect.deleteProperty(Range.prototype, name);
  });
});
beforeEach(async () => {
  vi.resetModules();
  main = (await import("../documents/store")).useDocuments.getState();
  expect(main).not.toBe(peer());
  ({ openNotePopout } = await import("./openNoteWindow"));
  wire = new NotesWire();
  journal = memoryJournal();
  wire.docs.write(key, "original");
  wire.docs.write(other, "next");
  stop = main.connect(wire.docs, { journal, windowId: "main" });
  main.open(key, { kind: "note" });
  await main.settled();
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  vi.spyOn(window, "focus").mockImplementation(() => window.dispatchEvent(new Event("focus")));
  vi.spyOn(window, "open").mockReturnValue(window);
  vi.stubGlobal("opener", window);
});
afterEach(() => {
  cleanup();
  stop();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  native.windows = [];
  native.listeners.clear();
  history.replaceState({}, "", "/");
});

async function firstWindow(platform: "browser" | "native") {
  const url = `/popout/note/${encodeURIComponent(key.path)}`;
  const label = platform === "native" ? await nativePopoutLabel("note", key.path) : popoutLabel("note", key.path);
  if (platform === "native") {
    native.label = label;
    vi.stubGlobal("__TAURI_INTERNALS__", {});
  }
  vi.stubGlobal("name", label);
  await openNotePopout(key.path);
  expect(main.find(key)).toBeUndefined();
  expect(native.emitTo).not.toHaveBeenCalled();
  history.replaceState({}, "", url);
  const router = buildRouter(
    {
      popoutLabel: label,
      frame: () => null,
      pages: {},
      popouts: [{ path: "/popout/note/$key", component: PopoutNote }],
    },
    createMemoryHistory({ initialEntries: [url] }),
  );
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={journal} windowId={label} />
        <RouterProvider router={router} />
      </RpcProvider>
    </TooltipProvider>,
  );
  await waitFor(() => expect(editor()).toHaveTextContent("original"));
  expect(editor()).toHaveAttribute("aria-readonly", "false");
  return label;
}

async function bringBack() {
  const leaseId = peer().find(key)!.leaseId!;
  main.open(key, { kind: "note" });
  await main.settled();
  expect(main.find(key)?.state).toBe("ReadOnly");
  main.take(key);
  await main.settled();
  await act(async () => {
    wire.emit("documents.lease_lost", { key, leaseId });
    await peer().settled();
  });
  expect(main.find(key)?.state).toBe("Clean");
  expect(peer().find(key)?.state).toBe("ReadOnly");
}

async function send() {
  await act(async () => {
    await openNotePopout(key.path);
    await main.settled();
    await peer().settled();
  });
}

for (const platform of ["browser", "native"] as const) {
  test.each(["clean", "saved", "dirty"])("%s note returns to the same " + platform + " editor", async (stage) => {
    const label = await firstWindow(platform);
    const view = EditorView.findFromDOM(editor());
    await bringBack();
    expect(editor()).toHaveAttribute("aria-readonly", "true");
    if (stage !== "clean") main.edit(key, "edited at main");
    if (stage === "saved") {
      main.save(key);
      await main.settled();
    }
    const before = wire.docs.count("documents.claim");
    window.focus();
    await peer().settled();
    expect(wire.docs.count("documents.claim")).toBe(before);
    await send();
    expect(main.find(key)).toBeUndefined();
    expect(peer().find(key)?.state).toBe("Clean");
    expect(wire.docs.leases.get(peer().find(key)!.leaseId!)?.window).toBe(label);
    expect(wire.docs.leases.size).toBe(1);
    expect(wire.docs.count("documents.claim")).toBe(before + 1);
    expect(wire.docs.count("documents.take")).toBe(1);
    expect(editor()).toHaveAttribute("aria-readonly", "false");
    expect(editor()).toHaveTextContent(stage === "clean" ? "original" : "edited at main");
    expect(EditorView.findFromDOM(editor())).toBe(view);
    if (platform === "browser") expect(window.open).toHaveBeenCalledOnce();
  });

  test.each(["transfer", "view", "dirty", "tree"])(platform + " keeps a visible backlink (%s)", async (stage) => {
    await firstWindow(platform);
    const selection = { getState: (await import("./test-selection")).noteSelection };
    const toasts = (await import("../../ui")).useToasts;
    selection.getState().select(key.path);
    if (stage === "transfer") await bringBack();
    else if (stage !== "tree") {
      main.open(key, { kind: "note" });
      await main.settled();
      expect(main.find(key)?.state).toBe("ReadOnly");
    }
    wire.handlers["notes.backlinks"] = () => ({
      rev: "1",
      items: [{ title: "다음 노트", src: other.path, line: 1, fromUtf16: 0 }],
    });
    fireEvent.click(screen.getByRole("button", { name: "백링크" }));
    fireEvent.click(await screen.findByRole("button", { name: /다음 노트/ }));
    await waitFor(() => expect(editor()).toHaveTextContent("next"));
    if (stage === "dirty")
      act(() => EditorView.findFromDOM(editor())!.dispatch({ changes: { from: 0, insert: "unsaved " } }));
    const prev = peer().find(other);
    const original = main.find(key);
    const calls = wire.docs.calls.length;
    await send();
    if (stage === "transfer") {
      expect(main.find(key)?.state).toBe("Clean");
      expect(peer().find(key)?.state).toBe("ReadOnly");
    } else {
      expect(main.find(key)).toBe(original);
      expect(peer().find(key)?.state).toBe("Clean");
      expect(wire.docs.calls.slice(calls)).toEqual([]);
      expect(toasts.getState().items.at(-1)?.tone).toBe("warn");
    }
    expect(selection.getState().path).toBe(key.path);
    expect(peer().find(other)).toBe(prev);
    expect(editor()).toHaveTextContent(stage === "dirty" ? "unsaved next" : "next");
    expect(wire.docs.count("documents.take")).toBe(stage === "transfer" ? 1 : 0);
  });

  test(platform + " does not replace an unsaved buffer after the main editor takes the lease", async () => {
    await firstWindow(platform);
    act(() => peer().edit(key, "my unsaved draft"));
    await bringBack();
    await send();
    expect(peer().find(key)).toMatchObject({ state: "ReadOnly", text: "my unsaved draft" });
    expect(main.find(key)?.state).toBe("Clean");
    expect(wire.docs.count("documents.take")).toBe(1);
    expect(wire.docs.files.get(keyId(key))?.text).toBe("original");
  });
}

test.each(["browser", "native"] as const)("normal %s refocus never asks for another claim", async (platform) => {
  const label = await firstWindow(platform);
  main.open(key, { kind: "note" });
  await main.settled();
  expect(main.find(key)?.state).toBe("ReadOnly");
  const before = wire.docs.calls.length;
  const original = peer().find(key);
  await send();
  expect(main.find(key)).toBeUndefined();
  expect(peer().find(key)).toBe(original);
  if (platform === "native") {
    expect(native.emitTo).toHaveBeenCalledTimes(2);
    expect(native.emitTo.mock.calls[0]?.[2]).toEqual({
      id: expect.any(String),
      label,
      expires: expect.any(Number),
      displayOnly: true,
    });
  } else expect(native.emitTo).not.toHaveBeenCalled();
  expect(wire.docs.calls.slice(before)).toEqual([]);
  expect(wire.docs.count("documents.take")).toBe(0);
});

test("the reader keeps its hidden editor ready for a handoff", async () => {
  await firstWindow("browser");
  await bringBack();
  wire.handlers["notes.render"] = drawLines;
  fireEvent.click(screen.getByRole("button", { name: "읽기" }));
  await waitFor(() => expect(screen.getByRole("region", { name: "읽기" })).toHaveTextContent("original"));
  expect(screen.getByRole("textbox", { name: "노트 편집기", hidden: true })).not.toBeVisible();
  await send();
  expect([main.find(key), peer().find(key)?.state]).toEqual([undefined, "Clean"]);
  fireEvent.click(screen.getByRole("button", { name: "편집" }));
});
test("native requests carry no body or lease, a late acknowledgement cannot answer another request", async () => {
  const label = await firstWindow("native");
  await bringBack();
  const previous = main.find(key)!;
  native.emitTo.mockImplementationOnce(async () => {});
  vi.useFakeTimers();
  await act(async () => {
    const sending = openNotePopout(key.path);
    await vi.waitFor(() => expect(native.emitTo).toHaveBeenCalledOnce());
    await vi.advanceTimersByTimeAsync(5_000);
    await sending;
    await main.settled();
  });
  const [target, event, payload] = native.emitTo.mock.calls[0]!;
  expect(target).toBe(label);
  expect(payload).toEqual({ id: expect.any(String), label, expires: expect.any(Number) });
  expect(JSON.stringify(payload)).not.toContain(previous.text);
  expect(main.find(key)).toMatchObject({ state: "Clean", id: previous.id });
  expect(native.listeners.size).toBe(1);
  const before = wire.docs.count("documents.claim");
  await act(async () => {
    native.listeners.get(`${label}:${event}`)?.({ payload });
    await peer().settled();
  });
  expect(wire.docs.count("documents.claim")).toBe(before);
  native.emitTo.mockImplementationOnce(async () => {
    await native.emitTo("main", `${event}/${(payload as { id: string }).id}`, true);
    throw new Error("unavailable");
  });
  await send();
  expect(main.find(key)?.state).toBe("Clean");
  expect(peer().find(key)?.state).toBe("ReadOnly");
  expect(native.listeners.size).toBe(1);
});

test("a delayed claim acknowledgement cannot leave both windows without a lease", async () => {
  const label = await firstWindow("browser");
  await bringBack();
  const call = wire.docs.call.bind(wire.docs);
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => {
    resume = resolve;
  });
  vi.spyOn(wire.docs, "call").mockImplementation(async (method, params) => {
    const reply = await call(method, params);
    if (method === "documents.claim" && "windowId" in params && params.windowId === label) await wait;
    return reply;
  });
  vi.useFakeTimers();
  await act(async () => {
    const sending = openNotePopout(key.path);
    await vi.advanceTimersByTimeAsync(0);
    expect([...wire.docs.leases.values()][0]?.window).toBe(label);
    await vi.advanceTimersByTimeAsync(5_000);
    await sending;
    await main.settled();
    resume();
    await peer().settled();
  });
  expect(wire.docs.leases.size).toBe(1);
  expect(main.find(key)?.state).toBe("ReadOnly");
  expect(peer().find(key)?.state).toBe("Clean");
  expect(wire.docs.count("documents.take")).toBe(1);
});

test.each(["browser", "native"] as const)(
  "a renamed %s popout cannot accept a new file at the old path",
  async (platform) => {
    await firstWindow(platform);
    await act(async () => {
      wire.docs.move(key, other);
      wire.emit("documents.moved", { from: key, to: other });
      await peer().settled();
    });
    await waitFor(() => expect(peer().find(other)?.state).toBe("Clean"));
    const next = peer().find(other);
    wire.docs.write(key, "new file at previous path");
    main.open(key, { kind: "note" });
    await main.settled();
    await send();
    expect(main.find(key)).toMatchObject({ state: "Clean", text: "new file at previous path" });
    expect(peer().find(key)).toBeUndefined();
    expect(peer().find(other)).toBe(next);
    expect(editor()).toHaveTextContent("original");
    expect(wire.docs.leases.size).toBe(2);
    expect(wire.docs.count("documents.take")).toBe(0);
  },
);

test.each(["closed", "origin", "gateway", "opener", "label"])(
  "a browser destination with changed %s receives no handoff",
  async (changed) => {
    const label = popoutLabel("note", key.path);
    const dispatchEvent = vi.fn(() => true);
    const browser = {
      closed: changed === "closed",
      name: changed === "label" ? popoutLabel("note", other.path) : label,
      opener: changed === "opener" ? null : window,
      location: new URL(
        changed === "gateway" ? "?gateway=other" : "/",
        changed === "origin" ? "https://other.invalid/" : location.origin,
      ),
      dispatchEvent,
    } as unknown as Window;
    expect(await requestNoteHandoff({ label, browser }, () => true)).toBe(false);
    expect(dispatchEvent).not.toHaveBeenCalled();
  },
);

function pause() {
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => {
    resume = resolve;
  });
  return { wait, resume };
}

for (const platform of ["browser", "native"] as const) {
  test.each(["route", "close", "journal", "return", "sender"])(
    platform + " recovers the released note after timeout and a late %s refusal",
    async (stage) => {
      const label = await firstWindow(platform);
      await bringBack();
      main.edit(key, "latest from main");
      const previous = main.find(key)!;
      const call = wire.docs.call.bind(wire.docs);
      const target = pause();
      const sender = pause();
      const claimed = pause();
      let provisional: string | undefined;
      let returning = false;
      let reclaiming = false;
      vi.spyOn(wire.docs, "call").mockImplementation(async (method, params) => {
        if (method === "documents.release" && "leaseId" in params && params.leaseId === provisional) {
          returning = true;
          if (stage === "return") await target.wait;
        }
        const reply = await call(method, params);
        if (method === "documents.claim" && "windowId" in params) {
          if (params.windowId === label) {
            provisional = [...wire.docs.leases.keys()][0];
            claimed.resume();
            if (stage === "journal" || stage === "return")
              vi.spyOn(journal, "get").mockRejectedValueOnce(new Error("unavailable"));
            if (stage !== "return") await target.wait;
          } else if (stage === "sender" && !reclaiming) {
            reclaiming = true;
            await sender.wait;
          }
        }
        return reply;
      });
      vi.useFakeTimers();
      const count = wire.docs.count("documents.claim");
      await act(async () => {
        const sending = openNotePopout(key.path);
        // Native window labels require an asynchronous digest. Advance only
        // the handoff clock, after the actual provisional lease is visible.
        await claimed.wait;
        expect(provisional).toBeDefined();
        if (stage === "route" || stage === "sender")
          history.replaceState({}, "", `/popout/note/${encodeURIComponent(other.path)}`);
        const close = stage === "close" ? peer().prepareWindowClose() : undefined;
        await vi.advanceTimersByTimeAsync(5_000);
        await sending;
        if (stage === "return") expect(returning).toBe(true);
        if (stage !== "sender") expect(main.find(key)?.state).toBe("ReadOnly");
        else expect(reclaiming).toBe(true);
        target.resume();
        await peer().settled();
        if (close) expect(await close).toBe(true);
        await vi.advanceTimersByTimeAsync(0);
        expect(returning).toBe(true);
        sender.resume();
        await vi.advanceTimersByTimeAsync(0);
        await main.settled();
      });
      expect(main.find(key)).toMatchObject({ id: previous.id, text: "latest from main", state: "Clean" });
      expect(wire.docs.leases.get(main.find(key)!.leaseId!)?.window).toBe("main");
      expect(wire.docs.count("documents.claim")).toBe(count + 3);
      await vi.advanceTimersByTimeAsync(62_000);
      expect(wire.docs.count("documents.claim")).toBe(count + 3);
      expect(wire.docs.count("documents.take")).toBe(1);
      expect(wire.docs.leases.size).toBe(1);
      expect(wire.docs.files.get(keyId(key))?.text).toBe("latest from main");
      if (platform === "native") expect(native.listeners.size).toBe(1);
    },
  );
}

test.each(["replace", "reconnect", "rename", "edit", "renew", "other", "local"])(
  "a late refusal cannot override %s at the sender",
  async (action) => {
    const label = await firstWindow("browser");
    await bringBack();
    const gate = pause();
    const call = wire.docs.call.bind(wire.docs);
    let provisional!: string;
    vi.spyOn(wire.docs, "call").mockImplementation(async (method, params) => {
      const reply = await call(method, params);
      if (method === "documents.claim" && "windowId" in params && params.windowId === label) {
        provisional = [...wire.docs.leases.keys()][0]!;
        await gate.wait;
      }
      return reply;
    });
    vi.useFakeTimers();
    await act(async () => {
      const sending = openNotePopout(key.path);
      await vi.advanceTimersByTimeAsync(5_000);
      await sending;
      await main.settled();
      expect(main.find(key)?.state).toBe("ReadOnly");
      history.replaceState({}, "", `/popout/note/${encodeURIComponent(other.path)}`);
      if (action === "replace") {
        main.close(key);
        main.open(key, { kind: "note" });
      }
      if (action === "reconnect") {
        wire.docs.disconnect();
        wire.docs.reconnect();
      }
      if (action === "rename") {
        wire.docs.move(key, other);
        wire.emit("documents.moved", { from: key, to: other }, "3");
      }
      if (action === "local")
        await journal.put(key, { kind: "draft", seq: 3, text: "local draft", baseRev: main.find(key)!.diskRev });
      if (action === "edit" || action === "renew") {
        main.take(key);
        await main.settled();
        wire.emit("documents.lease_lost", { key, leaseId: provisional }, "3");
        if (action === "edit") main.edit(key, "new draft");
        else {
          const leaseId = main.find(key)!.leaseId!;
          const holder = await call("documents.take", { key, policy: { kind: "note" }, windowId: "other" });
          wire.docs.emit("documents.lease_lost", { key, leaseId });
          await main.settled();
          await call("documents.release", { leaseId: holder.leaseId! });
        }
      }
      if (action === "other") {
        await call("documents.take", { key, policy: { kind: "note" }, windowId: "other" });
        wire.emit("documents.lease_lost", { key, leaseId: provisional }, "3");
      }
      await main.settled();
      const at = action === "rename" ? other : key;
      const latest = main.find(at);
      const claims = wire.docs.count("documents.claim");
      const takes = wire.docs.count("documents.take");
      gate.resume();
      await peer().settled();
      await vi.advanceTimersByTimeAsync(0);
      await main.settled();
      expect(main.find(at)).toBe(latest);
      expect(wire.docs.count("documents.take")).toBe(takes);
      if (action !== "other" && action !== "local") expect(wire.docs.count("documents.claim")).toBe(claims);
      if (action === "other") expect([...wire.docs.leases.values()][0]?.window).toBe("other");
      if (action === "local") expect(await journal.get(key)).toMatchObject({ text: "local draft" });
      if (action === "edit") expect(main.find(key)).toMatchObject({ text: "new draft", state: "Dirty" });
    });
  },
);

test("an uncorrelated native reply cannot authorize closing the sender", async () => {
  const label = await firstWindow("native");
  await bringBack();
  native.emitTo.mockImplementationOnce(async (_target, event, payload) => {
    const { id } = payload as { id: string };
    const answer = native.listeners.get(`main:${event}/${id}`);
    answer?.({ payload: true });
    answer?.({ payload: { id, label: "different", accepted: true } });
    answer?.({ payload: { id: crypto.randomUUID(), label, accepted: true } });
    throw new Error("delivery failed");
  });
  await send();
  expect(main.find(key)?.state).toBe("Clean");
  expect(wire.docs.leases.size).toBe(1);
  expect(wire.docs.count("documents.take")).toBe(1);
});

test.each(["released", "retained"])("a missing final native reply checks a %s lease only once", async (state) => {
  const label = await firstWindow("native");
  await bringBack();
  const gate = pause();
  const call = wire.docs.call.bind(wire.docs);
  const before = wire.docs.count("documents.claim");
  let started = false;
  vi.spyOn(wire.docs, "call").mockImplementation(async (method, params) => {
    const reply = await call(method, params);
    if (method === "documents.claim" && "windowId" in params && params.windowId === label) {
      started = true;
      if (state === "released") vi.spyOn(journal, "get").mockRejectedValueOnce(new Error("fixture"));
      await gate.wait;
    }
    return reply;
  });
  vi.useFakeTimers();
  await act(async () => {
    const sending = openNotePopout(key.path);
    await vi.waitFor(() => expect(started).toBe(true));
    await vi.advanceTimersByTimeAsync(5_000);
    await sending;
    await main.settled();
    expect(main.find(key)?.state).toBe("ReadOnly");
    const deliver = native.emitTo.getMockImplementation()!;
    const dropped: string[] = [];
    await native.emitTo.withImplementation(
      async (target, event, payload) => {
        const { status } = payload as { status: string };
        if (status === "accepted" || status === "declined") dropped.push(status);
        else await deliver(target, event, payload);
      },
      async () => {
        gate.resume();
        await peer().settled();
        await vi.advanceTimersByTimeAsync(0);
      },
    );
    expect(dropped).toEqual([state === "released" ? "declined" : "accepted"]);
    await vi.advanceTimersByTimeAsync(180_000);
    await main.settled();
  });
  expect([...wire.docs.leases.values()].map((held) => held.window)).toEqual([state === "released" ? "main" : label]);
  expect(main.find(key)?.state).toBe(state === "released" ? "Clean" : "ReadOnly");
  expect(wire.docs.count("documents.take")).toBe(1);
  expect(wire.docs.count("documents.claim")).toBe(before + 3);
  expect(native.listeners.size).toBe(1);
});
