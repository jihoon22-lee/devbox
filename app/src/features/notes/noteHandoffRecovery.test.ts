import { EditorView } from "@codemirror/view";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { activeEditors } from "../documents/editorStates";
import { keyId, memoryJournal } from "../documents/offlineJournal";
import { type DocumentsStore, useDocuments } from "../documents/store";
import { popoutLabel } from "../terminal/popout";
import { listenNoteHandoff, requestNoteHandoff } from "./noteHandoff";
import { noteKey } from "./notePaths";
import { NotesWire } from "./test-wire";

const key = noteKey("a.md");
const policy = { kind: "note" } as const;
const label = popoutLabel("note", key.path);
const peer = () => useDocuments.getState();
const stop: (() => void)[] = [];
let main: DocumentsStore;
let wire: NotesWire;
let journal: ReturnType<typeof memoryJournal>;

beforeEach(async () => {
  vi.useFakeTimers();
  vi.resetModules();
  vi.stubGlobal("name", label);
  vi.stubGlobal("opener", window);
  history.replaceState({}, "", `/popout/note/${key.path}`);
  main = (await import("../documents/store")).useDocuments.getState();
  wire = new NotesWire();
  wire.docs.write(key, "original");
  journal = memoryJournal();
  wire.client.start();
  await vi.advanceTimersByTimeAsync(0);
  stop.push(main.connect(wire.docs, { windowId: "main", journal }));
  stop.push(peer().connect(wire.client, { windowId: label, journal }), listenNoteHandoff(key.path));
  main.open(key, policy);
  await main.settled();
  peer().open(key, policy);
  await peer().settled();
  const doc = peer().find(key)!;
  expect(doc.state).toBe("ReadOnly");
  const view = new EditorView({ doc: doc.text });
  activeEditors.set(doc.id, view);
  stop.push(() => {
    activeEditors.delete(doc.id);
    view.destroy();
  });
  main.edit(key, "saved before handoff");
  wire.docs.calls = [];
});

afterEach(() => {
  for (const dispose of stop.splice(0)) dispose();
  wire.client.stop();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  history.replaceState({}, "", "/");
});

test("a display check never claims a free lease for a visible read-only editor", async () => {
  wire.docs.leases.clear();
  const visible = peer().find(key);
  expect(await requestNoteHandoff({ label, browser: window }, () => true, "display")).toBe(true);
  expect(peer().find(key)).toBe(visible);
  expect(wire.docs.calls).toEqual([]);
});

test("a failed display check preserves the last readable copy and its existing lease", async () => {
  vi.spyOn(window, "open").mockReturnValue(window);
  vi.spyOn(window, "focus").mockImplementation(() => {});
  await (await import("../terminal/popout")).openPopout("note", key.path);
  main.save(key);
  await main.settled();
  const rev = wire.docs.write(key, "protected bytes");
  wire.docs.readOnlyFiles.set(keyId(key), { reason: "encoding" });
  wire.docs.emit("documents.changed", { key, rev });
  await main.settled();
  const before = main.find(key)!;
  expect(before).toMatchObject({ state: "ReadOnly", text: "saved before handoff", leaseId: expect.any(String) });
  history.replaceState({}, "", "/popout/note/b.md");
  wire.docs.calls = [];
  await (await import("./openNoteWindow")).openNotePopout(key.path);
  await main.settled();
  expect(wire.docs.calls).toEqual([]);
  expect(main.find(key)).toBe(before);
  expect(wire.docs.leases.get(before.leaseId!)?.window).toBe("main");
});

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

async function windowSetup(reuse = true) {
  vi.spyOn(window, "open").mockReturnValue(window);
  vi.spyOn(window, "focus").mockImplementation(() => {});
  if (reuse) await (await import("../terminal/popout")).openPopout("note", key.path);
  const { openNotePopout } = await import("./openNoteWindow");
  const selection = { getState: (await import("./test-selection")).noteSelection };
  selection.getState().select(key.path);
  return { open: () => openNotePopout(key.path), selection };
}

