import { EditorView } from "@codemirror/view";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { activeSource } from "../../shell/startSource";
import { TooltipProvider, useToasts } from "../../ui";
import { activePane, findPane } from "../../workbench/layout";
import * as workbench from "../../workbench/open";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { useAgentsUi } from "../agents/ui";
import { keyId, memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { openPopout } from "../terminal/popout";
import { drawers } from "./editor/blocks";
import { noteTarget } from "./notePaths";
import { useNoteViews } from "./noteViews";
import { PopoutNote } from "./PopoutNote";
import { NotesSession } from "./session";
import { showNotes } from "./test-pane";
import { noteSelection } from "./test-selection";
import { NotesWire } from "./test-wire";
// Load the editor module before measuring when an opened note becomes editable.
import "./NoteBody";

const a = { root: "vault", path: "a.md" };
const b = { root: "vault", path: "b.md" };
let wire: NotesWire;

beforeEach(() => {
  // jsdom has no layout: give the virtual tree a viewport.
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(260);
  resetWorkbench();
  localStorage.clear();
  wire = new NotesWire();
  wire.docs.write(a, "alpha body");
  wire.docs.write(b, "beta body");
  wire.tree = [
    { path: "a.md", dir: false, title: "Alpha" },
    { path: "b.md", dir: false, title: "Beta" },
  ];
});
afterEach(() => cleanup());

const show = () => showNotes(wire);
const editor = () => screen.getByRole("textbox", { name: "노트 편집기" });

test("selecting a note in the tree opens it in the editor", async () => {
  show();
  await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
  await waitFor(() => expect(editor()).toHaveTextContent("alpha body"));
  expect(editor()).toHaveAttribute("aria-readonly", "false");
  expect(wire.docs.of("documents.claim")).toEqual([expect.objectContaining({ key: a, windowId: "main" })]);
  expect(screen.queryByRole("button", { name: "여기로 가져오기" })).toBeNull();
});

test("an unchanged note reuses its blocks on return with the same editing lease", async () => {
  wire.docs.write(a, "# alpha body\n\n" + "문단\n\n".repeat(100));
  show();
  const select = async (path: string, text: string) => {
    act(() => void openTarget(noteTarget(path)));
    await waitFor(() => expect(editor()).toHaveTextContent(text));
  };
  await select(a.path, "alpha body");
  const lease = useDocuments.getState().find(a)!.leaseId;
  expect(lease).toBeTruthy();
  // The first return puts back the edit layer with the now complete syntax tree.
  await select(b.path, "beta body");
  await select(a.path, "alpha body");
  await select(b.path, "beta body");
  const draw = vi.spyOn(drawers[0]!, "draw");
  await select(a.path, "alpha body");
  expect(draw.mock.calls.length).toBe(0);
  expect(useDocuments.getState().find(a)!.leaseId).toBe(lease);
  expect(editor()).toHaveAttribute("aria-readonly", "false");
});

test("a note another window is editing opens read-only with [여기로 가져오기]", async () => {
  await wire.docs.call("documents.claim", { key: b, policy: { kind: "note" }, windowId: "popout-note-622e6d64" });
  show();
  await userEvent.click(await screen.findByRole("button", { name: "Beta" }));
  await waitFor(() => expect(editor()).toHaveTextContent("beta body"));
  expect(editor()).toHaveAttribute("aria-readonly", "true");
  expect(screen.getByText("다른 창에서 편집 중입니다.")).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "여기로 가져오기" }));
  await waitFor(() => expect(editor()).toHaveAttribute("aria-readonly", "false"));
  expect(wire.docs.of("documents.take")).toEqual([expect.objectContaining({ key: b, windowId: "main" })]);
  expect(screen.queryByRole("button", { name: "여기로 가져오기" })).toBeNull();
});

