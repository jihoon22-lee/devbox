import { undo } from "@codemirror/commands";
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import { editorScrolls } from "../features/documents/editorStates";
import { keyId } from "../features/documents/offlineJournal";
import { useDocuments } from "../features/documents/store";
import { useTransitions } from "../features/documents/transition";
import { noteKey, noteTarget } from "../features/notes/notePaths";
import { openNoteResult, usePlaces } from "../features/notes/notePlace";
import { moveToTrash } from "../features/notes/trash";
import { findPane, LIMITS, openPane } from "./layout";
import { closeTargets, openTarget } from "./open";
import { changeLayout, useWorkbench } from "./store";
import { targetKey } from "./target";
import {
  conflict,
  doc,
  editorIn,
  hold,
  key,
  layout,
  open,
  pane,
  preview,
  settled,
  setUpNotes,
  shell,
  shown,
  start,
  titles,
  type,
  viewIn,
  wire,
} from "./test-documents";
// Keep the first editor transform outside the wait for an editable pane.
import "../features/notes/NoteBody";

setUpNotes();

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

test("a note hidden again before its scroll was put back keeps that scroll", async () => {
  await start();
  await open("a");
  act(() => void openTarget(shell));
  const id = doc("a")!.id;
  const kept = editorScrolls.get(id);
  // As a remount does at once (StrictMode), before the editor has measured itself.
  act(() => void openTarget(noteTarget("a.md")));
  act(() => void openTarget(shell));
  expect(editorScrolls.get(id)).toBe(kept);
});

test("a closed note leaves no scroll entry behind", async () => {
  await start();
  await open("a");
  const id = doc("a")!.id;
  await act(() => closeTargets([key("a")]));
  await settled();
  expect(editorScrolls.has(id)).toBe(false);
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

test("a note nobody typed into, deleted outside, closes without a question or a warning", async () => {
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

/** a.md typed into and autosaved, then deleted outside: nothing is unsaved, and no file holds the text. */
async function typedSavedDeleted() {
  await start();
  await open("a");
  type("a", "typed ");
  await waitFor(() => expect(wire.docs.files.get(keyId(noteKey("a.md")))?.text).toBe("typed a body"), {
    timeout: 3000,
  });
  await waitFor(() => expect(doc("a")?.state).toBe("Clean"));
  await act(async () => {
    wire.docs.files.delete(keyId(noteKey("a.md")));
    wire.emit("documents.changed", { key: noteKey("a.md"), rev: null });
    await useDocuments.getState().settled();
  });
  await waitFor(() => expect(doc("a")?.state).toBe("Orphaned"));
}

test("a note typed into, saved and deleted outside asks when its pane closes, and the kept draft is offered", async () => {
  await typedSavedDeleted();
  let closing!: Promise<unknown>;
  act(() => {
    closing = closeTargets([key("a")]);
  });
  const dialog = await screen.findByRole("dialog");
  fireEvent.click(within(dialog).getByRole("button", { name: "초안 유지" }));
  await act(async () => expect(await closing).toBe(true));
  await settled();
  expect(shown()).toEqual([]);
  expect(wire.docs.journals.get(keyId(noteKey("a.md")))?.text).toBe("typed a body");
  expect(wire.docs.files.has(keyId(noteKey("a.md")))).toBe(false);
  act(() => void openTarget(noteTarget("a.md")));
  await waitFor(() => expect(doc("a")?.recovery?.text).toBe("typed a body"));
});

test("closing the window asks about a note typed into, saved and deleted outside, and keeps its draft", async () => {
  await typedSavedDeleted();
  const choose = vi.fn(async (docs: { id: string }[]) =>
    Object.fromEntries(docs.map(({ id }) => [id, "keep" as const])),
  );
  await act(async () => expect(await useDocuments.getState().prepareWindowClose(choose)).toBe(true));
  expect(choose).toHaveBeenCalledOnce();
  expect(wire.docs.journals.get(keyId(noteKey("a.md")))?.text).toBe("typed a body");
});

test.each(["다시 만들기", "버림"])("[%s] on a typed note deleted after its autosave closes it", async (choice) => {
  await typedSavedDeleted();
  let closing!: Promise<unknown>;
  act(() => {
    closing = closeTargets([key("a")]);
  });
  fireEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: choice }));
  await act(async () => expect(await closing).toBe(true));
  await settled();
  expect(shown()).toEqual([]);
  expect(wire.docs.files.get(keyId(noteKey("a.md")))?.text).toBe(choice === "다시 만들기" ? "typed a body" : undefined);
  expect(wire.docs.journals.get(keyId(noteKey("a.md")))).toBeUndefined();
});

test("a note typed into and moved to the trash in Devbox closes without a question", async () => {
  await start();
  await open("a");
  type("a", "typed ");
  await waitFor(() => expect(doc("a")?.state).toBe("Clean"), { timeout: 3000 });
  wire.handlers["notes.delete"] = () => ({ trashPath: ".trash/a.md" });
  await act(async () => expect(await moveToTrash(wire.client, "a.md")).toBe(true));
  expect(shown()).toEqual([]);
  expect(screen.queryByRole("dialog")).toBeNull();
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

test("a preview replacement only takes the last search position and a title hit leaves it there", async () => {
  await start();
  await open("a", preview);
  fillTabs();
  const release = hold("documents.release");
  act(() => {
    for (const path of ["b.md", "c.md"]) openNoteResult({ path, found: { atUtf16: 2, text: "body" } });
  });
  await release();
  await waitFor(() => expect(editorIn("c")).toHaveTextContent("c body"));
  const view = viewIn("c");
  await waitFor(() => expect(view.state.selection.main.toJSON()).toEqual({ anchor: 2, head: 6 }));
  expect(usePlaces.getState().places).toEqual({});
  act(() => openNoteResult({ path: "c.md" }));
  expect(view.state.selection.main.toJSON()).toEqual({ anchor: 2, head: 6 });
});

test("a failed preview replacement at the tab limit leaves no search position for the next open", async () => {
  await start();
  await open("a", preview);
  fillTabs();
  wire.docs.failing.set("documents.release", "internal");
  act(() => openNoteResult({ path: "b.md", found: { atUtf16: 2, text: "body" } }));
  await waitFor(() => expect(titles()).toEqual(["탭을 더 열 수 없습니다"]));
  expect(usePlaces.getState().places["b.md"]).toBeUndefined();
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