test("a reused window cannot show or accept a note before its editor mounts", async () => {
  const { open, selection } = await windowSetup();
  const original = main.find(key)!;
  const target = peer().find(key)!;
  activeEditors.delete(target.id);
  expect(await requestNoteHandoff({ label, browser: window }, () => true, "display")).toBe(false);
  await open();
  await main.settled();
  expect(selection.getState().path).toBe(key.path);
  expect(main.find(key)).toMatchObject({ id: original.id, text: original.text, state: "Clean" });
  expect(peer().find(key)).toBe(target);
  expect(wire.docs.of("documents.claim").map((call) => call.windowId)).toEqual(["main"]);
  expect(wire.docs.count("documents.take")).toBe(0);
  expect([...wire.docs.leases.values()].map((lease) => lease.window)).toEqual(["main"]);
});

test("a leased note without a mounted editor cannot close the original read-only tab", async () => {
  const { open, selection } = await windowSetup();
  main.save(key);
  await main.settled();
  const leaseId = main.find(key)!.leaseId!;
  peer().take(key);
  await peer().settled();
  wire.docs.emit("documents.lease_lost", { key, leaseId });
  await main.settled();
  const original = main.find(key);
  expect(original?.state).toBe("ReadOnly");
  const target = peer().find(key)!;
  expect(target.state).toBe("Clean");
  const view = activeEditors.get(target.id)!;
  activeEditors.delete(target.id);
  const calls = wire.docs.calls.length;
  await open();
  expect(selection.getState().path).toBe(key.path);
  expect(main.find(key)).toBe(original);
  activeEditors.set(target.id, view);
  await open();
  expect(selection.getState().path).toBeUndefined();
  expect(main.find(key)).toBeUndefined();
  expect(wire.docs.calls.slice(calls)).toEqual([]);
  expect(wire.docs.leases.get(target.leaseId!)?.window).toBe(label);
});

test.each(["unmount", "remount"])("a window returns the provisional lease after an editor %s", async (change) => {
  const { open, selection } = await windowSetup();
  const original = main.find(key)!;
  const target = peer().find(key)!;
  vi.spyOn(journal, "get").mockImplementationOnce(async () => {
    activeEditors.delete(target.id);
    if (change === "remount") {
      const next = new EditorView({ doc: target.text });
      activeEditors.set(target.id, next);
      stop.push(() => next.destroy());
    }
    return undefined;
  });
  await open();
  await main.settled();
  expect(selection.getState().path).toBe(key.path);
  expect(main.find(key)).toMatchObject({ id: original.id, text: original.text, state: "Clean" });
  expect(peer().find(key)).toBe(target);
  expect(wire.docs.of("documents.claim").map((call) => call.windowId)).toEqual([label, "main"]);
  expect([...wire.docs.leases.values()].map((lease) => lease.window)).toEqual(["main"]);
});

test("a window losing its editor at unlock cannot confirm a completed claim", async () => {
  const { open, selection } = await windowSetup();
  const original = main.find(key)!;
  const { id } = peer().find(key)!;
  stop.push(
    useDocuments.subscribe((now, before) => {
      if (before.closingDocs[id] && !now.closingDocs[id]) activeEditors.delete(id);
    }),
  );
  await open();
  await main.settled();
  expect(activeEditors.has(id)).toBe(false);
  expect(selection.getState().path).toBe(key.path);
  expect(main.find(key)).toMatchObject({ id: original.id, text: original.text, state: "ReadOnly" });
  expect(peer().find(key)).toMatchObject({ id, text: original.text, state: "Clean" });
  expect([...wire.docs.leases.values()].map((lease) => lease.window)).toEqual([label]);
  expect(wire.docs.count("documents.take")).toBe(0);
});