test("a nested note path survives the popout URL and route param back to the same document key", async () => {
  const nested = { root: "vault", path: "work/2026 계획.md" };
  wire.docs.write(nested, "nested body");
  const open = vi.spyOn(window, "open").mockReturnValue({ closed: false, focus() {} } as unknown as Window);
  wire.handlers["system.info"] = () => ({ notesVault: "/owned/vault" });
  await openPopout("note", nested.path);
  const [url, label] = open.mock.calls[0] as [string, string];
  expect(label).toMatch(/^popout-note-[0-9a-f]+$/);
  const router = buildRouter(
    {
      frame: () => null,
      pages: {},
      popouts: [{ path: "/popout/note/$key", component: PopoutNote }],
    },
    createMemoryHistory({ initialEntries: [url] }),
  );
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={memoryJournal()} windowId={label} />
        <RouterProvider router={router} />
      </RpcProvider>
    </TooltipProvider>,
  );
  await waitFor(() => expect(activeSource()).toEqual({ kind: "folder", path: "/owned/vault/work" }));
  await waitFor(() => expect(editor()).toHaveTextContent("nested body"));
  expect(wire.docs.of("documents.claim")).toEqual([expect.objectContaining({ key: nested, windowId: label })]);
  const to = { root: "vault", path: "renamed.md" };
  wire.docs.move(nested, to);
  wire.emit("documents.moved", { from: nested, to });
  const final = { root: "vault", path: "twice.md" };
  wire.docs.move(to, final);
  wire.emit("documents.moved", { from: to, to: final });
  await waitFor(() => expect(router.state.location.pathname).toContain("twice.md"));
  expect(editor()).toHaveTextContent("nested body");
  expect(editor()).toHaveAttribute("aria-readonly", "false");
  expect(wire.docs.count("documents.claim")).toBe(1);
});

test("a rename elsewhere re-keys the open note and the selection follows without a second claim", async () => {
  show();
  await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
  await waitFor(() => expect(editor()).toHaveTextContent("alpha body"));
  const to = { root: "vault", path: "z/a.md" };
  wire.docs.move(a, to);
  wire.emit("documents.moved", { from: a, to });
  await waitFor(() => expect(noteSelection().path).toBe("z/a.md"));
  expect(editor()).toHaveTextContent("alpha body");
  expect(wire.docs.count("documents.claim")).toBe(1);
});

test("a note that cannot be opened says why and opens on [다시 시도]", async () => {
  wire.docs.failing.set("documents.claim", "documents.out_of_scope");
  show();
  await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
  const retry = await screen.findByRole("button", { name: "다시 시도" });
  expect(screen.getByRole("alert")).toHaveTextContent(/./);
  wire.docs.failing.delete("documents.claim");
  await userEvent.click(retry);
  await waitFor(() => expect(editor()).toHaveTextContent("alpha body"));
  expect(screen.queryByRole("button", { name: "다시 시도" })).toBeNull();
});

test("a note save the daemon refuses says 저장 실패 and why, without a retry button", async () => {
  wire.docs.failing.set("documents.save", "documents.too_large");
  show();
  await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
  await waitFor(() => expect(editor()).toHaveAttribute("aria-readonly", "false"));
  const view = EditorView.findFromDOM(editor());
  act(() => view?.dispatch({ changes: { from: 0, insert: "long " } }));
  await act(async () => {
    fireEvent.keyDown(editor(), { key: "s", code: "KeyS", ctrlKey: true });
    await useDocuments.getState().settled();
  });
  expect(wire.docs.count("documents.save")).toBe(1);
  expect(screen.getByRole("status", { name: "저장 상태" })).toHaveTextContent("저장 실패");
  expect(screen.getByRole("alert")).toHaveTextContent(
    "문서가 허용 크기를 넘었습니다. 내용을 줄인 뒤 다시 시도해 주세요.",
  );
  expect(screen.queryByRole("button", { name: "다시 시도" })).toBeNull();
  expect(editor()).toHaveTextContent("long alpha body");
});

test("only the selected note text goes to the quote preview", async () => {
  show();
  await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
  await waitFor(() => expect(editor()).toHaveTextContent("alpha body"));
  const view = EditorView.findFromDOM(editor())!;
  act(() => view.dispatch({ selection: { anchor: 1, head: 5 } }));
  fireEvent.contextMenu(editor());
  expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
    "변환 도구로 보내기",
    "대화에 인용",
  ]);
  fireEvent.click(screen.getByRole("menuitem", { name: "대화에 인용" }));
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  expect(wire.requests("secrets.mask")[0]).toMatchObject({ text: expect.stringMatching(/lpha$/) });
  expect(screen.getByRole("dialog")).not.toHaveTextContent("lpha");
});

