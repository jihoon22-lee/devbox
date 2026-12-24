import { undo } from "@codemirror/commands";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { editorScrolls } from "../features/documents/editorStates";
import { keyId, memoryJournal } from "../features/documents/offlineJournal";
import { useDocuments } from "../features/documents/store";
import { useTransitions } from "../features/documents/transition";
import { noteKey, noteTarget } from "../features/notes/notePaths";
import { openNotePopout } from "../features/notes/openNoteWindow";
import { showNotes } from "../features/notes/test-pane";
import { NotesWire } from "../features/notes/test-wire";
import { moveToTrash } from "../features/notes/trash";
import { useToasts } from "../ui";
import { findPane, LIMITS, openPane, targetsIn } from "./layout";
import { closeTargets, openTarget } from "./open";
import { changeLayout, resetWorkbench, useWorkbench } from "./store";
import { type Target, targetKey } from "./target";
import { checkLayout } from "./test-layout";

const key = (name: string) => targetKey(noteTarget(`${name}.md`));
const doc = (name: string) => useDocuments.getState().find(noteKey(`${name}.md`));
const layout = () => useWorkbench.getState().layout;
const panes = () => layout().tabs.flatMap((tab) => targetsIn(tab.root));
const shown = () => panes().map((target) => targetKey(target));
const titles = () => useToasts.getState().items.map((item) => item.title);
const pane = (name: string) => document.querySelector<HTMLElement>(`[data-pane-target='${key(name)}']`)!;
const editorIn = (name: string) => within(pane(name)).getByRole("textbox", { name: "노트 편집기" });
const viewIn = (name: string) => EditorView.findFromDOM(editorIn(name))!;
const settled = () => act(() => useDocuments.getState().settled());
const shell: Target = { kind: "terminal", id: "s" };

let wire: NotesWire;
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useToasts.setState({ items: [] });
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(260);
  wire = new NotesWire();
  for (const name of ["a", "b", "c"]) wire.docs.write(noteKey(`${name}.md`), `${name} body`);
  wire.handlers["notes.delete"] = () => ({ trashPath: ".trash/x/a.md" });
});
afterEach(async () => {
  cleanup();
  await useDocuments.getState().settled();
});

async function start(journal = memoryJournal()) {
  showNotes(wire, journal);
  await waitFor(() => expect(wire.client.state).toBe("ready"));
}
async function open(name: string, options: Parameters<typeof openTarget>[1] = {}) {
  act(() => void openTarget(noteTarget(`${name}.md`), options));
  await waitFor(() => expect(editorIn(name)).toHaveAttribute("aria-readonly", "false"));
}
const type = (name: string, text: string) =>
  act(() => viewIn(name).dispatch({ changes: { from: 0, insert: text }, selection: { anchor: text.length } }));
const preview = { place: "preview", show: "visible" } as const;

/** Holds the replies of one method until the result is called. */
function hold(method: string) {
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => {
    resume = resolve;
  });
  const call = wire.docs.call.bind(wire.docs);
  vi.spyOn(wire.docs, "call").mockImplementation(async (name, params) => {
    const reply = await call(name, params);
    if (name === method) await wait;
    return reply;
  });
  return () => act(async () => resume());
}

/** A conflict: the file changes under an edit that is not saved yet. */
async function conflict(name: string) {
  type(name, "mine ");
  await act(async () => {
    const rev = wire.docs.write(noteKey(`${name}.md`), "theirs");
    wire.emit("documents.changed", { key: noteKey(`${name}.md`), rev });
    await useDocuments.getState().settled();
  });
  await waitFor(() => expect(doc(name)?.state).toBe("Conflict"));
}