for (const destination of ["new", "existing"]) {
  test.each(["again", "back", "other", "unchanged"])(
    destination + " window respects the selection after the final read (%s)",
    async (action) => {
      const reuse = destination === "existing";
      const { open, selection } = await windowSetup(reuse);
      const source = (await import("../documents/store")).useDocuments;
      const { id, text } = main.find(key)!;
      if (action === "again" || action === "unchanged") {
        main.save(key);
        await main.settled();
      }
      let finish!: () => void;
      const read = new Promise<void>((resolve) => {
        finish = resolve;
      });
      const call = wire.docs.call.bind(wire.docs);
      vi.spyOn(wire.docs, "call").mockImplementation(async (method, params) => {
        const result = await call(method, params);
        if (method === "documents.read") await read;
        return result;
      });
      vi.mocked(window.focus).mockImplementationOnce(() => wire.docs.resync());
      const sending = open();
      // Let creation or the peer's acceptance finish. Only the unchanged read is pending.
      await vi.advanceTimersByTimeAsync(0);
      expect(wire.docs.count("documents.read")).toBe(1);
      expect(wire.docs.count("documents.release")).toBe(1);
      expect(peer().find(key)?.state).toBe(reuse ? "Clean" : "ReadOnly");
      expect(source.getState().closingDocs[id]).toBe(true);
      const keep = action === "again" || action === "back";
      if (action === "back" || action === "other") selection.getState().select("b.md");
      if (keep) selection.getState().select(key.path);
      finish();
      await sending;
      await main.settled();
      expect(source.getState().closingDocs).toEqual({});
      expect(wire.docs.count("documents.take")).toBe(0);
      expect(wire.docs.count("documents.save")).toBe(1);
      expect(wire.docs.files.get(keyId(key))?.text).toBe(text);
      if (keep) {
        expect(selection.getState().path).toBe(key.path);
        expect(main.find(key)).toMatchObject({ id, text, state: reuse ? "ReadOnly" : "Clean" });
      } else {
        expect(selection.getState().path).toBe(action === "other" ? "b.md" : undefined);
        expect(main.find(key)).toBeUndefined();
      }
      expect(wire.docs.count("documents.claim")).toBe(Number(reuse) + Number(keep));
      const owners = reuse ? [label] : keep ? ["main"] : [];
      expect([...wire.docs.leases.values()].map((lease) => lease.window)).toEqual(owners);
    },
  );
}

test("a display retry with both editors read-only preserves the tab and the third owner's lease", async () => {
  const { open, selection } = await windowSetup();
  main.save(key);
  await main.settled();
  const leaseId = main.find(key)!.leaseId!;
  const other = await wire.docs.call("documents.take", { key, policy, windowId: "other" });
  wire.docs.emit("documents.lease_lost", { key, leaseId });
  await main.settled();
  const before = main.find(key);
  expect(before?.state).toBe("ReadOnly");
  const calls = wire.docs.calls.length;
  await open();
  expect(main.find(key)).toBe(before);
  expect(selection.getState().path).toBe(key.path);
  expect(wire.docs.calls.slice(calls)).toEqual([]);
  expect([...wire.docs.leases.keys()]).toEqual([other.leaseId]);
});