test("note selection opens a draft agent task without executing it", async () => {
  show();
  await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
  await waitFor(() => expect(editor()).toHaveTextContent("alpha body"));
  const view = EditorView.findFromDOM(editor());
  view?.dispatch({ selection: { anchor: 0, head: 5 } });
  await userEvent.click(screen.getByRole("button", { name: "에이전트 작업 만들기" }));
  expect(useAgentsUi.getState()).toMatchObject({ creating: true, draft: { prompt: "alpha", truncated: false } });
  // No active folder: the note's own folder is not where the tool starts.
  expect(useAgentsUi.getState().source).toBeNull();
  expect(wire.requests("agents.start")).toHaveLength(0);
  useAgentsUi.getState().setCreating(false);
});

test("handing an externally deleted draft to a popout cannot silently recreate it", async () => {
  const open = vi.spyOn(window, "open").mockReturnValue(null);
  show();
  await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
  await waitFor(() => expect(editor()).toHaveTextContent("alpha body"));
  const view = EditorView.findFromDOM(editor());
  act(() => {
    view?.dispatch({ changes: { from: 0, insert: "edited " } });
    wire.docs.files.clear();
    wire.emit("documents.changed", { key: a, rev: null });
  });
  await userEvent.click(screen.getByRole("button", { name: "새 창으로 열기" }));
  expect(wire.docs.count("documents.save")).toBe(0);
  expect(open).not.toHaveBeenCalled();
  expect(editor()).toHaveTextContent("edited alpha body");
  expect(screen.getByRole("status", { name: "저장 상태" })).toHaveTextContent("삭제됨");
  await act(async () => {
    fireEvent.keyDown(editor(), { key: "s", code: "KeyS", ctrlKey: true });
    await useDocuments.getState().settled();
  });
  expect(wire.docs.of("documents.save")).toEqual([
    expect.objectContaining({ expect: "absent", text: "edited alpha body" }),
  ]);
});

test("a rejected release preserves the live editor, cursor and undo history", async () => {
  const open = vi.spyOn(window, "open").mockReturnValue(null);
  wire.docs.failing.set("documents.release", "internal");
  show();
  await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
  await waitFor(() => expect(editor()).toHaveTextContent("alpha body"));
  const view = EditorView.findFromDOM(editor())!;
  act(() => view.dispatch({ changes: { from: 0, insert: "edited " }, selection: { anchor: 3, head: 7 } }));
  await userEvent.click(screen.getByRole("button", { name: "새 창으로 열기" }));
  await waitFor(() => expect(wire.docs.count("documents.release")).toBe(1));
  expect(open).not.toHaveBeenCalled();
  expect(editor()).toHaveAttribute("aria-readonly", "false");
  expect(editor()).toHaveTextContent("edited alpha body");
  expect(EditorView.findFromDOM(editor())).toBe(view);
  expect(view.state.selection.main).toMatchObject({ anchor: 3, head: 7 });
  fireEvent.keyDown(editor(), { key: "z", code: "KeyZ", ctrlKey: true });
  expect(view.state.doc.toString()).toBe("alpha body");
  expect(useDocuments.getState().find(a)?.text).toBe("alpha body");
});

afterEach(() => vi.unstubAllGlobals());

function nativeOpen(create: () => Promise<string>) {
  const invoke = vi.fn(async (name: string) => {
    if (name !== "popout_create") throw new Error("unexpected command");
    return create();
  });
  vi.stubGlobal("__TAURI_INTERNALS__", {
    invoke: (name: string) => (name === "plugin:window|get_all_windows" ? Promise.resolve(["main"]) : invoke(name)),
  });
  return invoke;
}

test("native creation disables the take action on the retained read-only editor", async () => {
  await wire.docs.call("documents.claim", { key: a, policy: { kind: "note" }, windowId: "peer" });
  show();
  await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
  const take = await screen.findByRole("button", { name: "여기로 가져오기" });
  let resume!: () => void;
  const native = nativeOpen(
    () =>
      new Promise((resolve) => {
        resume = () => resolve("popout-note-612e6d64");
      }),
  );
  await userEvent.click(screen.getByRole("button", { name: "새 창으로 열기" }));
  await waitFor(() => expect(native).toHaveBeenCalled());
  const disabled = take.hasAttribute("disabled");
  await userEvent.click(take);
  await act(async () => resume());
  expect(disabled).toBe(true);
  expect(wire.docs.count("documents.take")).toBe(0);
});