test("a note typed into is saved from a hidden tab, with its cursor, undo and scroll kept", async () => {
  await start();
  await open("a");
  type("a", "typed ");
  const claims = wire.docs.count("documents.claim");
  act(() => void openTarget(shell));
  expect(editorScrolls.has(doc("a")!.id)).toBe(true);
  await waitFor(() => expect(wire.docs.files.get(keyId(noteKey("a.md")))?.text).toBe("typed a body"), {
    timeout: 3_000,
  });
  await open("a");
  expect(viewIn("a").state.selection.main.head).toBe(6);
  expect(wire.docs.count("documents.claim")).toBe(claims);
  act(() => void undo(viewIn("a")));
  expect(viewIn("a").state.doc.toString()).toBe("a body");
});

test("the scroll of a hidden note follows a change made to its text", async () => {
  await start();
  await open("a");
  act(() => void openTarget(shell));
  const id = doc("a")!.id;
  const before = editorScrolls.get(id);
  act(() => useDocuments.getState().replace(noteKey("a.md"), "new line\na body"));
  expect(editorScrolls.get(id)).not.toBe(before);
});

test("notes pressed in turn share one tab and one session, and an edited one keeps its tab", async () => {
  await start();
  for (const name of ["a", "b", "c"]) await open(name, preview);
  await settled();
  expect(shown()).toEqual([key("c")]);
  expect(Object.values(useDocuments.getState().docs).map((d) => d.key.path)).toEqual(["c.md"]);
  await open("b", preview);
  type("b", "edited ");
  await open("c", preview);
  expect(shown()).toEqual([key("b"), key("c")]);
  expect(doc("b")?.text).toBe("edited b body");
});

test("a conflict that arrives as the preview tab is replaced keeps the old note in a tab behind", async () => {
  await start();
  await open("a", preview);
  const release = hold("documents.renew");
  act(() => {
    const d = doc("a")!;
    // The press lands first; the conflict is there before the old note is looked at.
    openTarget(noteTarget("b.md"), preview);
    useDocuments.setState({ docs: { ...useDocuments.getState().docs, [d.id]: { ...d, state: "Conflict" } } });
  });
  await release();
  await waitFor(() => expect(useTransitions.getState().busy.size).toBe(0));
  expect(shown()).toEqual([key("b"), key("a")]);
  expect(layout().tabs.find((tab) => tab.focused === key("a"))?.preview).toBeFalsy();
  expect(doc("a")?.state).toBe("Conflict");
});

test.each(["closed", "replaced"])(
  "a note pressed again while it is being %s comes back and is claimed once more",
  async (how) => {
    await start();
    await open("a", preview);
    const release = hold("documents.release");
    if (how === "closed") act(() => void closeTargets([key("a")]));
    else act(() => void openTarget(noteTarget("b.md"), preview));
    await waitFor(() => expect(wire.docs.count("documents.release")).toBe(1));
    act(() => void openTarget(noteTarget("a.md"), preview));
    const claims = wire.docs.of("documents.claim").filter((p) => (p.key as { path: string }).path === "a.md").length;
    await release();
    await waitFor(() => expect(editorIn("a")).toHaveAttribute("aria-readonly", "false"));
    expect(editorIn("a")).toHaveTextContent("a body");
    expect(wire.docs.of("documents.claim").filter((p) => (p.key as { path: string }).path === "a.md")).toHaveLength(
      claims + 1,
    );
    expect(titles()).toEqual([]);
  },
);

test("[초안 유지] on a shown note with a conflict closes its pane for good", async () => {
  await start();
  await open("a");
  await conflict("a");
  let closing!: Promise<boolean>;
  act(() => {
    closing = closeTargets([key("a")]);
  });
  await userEvent.click(await screen.findByRole("button", { name: "초안 유지" }));
  await act(async () => expect(await closing).toBe(true));
  await settled();
  expect(shown()).toEqual([]);
  expect(wire.docs.count("documents.claim")).toBe(1);
});