test.each(["repeat", "timeout", "early return", "read", "move", "manual", "replace", "peer"])(
  "a display retry cannot consume an earlier recovery (%s)",
  async (stage) => {
    const { open, selection } = await windowSetup();
    const original = main.find(key)!;
    const early = stage === "early return";
    const missing = early || stage === "timeout";
    let release!: () => void;
    const blocked = new Promise<void>((resolve) => {
      release = resolve;
    });
    const start = Date.now();
    vi.spyOn(journal, "get").mockImplementationOnce(async () => {
      if (early) await blocked;
      else wire.close();
      throw new Error("journal unavailable");
    });
    const sent = open();
    await vi.advanceTimersByTimeAsync(early ? 3_000 : 0);
    await sent;
    await main.settled();
    const before = main.find(key);
    expect(before).toMatchObject({ state: "ReadOnly", id: original.id });
    expect(wire.docs.count("documents.claim")).toBe(2);
    if (!early) {
      await vi.advanceTimersByTimeAsync(100);
      wire.docs.leases.clear();
      await vi.advanceTimersByTimeAsync(100);
      wire.connect();
    }
    const retryAt = stage === "timeout" || stage === "read" ? 60_000 : 5_000;
    await vi.advanceTimersByTimeAsync(retryAt - (Date.now() - start));
    if (stage === "read") {
      const reads = wire.docs.count("documents.read");
      const call = wire.docs.call.bind(wire.docs);
      vi.spyOn(wire.docs, "call").mockImplementationOnce(async (method, params) => {
        const reply = await call(method, params);
        await blocked;
        return reply;
      });
      wire.docs.resync();
      await vi.advanceTimersByTimeAsync(1_100);
      expect(wire.docs.count("documents.read")).toBe(reads + 1);
    }
    if (stage === "peer") {
      peer().take(key);
      await peer().settled();
      peer().edit(key, "peer edit");
    }
    if (missing)
      window.addEventListener(
        "devbox://note-handoff",
        (event) => {
          event.preventDefault();
          event.stopImmediatePropagation();
        },
        { capture: true, once: true },
      );
    const calls = wire.docs.calls.length;
    const retry = open();
    await vi.advanceTimersByTimeAsync(0);
    expect(wire.docs.calls.slice(calls)).toEqual([]);
    if (stage === "read") release();
    if (missing) {
      release();
      await vi.advanceTimersByTimeAsync(3_000);
    }
    await retry;
    if (stage === "peer") {
      expect(main.find(key)).toBeUndefined();
      expect(selection.getState().path).toBeUndefined();
    } else {
      expect(selection.getState().path).toBe(key.path);
      if (!missing && stage !== "read") expect(main.find(key)).toBe(before);
    }
    if (stage === "repeat") {
      await open();
      expect(main.find(key)).toBe(before);
    }
    if (stage === "move") selection.getState().select("b.md");
    if (stage === "manual") {
      main.take(key);
      await main.settled();
      main.edit(key, "manual edit");
    }
    if (stage === "replace") {
      main.close(key);
      main.open(key, policy);
      await main.settled();
    }
    await vi.advanceTimersByTimeAsync(189_000);
    await main.settled();
    await peer().settled();
    expect(wire.docs.count("documents.take")).toBe(Number(stage === "manual" || stage === "peer"));
    expect(wire.docs.count("documents.claim")).toBe(stage === "manual" || stage === "peer" ? 2 : 3);
    expect(wire.docs.leases.size).toBe(1);
    if (stage === "peer") expect(peer().find(key)?.text).toBe("peer edit");
    else {
      expect(main.find(key)).toMatchObject({
        state: "Clean",
        text: stage === "manual" ? "manual edit" : original.text,
      });
      expect(main.find(key)?.id === original.id).toBe(stage !== "replace");
      expect(selection.getState().path).toBe(stage === "move" ? "b.md" : key.path);
    }
  },
);

test("an unavailable renewal notice returns the provisional lease without extending it", async () => {
  const intercept = (event: Event) => {
    const detail = (event as CustomEvent).detail;
    const answer = detail.answer;
    detail.answer = (reply: { status: string }) => {
      if (reply.status === "renewing") throw new Error("sender unavailable");
      answer(reply);
    };
  };
  window.addEventListener("devbox://note-handoff", intercept, { capture: true, once: true });
  vi.spyOn(journal, "get").mockImplementationOnce(async () => {
    await wait(4_000);
    return undefined;
  });
  const sent = main.closeSafely(key, "save", main.find(key), (active, returned, first) =>
    requestNoteHandoff({ label, browser: window }, active, returned, first),
  );
  await vi.advanceTimersByTimeAsync(5_000);
  expect(await sent).toBe(false);
  await main.settled();
  await peer().settled();
  expect(wire.docs.count("documents.renew")).toBe(0);
  expect(main.find(key)?.state).toBe("Clean");
  expect(peer().find(key)?.state).toBe("ReadOnly");
  expect(wire.docs.count("documents.claim")).toBe(3);
  expect(wire.docs.count("documents.take")).toBe(0);
});