test.each(["button", "Ctrl+S"])(
  "native rejection and failed reclaim allow retry by %s in the same editor",
  async (method) => {
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
    await waitFor(() => expect(editor()).toHaveTextContent("alpha body"));
    const view = EditorView.findFromDOM(editor())!;
    act(() => view.dispatch({ changes: { from: 0, insert: "edited " }, selection: { anchor: 3, head: 7 } }));
    const native = nativeOpen(async () => {
      wire.docs.failing.set("documents.claim", "internal");
      throw new Error("blocked");
    });
    await userEvent.click(screen.getByRole("button", { name: "새 창으로 열기" }));
    await waitFor(() => expect(native).toHaveBeenCalled());
    await act(() => useDocuments.getState().settled());
    expect(editor()).toHaveAttribute("aria-readonly", "true");
    expect(screen.getByRole("status", { name: "저장 상태" })).toHaveTextContent("편집권 확인 실패");
    expect(screen.getByRole("alert")).toHaveTextContent("편집권");
    const retry = screen.getByRole("button", { name: "다시 시도" });
    wire.docs.failing.delete("documents.claim");
    if (method === "button") await userEvent.click(retry);
    else
      await act(async () => {
        fireEvent.keyDown(editor(), { key: "s", code: "KeyS", ctrlKey: true });
        await useDocuments.getState().settled();
      });
    await waitFor(() => expect(editor()).toHaveAttribute("aria-readonly", "false"));
    expect(wire.docs.count("documents.claim")).toBe(3);
    expect(EditorView.findFromDOM(editor())).toBe(view);
    expect(view.state.selection.main).toMatchObject({ anchor: 3, head: 7 });
    expect(wire.docs.files.get(keyId(a))?.text).toBe("edited alpha body");
    fireEvent.keyDown(editor(), { key: "z", code: "KeyZ", ctrlKey: true });
    await act(async () => {
      fireEvent.keyDown(editor(), { key: "s", code: "KeyS", ctrlKey: true });
      await useDocuments.getState().settled();
    });
    expect(wire.docs.files.get(keyId(a))?.text).toBe("alpha body");
    expect(wire.docs.count("documents.take")).toBe(0);
  },
);

function pastePhoto() {
  const image = new File(["fixture"], "f.png", { type: "image/png" });
  fireEvent.paste(editor(), { clipboardData: { files: [image], getData: () => "", types: ["Files"] } });
}

test.each(["creating", "failed", "retried", "other", "replaced"])(
  "late image reply after %s cannot edit a different or locked note",
  async (stage) => {
    let finish!: () => void;
    const attached = new Promise<void>((resolve) => {
      finish = resolve;
    });
    wire.handlers["notes.attach"] = async () => {
      await attached;
      return { path: "assets/f.png", markdown: "![f](assets/f.png)" };
    };
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
    await waitFor(() => expect(editor()).toHaveTextContent("alpha body"));
    const view = EditorView.findFromDOM(editor())!;
    act(() => view.dispatch({ selection: { anchor: 1, head: 4 } }));
    pastePhoto();
    await waitFor(() => expect(wire.requests("notes.attach")).toHaveLength(1));
    const docs = useDocuments.getState();
    let rejectNative: (() => void) | undefined;
    if (stage === "other") {
      await userEvent.click(screen.getByRole("button", { name: "Beta" }));
      await waitFor(() => expect(editor()).toHaveTextContent("beta body"));
    } else if (stage === "replaced") {
      await act(async () => {
        await docs.closeSafely(a);
        docs.open(a, { kind: "note" });
        await docs.settled();
      });
    } else {
      const native = nativeOpen(async () => {
        if (stage === "creating")
          return new Promise<string>((_, reject) => {
            rejectNative = () => reject(new Error("blocked"));
          });
        wire.docs.failing.set("documents.claim", "internal");
        throw new Error("blocked");
      });
      await userEvent.click(screen.getByRole("button", { name: "새 창으로 열기" }));
      await waitFor(() => expect(native).toHaveBeenCalled());
      if (stage === "retried") {
        wire.docs.failing.delete("documents.claim");
        await userEvent.click(await screen.findByRole("button", { name: "다시 시도" }));
        await waitFor(() => expect(editor()).toHaveAttribute("aria-readonly", "false"));
      } else expect(editor()).toHaveAttribute("aria-readonly", "true");
    }
    const previous = useToasts.getState().items.at(-1)?.id ?? 0;
    await act(async () => finish());
    // Another note has a pane and an editor of its own.
    const shown = stage === "other" ? EditorView.findFromDOM(editor())! : view;
    const inserted = shown.state.doc.toString();
    const notice = useToasts.getState().items.find((item) => item.id > previous);
    if (rejectNative)
      await act(async () => {
        rejectNative?.();
        await docs.settled();
      });
    const active = stage === "other" ? b : a;
    expect(inserted).toBe(wire.docs.files.get(keyId(active))?.text);
    expect(inserted).toBe(docs.find(active)?.text);
    expect(notice?.title).toMatch(/저장.*링크를 넣지 않았습니다/);
    if (stage === "retried") {
      // A new paste belongs to the restored lease and should save normally.
      pastePhoto();
      await waitFor(() => expect(docs.find(a)?.text).toContain("![f](assets/f.png)"));
      await act(async () => {
        fireEvent.keyDown(editor(), { key: "s", code: "KeyS", ctrlKey: true });
        await docs.settled();
      });
      expect(wire.requests("notes.attach")).toHaveLength(2);
      expect(wire.docs.files.get(keyId(a))?.text).toBe(view.state.doc.toString());
    }
  },
);