test.each(["shown", "hidden"])(
  "a %s note moved to the trash loses its pane and is not claimed again",
  async (where) => {
    await start();
    await open("a");
    if (where === "hidden") act(() => void openTarget(shell));
    await act(() => moveToTrash(wire.client, "a.md"));
    await settled();
    expect(shown()).toEqual(where === "hidden" ? [targetKey(shell)] : []);
    expect(wire.docs.count("documents.claim")).toBe(1);
  },
);

test.each(["shown", "hidden"])("a %s note that cannot be trashed keeps its pane and its text", async (where) => {
  wire.handlers["notes.delete"] = () => {
    throw new Error("no");
  };
  await start();
  await open("a");
  if (where === "hidden") act(() => void openTarget(shell));
  await act(() => moveToTrash(wire.client, "a.md"));
  if (where === "hidden") act(() => void openTarget(noteTarget("a.md")));
  await waitFor(() => expect(editorIn("a")).toHaveTextContent("a body"));
  expect(shown()).toContain(key("a"));
});

test("a restored note without a file shows no editor and claims only when asked", async () => {
  await start();
  act(() => void openTarget(noteTarget("gone.md")));
  expect(await screen.findByText("노트를 찾을 수 없습니다")).toBeVisible();
  expect(screen.queryByRole("textbox", { name: "노트 편집기" })).toBeNull();
  await settled();
  expect(wire.docs.leases.size).toBe(0);
  act(() => void openTarget(shell));
  const tab = layout().tabs.find((tab) => tab.focused === key("gone"))!;
  act(() => useWorkbench.setState({ layout: { ...layout(), active: tab.id } }));
  expect(screen.getByText("노트를 찾을 수 없습니다")).toBeVisible();
  expect(wire.docs.count("documents.claim")).toBe(1);
  expect(wire.docs.count("documents.save")).toBe(0);
  await userEvent.click(screen.getByRole("button", { name: "다시 확인" }));
  expect(await screen.findByText("노트를 찾을 수 없습니다")).toBeVisible();
  await waitFor(() => expect(wire.docs.count("documents.claim")).toBe(2));
  await settled();
  wire.docs.write(noteKey("gone.md"), "back again");
  await userEvent.click(screen.getByRole("button", { name: "다시 확인" }));
  await waitFor(() => expect(editorIn("gone")).toHaveTextContent("back again"));
  expect(wire.docs.count("documents.claim")).toBe(3);
});

test("making a new note of the same name fills the pane of a missing one, and [닫기] closes it", async () => {
  await start();
  act(() => void openTarget(noteTarget("new.md")));
  await screen.findByText("노트를 찾을 수 없습니다");
  await settled();
  wire.docs.write(noteKey("new.md"), "made");
  await open("new");
  expect(editorIn("new")).toHaveTextContent("made");
  act(() => void openTarget(noteTarget("other.md")));
  await userEvent.click(await screen.findByRole("button", { name: "닫기" }));
  expect(shown()).toEqual([key("new")]);
});

test("a note without a file but with a draft opens with the draft", async () => {
  wire.docs.journals.set(keyId(noteKey("gone.md")), { seq: 3, baseRev: null, text: "draft text", origin: "old" });
  await start();
  act(() => void openTarget(noteTarget("gone.md")));
  expect(await screen.findByRole("textbox", { name: "노트 편집기" })).toBeInTheDocument();
  await settled();
  expect(doc("gone")?.state).not.toBe("Clean");
  expect(screen.queryByText("노트를 찾을 수 없습니다")).toBeNull();
});

test("a document that never had a pane keeps its session and edit while panes come and go", async () => {
  await start();
  const code = { root: "project:p", path: "a.rs" };
  wire.docs.write(code, "fn main() {}");
  await act(async () => {
    useDocuments.getState().open(code, { kind: "code" });
    await useDocuments.getState().settled();
    useDocuments.getState().edit(code, "edited");
  });
  await open("a", preview);
  await open("b", preview);
  await act(() => closeTargets([key("b")]));
  await settled();
  expect(useDocuments.getState().find(code)?.text).toBe("edited");
});