test.each([
  { stage: "grant response", grant: 5_000, first: 5_100, reading: 0, response: 64_100 },
  { stage: "renew response", grant: 0, first: 3_000, reading: 59_500, response: 64_100 },
  { stage: "disconnect", grant: 0, first: 3_000, reading: 59_500, response: 118_500 },
  { stage: "late first refusal", grant: 70_000, first: 70_100, reading: 60_000, response: 134_600 },
  { stage: "silent renew", grant: 0, first: 3_000, reading: 59_500, response: 160_000 },
])(
  "a delayed $stage cannot consume the only recovery while the provisional lease is live",
  async ({ stage, grant, first, reading, response }) => {
    vi.spyOn(window, "open").mockReturnValue(window);
    vi.spyOn(window, "focus").mockImplementation(() => {});
    await (await import("../terminal/popout")).openPopout("note", key.path);
    const { openNotePopout } = await import("./openNoteWindow");
    const call = wire.docs.call.bind(wire.docs);
    const start = Date.now();
    const elapsed = () => Date.now() - start;
    let provisional = "";
    let lastUse = 0;
    const claims: number[] = [];
    vi.spyOn(wire.docs, "call").mockImplementation(async (method, params) => {
      if (method === "documents.claim" && "windowId" in params) {
        if (params.windowId === label) await wait(grant);
        else {
          if (!claims.length && first > elapsed()) await wait(first - elapsed());
          claims.push(elapsed());
          if (elapsed() - lastUse > 60_000) wire.docs.leases.delete(provisional);
        }
      }
      const result = await call(method, params);
      if (method === "documents.claim" && "windowId" in params && params.windowId === label) {
        provisional = [...wire.docs.leases.keys()][0]!;
        lastUse = elapsed();
        if (!reading) {
          vi.spyOn(journal, "get").mockRejectedValueOnce(new Error("journal unavailable"));
          await wait(response - elapsed());
        } else
          vi.spyOn(journal, "get").mockImplementationOnce(async () => {
            await wait(reading);
            return undefined;
          });
      }
      if (method === "documents.renew" && "leaseIds" in params && params.leaseIds.includes(provisional)) {
        lastUse = elapsed();
        await wait(response - elapsed());
        if (stage === "disconnect") wire.close();
      }
      return result;
    });
    const sent = openNotePopout(key.path);
    await vi.advanceTimersByTimeAsync(3_000);
    await sent;
    await vi.advanceTimersByTimeAsync(first - elapsed());
    expect(main.find(key)?.state).toBe("ReadOnly");
    const uncertain = stage === "disconnect" || stage === "silent renew";
    const stillLive = uncertain ? grant + reading + 60_000 : response - 1;
    await vi.advanceTimersByTimeAsync(stillLive - elapsed());
    expect(claims).toEqual([first]);
    await vi.advanceTimersByTimeAsync((uncertain ? first + 122_000 : response + 1) - elapsed());
    await main.settled();
    expect(main.find(key)).toMatchObject({ state: "Clean", text: "saved before handoff" });
    await vi.advanceTimersByTimeAsync(190_000);
    await peer().settled();
    expect(claims).toHaveLength(2);
    expect([...wire.docs.leases.values()].map((lease) => lease.window)).toEqual(["main"]);
    expect(wire.docs.count("documents.take")).toBe(0);
    expect(wire.docs.count("documents.save")).toBe(1);
  },
);

async function refuse(stage: "disconnect" | "release" | "renewed" | "silent" | "grant") {
  const late = stage === "renewed" || stage === "silent";
  let lastUse = -1;
  let provisional = "";
  const call = wire.docs.call.bind(wire.docs);
  vi.spyOn(wire.docs, "call").mockImplementation(async (method, params) => {
    if (method === "documents.release" && "leaseId" in params && params.leaseId === provisional)
      throw new Error("release never reached server");
    if (stage === "grant" && method === "documents.claim" && "windowId" in params && !provisional)
      await new Promise((resolve) => setTimeout(resolve, params.windowId === label ? 5000 : 2100));
    // As in Leases::dead, the lease is valid through 60,000 ms. Only a subsequent use evicts it.
    if (method === "documents.claim" && provisional && Date.now() - lastUse > 60_000)
      wire.docs.leases.delete(provisional);
    const reply = await call(method, params);
    if (method === "documents.claim" && "windowId" in params && params.windowId === label) {
      provisional = [...wire.docs.leases.keys()][0]!;
      lastUse = Date.now();
    }
    if (method === "documents.renew" && "leaseIds" in params && params.leaseIds.includes(provisional))
      lastUse = Date.now();
    return reply;
  });
  if (stage === "silent" || stage === "grant") {
    const loseFinal = (event: Event) => {
      const detail = (event as CustomEvent).detail;
      const answer = detail.answer;
      detail.answer = (reply: { status: string }) => {
        if (["checking", "renewing", "renewed"].includes(reply.status)) answer(reply);
      };
    };
    window.addEventListener("devbox://note-handoff", loseFinal, { capture: true, once: true });
  }
  const get = vi.spyOn(journal, "get");
  if (late) get.mockImplementationOnce(() => new Promise((resolve) => setTimeout(() => resolve(undefined), 60_000)));
  get.mockImplementationOnce(async () => {
    if (stage === "disconnect") wire.close();
    throw new Error("cannot confirm journal");
  });
  const sent = main.closeSafely(key, "save", main.find(key), (active, returned, first) =>
    requestNoteHandoff({ label, browser: window }, active, returned, first),
  );
  await vi.advanceTimersByTimeAsync(stage === "grant" ? 5100 : late ? 3_000 : 0);
  expect(await sent).toBe(false);
  await main.settled();
  expect(main.find(key)?.state).toBe("ReadOnly");
  expect(wire.docs.leases.get(provisional)?.window).toBe(label);
  expect(wire.docs.of("documents.claim").map((request) => request.windowId)).toEqual([label, "main"]);
  if (late) {
    await vi.advanceTimersByTimeAsync(57_000);
    expect(wire.docs.of("documents.renew")).toEqual([{ leaseIds: [provisional] }]);
  }
  await peer().settled();
  if (stage === "disconnect") {
    await vi.advanceTimersByTimeAsync(100);
    wire.docs.leases.delete(provisional);
    wire.connect();
    await vi.advanceTimersByTimeAsync(0);
  }
}