test.each(["immediate", "delayed", "success"])(
  "a disconnected release waits for the %s reconnect claim",
  async (stage) => {
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
    await waitFor(() => expect(editor()).toHaveTextContent("alpha body"));
    const native = nativeOpen(async () => "popout-note-612e6d64");
    const call = wire.docs.call.bind(wire.docs);
    let resume!: () => void;
    const blocked = new Promise<void>((resolve) => {
      resume = resolve;
    });
    vi.spyOn(wire.docs, "call").mockImplementation(async (method, params) => {
      const reply = await call(method, params);
      if (method === "documents.release") await blocked;
      return reply;
    });
    const docs = useDocuments.getState();
    await userEvent.click(screen.getByRole("button", { name: "새 창으로 열기" }));
    await waitFor(() => expect(wire.docs.count("documents.release")).toBe(1));
    const reconnect = () => {
      if (stage !== "success") wire.docs.failing.set("documents.claim", "internal");
      wire.docs.reconnect();
      wire.connect();
    };
    await act(async () => {
      wire.close();
      wire.docs.disconnect();
      resume();
      if (stage === "immediate") reconnect();
      await docs.settled();
    });
    if (stage !== "immediate") await act(async () => reconnect());
    await waitFor(() => expect(wire.docs.count("documents.claim")).toBe(2));
    await act(() => docs.settled());
    expect(wire.client.state).toBe("ready");
    expect(native).not.toHaveBeenCalled();
    if (stage === "success") {
      expect(wire.docs.leases.has(docs.find(a)!.leaseId!)).toBe(true);
      expect(editor()).toHaveAttribute("aria-readonly", "false");
      return;
    }
    expect(docs.find(a)?.leaseId).toBeUndefined();
    expect(editor()).toHaveAttribute("aria-readonly", "true");
    expect(screen.getByRole("status", { name: "저장 상태" })).toHaveTextContent("편집권 확인 실패");
    wire.docs.failing.delete("documents.claim");
    await act(async () => {
      fireEvent.keyDown(editor(), { key: "s", code: "KeyS", ctrlKey: true });
      await docs.settled();
    });
    expect(wire.docs.count("documents.claim")).toBe(3);
    expect(wire.docs.leases.has(docs.find(a)!.leaseId!)).toBe(true);
    expect(editor()).toHaveAttribute("aria-readonly", "false");
  },
);

test("the folder of the selected note inside the vault is where a new shell starts", async () => {
  wire.handlers["system.info"] = () => ({ notesVault: "/owned/vault" });
  show();
  expect(activeSource()).toBeUndefined();
  act(() => noteSelection().select("회의 기록/2026/a.md"));
  await waitFor(() => expect(activeSource()).toEqual({ kind: "folder", path: "/owned/vault/회의 기록/2026" }));
  act(() => noteSelection().select("a.md"));
  await waitFor(() => expect(activeSource()).toEqual({ kind: "folder", path: "/owned/vault" }));
});