test("a note deleted outside closes without a question or a warning", async () => {
  await start();
  await open("a");
  await act(async () => {
    wire.docs.files.delete(keyId(noteKey("a.md")));
    wire.emit("documents.changed", { key: noteKey("a.md"), rev: null });
    await useDocuments.getState().settled();
  });
  await waitFor(() => expect(doc("a")?.state).toBe("Orphaned"));
  await act(async () => expect(await closeTargets([key("a")])).toBe(true));
  expect(shown()).toEqual([]);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(titles()).toEqual([]);
});

test("a second close while the first one saves is silent, and the pane closes after the save", async () => {
  await start();
  await open("a");
  const release = hold("documents.save");
  type("a", "x ");
  fireEvent.keyDown(window, { code: "KeyW", ctrlKey: true, shiftKey: true });
  fireEvent.keyDown(window, { code: "KeyW", ctrlKey: true, shiftKey: true });
  expect(shown()).toEqual([key("a")]);
  await release();
  await waitFor(() => expect(shown()).toEqual([]));
  expect(titles()).toEqual([]);
  expect(wire.docs.files.get(keyId(noteKey("a.md")))?.text).toBe("x a body");
});

function fillTabs() {
  act(() => {
    for (let i = layout().tabs.length; i < LIMITS.tabs; i++)
      changeLayout((now) => openPane(now, { kind: "terminal", id: `t${i}` }, { place: "tab", show: false }));
  });
}

test("at 64 tabs the preview note closes before it is replaced, and the last pick wins", async () => {
  await start();
  await open("a", preview);
  fillTabs();
  const release = hold("documents.release");
  act(() => {
    expect(openTarget(noteTarget("b.md"), preview)).toBe(true);
    expect(openTarget(noteTarget("c.md"), preview)).toBe(true);
  });
  expect(shown()).toContain(key("a"));
  await release();
  await waitFor(() => expect(editorIn("c")).toHaveTextContent("c body"));
  expect(shown()).not.toContain(key("a"));
  expect(shown()).not.toContain(key("b"));
  expect(layout().tabs).toHaveLength(LIMITS.tabs);
});

test("at 64 tabs a preview note that cannot close stays, with one warning", async () => {
  await start();
  await open("a", preview);
  fillTabs();
  wire.docs.failing.set("documents.release", "internal");
  act(() => void openTarget(noteTarget("b.md"), preview));
  await waitFor(() => expect(useTransitions.getState().busy.size).toBe(0));
  await waitFor(() => expect(titles()).toEqual(["탭을 더 열 수 없습니다"]));
  expect(shown()).toContain(key("a"));
  expect(shown()).not.toContain(key("b"));
});

test.each(["refused", "offline"])(
  "closing a note whose save is %s keeps pane and text, with one warning",
  async (why) => {
    await start();
    await open("a");
    if (why === "refused") wire.docs.failing.set("documents.save", "documents.too_large");
    else act(() => wire.docs.disconnect());
    type("a", "kept ");
    await act(async () => expect(await closeTargets([key("a")])).toBe(false));
    expect(shown()).toEqual([key("a")]);
    expect(editorIn("a")).toHaveTextContent("kept a body");
    expect(titles()).toEqual(["닫지 못한 문서가 있습니다"]);
  },
);

test("cancelling the choice keeps every pane that was to close", async () => {
  await start();
  await open("a");
  await open("b", { place: "right" });
  await conflict("b");
  act(() => void openTarget(shell, { place: "down" }));
  let closing!: Promise<boolean>;
  act(() => {
    closing = closeTargets([key("a"), key("b"), targetKey(shell)]);
  });
  await userEvent.click(await screen.findByRole("button", { name: "취소" }));
  await act(async () => expect(await closing).toBe(false));
  expect(shown()).toHaveLength(3);
  expect(titles()).toEqual([]);
});