test.each(["disconnect", "release", "renewed", "silent", "grant"] as const)(
  "one non-forcing check after the last possible provisional lease use (%s)",
  async (stage) => {
    const original = main.find(key)!;
    await refuse(stage);
    await vi.advanceTimersByTimeAsync(stage === "disconnect" || stage === "grant" ? 59_900 : 60_000);
    expect(wire.docs.count("documents.claim")).toBe(2);
    await vi.advanceTimersByTimeAsync(5_000);
    await main.settled();
    expect(main.find(key)).toMatchObject({ id: original.id, state: "Clean", text: original.text });
    expect(peer().find(key)?.state).toBe("ReadOnly");
    expect([...wire.docs.leases.values()].map((held) => held.window)).toEqual(["main"]);
    await vi.advanceTimersByTimeAsync(180_000);
    expect(wire.docs.count("documents.claim")).toBe(3);
    expect(wire.docs.count("documents.take")).toBe(0);
    expect(wire.docs.count("documents.save")).toBe(1);
    expect(wire.docs.files.get(keyId(key))?.text).toBe(original.text);
  },
);

test.each(["edit", "replace", "rename", "connection", "close", "other", "draft", "journal"])(
  "late recovery leaves a subsequent %s alone",
  async (action) => {
    await refuse("release");
    const draft = { seq: 4, baseRev: main.find(key)!.diskRev, text: "keep" };
    const next = noteKey("b.md");
    if (action === "replace") {
      main.close(key);
      main.open(key, policy);
    }
    if (action === "rename") wire.docs.move(key, next);
    if (action === "connection") {
      wire.docs.disconnect();
      wire.docs.reconnect();
    }
    if (action === "close") expect(await main.prepareWindowClose()).toBe(true);
    if (action === "edit") {
      main.take(key);
      await main.settled();
      main.edit(key, "manual edit");
    }
    if (action === "other") await wire.docs.call("documents.take", { key, policy, windowId: "other" });
    if (action === "draft") await journal.put(key, { kind: "draft", ...draft });
    if (action === "journal") wire.docs.journals.set(keyId(key), draft);
    await main.settled();
    const calls = wire.docs.count("documents.claim");
    const at = action === "rename" ? next : key;
    const before = main.find(at);
    await vi.advanceTimersByTimeAsync(189_000);
    await main.settled();
    if (action === "edit") expect(main.find(key)?.text).toBe("manual edit");
    else expect(main.find(at)).toBe(before);
    if (action === "other") expect([...wire.docs.leases.values()].map((held) => held.window)).toEqual(["other"]);
    if (action === "draft") expect(await journal.get(key)).toMatchObject(draft);
    if (action === "journal") expect(wire.docs.journals.get(keyId(key))).toMatchObject(draft);
    const canCheck = ["draft", "journal", "other"].includes(action);
    expect(wire.docs.count("documents.claim")).toBe(calls + Number(canCheck));
    expect(wire.docs.count("documents.take")).toBe(Number(action === "edit" || action === "other"));
    if (canCheck && action !== "other") expect(wire.docs.leases.size).toBe(0);
  },
);