describe("a devbox: link", () => {
  const run = { kind: "run", id: "r1" } as const;
  const tabOf = (target: Parameters<typeof targetKey>[0]) =>
    findPane(useWorkbench.getState().layout, targetKey(target))?.tab;
  /** The note that was read has a tab of its own by now. */
  const kept = () => {
    expect(tabOf(noteTarget("a.md"))).toBeDefined();
    expect(tabOf(noteTarget("a.md"))?.preview).toBeFalsy();
  };
  const active = () => activePane(useWorkbench.getState().layout);
  let answer: () => Promise<void>;

  /** `a.md` read in the preview tab, `b.md` in a tab of its own, and the link pressed. */
  async function pressed() {
    useNoteViews.setState({ modes: { "a.md": "read" } });
    wire.handlers["notes.render"] = () => ({ html: '<a href="devbox:run/r1">실행</a>', mermaid: [] });
    const found = new Promise<void>((resolve) => {
      answer = () =>
        act(async () => {
          resolve();
          await new Promise((done) => setTimeout(done, 20));
        });
    });
    wire.handlers["runtime.get"] = async () => {
      await found;
      return { id: "r1" };
    };
    show();
    act(() => void openTarget(noteTarget("b.md")));
    await userEvent.click(await screen.findByRole("button", { name: "Alpha" }));
    fireEvent.click(await screen.findByRole("link", { name: "실행" }));
    await waitFor(() => expect(wire.requests("runtime.get")).toEqual([{ runId: "r1" }]));
    expect(tabOf(noteTarget("a.md"))).toMatchObject({ preview: true });
  }

  test("keeps the tab of the note and opens in the preview tab", async () => {
    await pressed();
    await answer();
    kept();
    expect(tabOf(run)).toMatchObject({ preview: true });
    expect(active()).toEqual(run);
  });

  test("leaves the tab the user went to meanwhile", async () => {
    await pressed();
    act(() => void openTarget(noteTarget("b.md")));
    await waitFor(() => expect(document.activeElement?.closest("[data-pane-target]")).not.toBeNull());
    await answer();
    expect(active()).toEqual(noteTarget("b.md"));
    kept();
    expect(tabOf(run)).toMatchObject({ preview: true });
  });
});

test.each(["conflict", "failure", "open-conflict", "open-failure"])(
  "a move opens both recoveries without the old folder (%s)",
  async (reason) => {
    const journal = memoryJournal();
    const old = { root: "vault", path: "old" };
    const moved = { root: "vault", path: "new" };
    const from = { ...old, path: "old/kept.md" };
    const to = { ...moved, path: "new/kept.md" };
    const baseRev = wire.docs.write(from, "disk");
    const first = { kind: "draft", seq: 2, baseRev, text: "original draft" } as const;
    const second = { ...first, text: "different draft" };
    await journal.put(from, first);
    await journal.put(to, second);
    if (reason.endsWith("failure")) vi.spyOn(journal, "move").mockRejectedValueOnce(new Error("aborted"));
    showNotes(wire, journal);
    await screen.findByRole("button", { name: "Alpha" });
    if (reason.startsWith("open-")) {
      const docs = useDocuments.getState();
      await act(async () => {
        docs.open(from, { kind: "note" });
        await docs.settled();
      });
      expect(docs.find(from)).toMatchObject({ state: "Recovering", recovery: { text: first.text } });
    }
    wire.docs.move(old, moved);
    wire.emit("documents.moved", { from: old, to: moved });
    const recover = () => screen.getByRole("button", { name: "이전 위치의 초안 열기" });
    await screen.findByRole("button", { name: "이전 위치의 초안 열기" });
    const open = vi.spyOn(workbench, "openTarget").mockReturnValueOnce(false);
    await userEvent.click(recover());
    expect(open).toHaveBeenCalledOnce();
    open.mockRestore();
    expect(recover()).toBeEnabled();
    act(() => {
      for (let i = 0; i < 6; i++) useToasts.getState().push({ tone: "info", title: "알림" });
    });
    await userEvent.click(recover());
    const docs = useDocuments.getState();
    await waitFor(() => expect(docs.find(from)).toMatchObject({ state: "Recovering", recovery: { text: first.text } }));
    act(() => void openTarget(noteTarget(to.path)));
    await waitFor(() => expect(docs.find(to)).toMatchObject({ state: "Recovering", recovery: { text: second.text } }));
    expect(await journal.get(from)).toEqual(first);
    expect(await journal.get(to)).toEqual(second);
    expect(wire.docs.count("documents.save")).toBe(0);
    expect(wire.docs.count("documents.journal_drop")).toBe(0);
    if (reason.startsWith("open-")) {
      await act(async () => {
        expect(await docs.closeSafely(to, "discardAll")).toBe(true);
      });
      expect(await journal.get(to)).toBeUndefined();
      expect(await journal.get(from)).toEqual(first);
    }
  },
);