test("nothing opens or closes while the window closes", async () => {
  await start();
  await open("a");
  act(() => useDocuments.setState({ windowClosing: true }));
  expect(openTarget(noteTarget("b.md"))).toBe(false);
  await act(async () => expect(await closeTargets([key("a")])).toBe(false));
  expect(shown()).toEqual([key("a")]);
  act(() => useDocuments.setState({ windowClosing: false }));
});

test.each(["fails", "cancels", "comes back", "succeeds"])("a hand-over that %s", async (how) => {
  // Closed at once, so that `openPopout` never takes it for a window it can use again.
  const made = { closed: true, focus() {} } as unknown as Window;
  const popout = vi.spyOn(window, "open").mockReturnValue(made);
  await start();
  await open("a");
  await open("b", { place: "right" });
  const neighbour = viewIn("b");
  if (how === "fails")
    popout.mockImplementation(() => {
      throw new Error("blocked");
    });
  if (how === "cancels") wire.docs.failing.set("documents.release", "internal");
  if (how === "comes back")
    popout.mockImplementation(() => {
      // The user left the pane and came back while the window was made.
      changeLayout((now) => openPane(now, noteTarget("b.md"), { place: "tab", show: true }));
      changeLayout((now) => openPane(now, noteTarget("a.md"), { place: "tab", show: true }));
      return made;
    });
  await act(() => openNotePopout("a.md"));
  await settled();
  if (how === "succeeds") expect(shown()).toEqual([key("b")]);
  else expect(shown()).toEqual([key("a"), key("b")]);
  await waitFor(() => expect(editorIn("b")).toBeInTheDocument());
  expect(viewIn("b")).toBe(neighbour);
  if (how !== "succeeds") await waitFor(() => expect(editorIn("a")).toHaveAttribute("aria-readonly", "false"));
});

test("a preview tab replaced while its note is handed over never leaves an edit without a pane", async () => {
  vi.spyOn(window, "open").mockReturnValue(null);
  await start();
  await open("a", preview);
  wire.docs.failing.set("documents.release", "internal");
  const release = hold("documents.save");
  type("a", "x ");
  let handing!: Promise<void>;
  act(() => {
    handing = openNotePopout("a.md");
  });
  act(() => void openTarget(noteTarget("b.md"), preview));
  wire.docs.failing.set("documents.save", "documents.too_large");
  await release();
  await act(() => handing);
  await settled();
  await waitFor(() => expect(useTransitions.getState().busy.size).toBe(0));
  if (doc("a") && doc("a")!.editSeq > doc("a")!.savedSeq) expect(shown()).toContain(key("a"));
});

test("renaming a folder moves the panes of hidden notes without another claim", async () => {
  wire.docs.write(noteKey("dir/x.md"), "x");
  wire.docs.write(noteKey("dir/y.md"), "y");
  await start();
  await open("dir/x");
  await open("dir/y");
  act(() => void openTarget(shell));
  const claims = wire.docs.count("documents.claim");
  await act(async () => {
    wire.docs.move(noteKey("dir"), noteKey("moved"));
    wire.emit("documents.moved", { from: noteKey("dir"), to: noteKey("moved") });
    await useDocuments.getState().settled();
  });
  expect(shown()).toEqual([key("moved/x"), key("moved/y"), targetKey(shell)]);
  await open("moved/x");
  expect(wire.docs.count("documents.claim")).toBe(claims);
});

test("a pane restored behind moves with a rename before it ever claimed", async () => {
  await start();
  act(() => void openTarget(noteTarget("a.md"), { show: "behind" }));
  act(() => wire.emit("documents.moved", { from: noteKey("a.md"), to: noteKey("z.md") }));
  await waitFor(() => expect(shown()).toEqual([key("z")]));
});

test.each(["link", "summary"])(
  "an answer of a %s that comes after the user went elsewhere opens behind",
  async (what) => {
    let answer!: () => void;
    const wait = new Promise<void>((resolve) => {
      answer = resolve;
    });
    const to = { path: "b.md" };
    wire.handlers["notes.resolve"] = () => wait.then(() => ({ paths: [to.path], ambiguous: false }));
    wire.handlers["notes.insert_summary"] = () => wait.then(() => ({ ...to, created: false, rev: "2" }));
    wire.handlers["notes.render"] = () => ({ html: '<a href="b.md">next</a>', mermaid: [] });
    await start();
    await open("a");
    act(() => void openTarget(shell, { place: "right" }));
    act(() => void openTarget(noteTarget("a.md")));
    if (what === "link") {
      await userEvent.click(within(pane("a")).getByRole("button", { name: "미리보기 분할" }));
      await userEvent.click(await screen.findByText("next", {}, { timeout: 3_000 }));
    } else await userEvent.click(within(pane("a")).getByRole("button", { name: "오늘 일일 노트에 활동 넣기" }));
    const terminal = screen.getByRole("textbox", { name: "셸 입력" });
    await userEvent.click(terminal);
    await act(async () => answer());
    await waitFor(() => expect(shown()).toContain(key("b")));
    expect(layout().active).toBe(findPane(layout(), targetKey(shell))!.tab.id);
    expect(terminal).toHaveFocus();
  },
);

/** A seeded generator, so that a failing run can be repeated. */
function random(seed: number) {
  let state = seed;
  return (n: number) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return (state >>> 8) % n;
  };
}

test("over 500 random steps no edit is left without a pane and the layout stays valid", async () => {
  const seed = Number(process.env.DEVBOX_SEED) || (Date.now() % 100_000) + 1;
  const next = random(seed);
  const names = ["a", "b", "c", "d"];
  wire.docs.write(noteKey("d.md"), "d body");
  await start();
  let renames = 0;
  let online = true;
  const quiet = async () => {
    await act(async () => {
      await useDocuments.getState().settled();
    });
    await waitFor(() => expect(useTransitions.getState().busy.size).toBe(0));
  };
  for (let step = 0; step < 500; step++) {
    const i = next(4);
    const name = names[i]!;
    const what = online || next(3) ? next(9) : 7;
    await act(async () => {
      if (what <= 1) openTarget(noteTarget(`${name}.md`), preview);
      else if (what === 2) openTarget(noteTarget(`${name}.md`), { place: next(2) ? "tab" : "right" });
      else if (what <= 4) {
        const d = doc(name);
        if (d) useDocuments.getState().replace(d.key, `${step} ${d.text}`.slice(0, 80));
      } else if (what === 5) void closeTargets([key(name)]);
      else if (what === 6 && online) {
        const to = `${"abcd"[i]}${++renames}`;
        if (wire.docs.files.has(keyId(noteKey(`${name}.md`)))) {
          names[i] = to;
          wire.docs.move(noteKey(`${name}.md`), noteKey(`${to}.md`));
          wire.emit("documents.moved", { from: noteKey(`${name}.md`), to: noteKey(`${to}.md`) });
        }
      } else if (what === 7 && (!online || next(4) === 0)) {
        // Offline for a short while only: a note opened then cannot be edited.
        if (online) wire.docs.disconnect();
        else wire.docs.reconnect();
        online = !online;
      }
    });
    await quiet();
    // The dialog of a choice that only the user can make.
    const cancel = screen.queryByRole("button", { name: "취소" });
    if (cancel) await act(async () => fireEvent.click(cancel));
    const open = new Set(shown());
    for (const d of Object.values(useDocuments.getState().docs))
      if (d.editSeq > d.savedSeq)
        expect(open.has(targetKey(noteTarget(d.key.path))), `seed ${seed} step ${step}: ${d.key.path}`).toBe(true);
    expect(() => checkLayout(layout()), `seed ${seed} step ${step}`).not.toThrow();
  }
}, 120_000);
