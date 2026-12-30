import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import { keyId } from "../features/documents/offlineJournal";
import { useDocuments } from "../features/documents/store";
import { useTransitions } from "../features/documents/transition";
import { noteKey, noteTarget } from "../features/notes/notePaths";
import { openNotePopout } from "../features/notes/openNoteWindow";
import { openPane } from "./layout";
import { closeTargets, openTarget } from "./open";
import { changeLayout, useWorkbench } from "./store";
import { targetKey } from "./target";
import {
  conflict,
  doc,
  editorIn,
  hold,
  holdBefore,
  key,
  layout,
  open,
  preview,
  settled,
  setUpNotes,
  shown,
  start,
  type,
  viewIn,
  wire,
} from "./test-documents";
import { checkLayout } from "./test-layout";
// Keep the first editor transform outside the wait for an editable pane.
import "../features/notes/NoteBody";

setUpNotes();

const journaled = (name: string) => wire.docs.journals.get(keyId(noteKey(`${name}.md`)))?.text;

test("a refused save during a close still leaves a recovery copy, without another key", async () => {
  await start();
  await open("a");
  wire.docs.failing.set("documents.save", "documents.too_large");
  type("a", "kept ");
  await act(async () => expect(await closeTargets([key("a")])).toBe(false));
  await waitFor(() => expect(journaled("a")).toBe("kept a body"), { timeout: 3_000 });
});

test("a note renamed while it is closing is saved under its new name, without another key", async () => {
  await start();
  await open("a");
  type("a", "kept ");
  let closing!: Promise<boolean>;
  act(() => {
    closing = closeTargets([key("a")]);
    wire.docs.move(noteKey("a.md"), noteKey("z.md"));
    wire.emit("documents.moved", { from: noteKey("a.md"), to: noteKey("z.md") });
  });
  await act(async () => void (await closing));
  await waitFor(() => expect(wire.docs.files.get(keyId(noteKey("z.md")))?.text).toBe("kept a body"), {
    timeout: 3_000,
  });
  expect(shown()).toEqual([key("z")]);
});

test("a note deleted outside while another one is asked about is not written again", async () => {
  await start();
  await open("a");
  await open("b", { place: "right" });
  await conflict("b");
  type("a", "mine ");
  let closing!: Promise<boolean>;
  act(() => {
    closing = closeTargets([key("a"), key("b")]);
  });
  const keep = await screen.findByRole("button", { name: "초안 유지" });
  act(() => {
    wire.docs.files.delete(keyId(noteKey("a.md")));
    wire.emit("documents.changed", { key: noteKey("a.md"), rev: null });
  });
  await userEvent.click(keep);
  await act(async () => expect(await closing).toBe(false));
  await settled();
  expect(wire.docs.files.has(keyId(noteKey("a.md")))).toBe(false);
  expect(shown()).toEqual([key("a")]);
  expect(editorIn("a")).toHaveTextContent("mine a body");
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

test("a note edited and handed over keeps its pane when the hand-over fails", async () => {
  vi.spyOn(window, "open").mockReturnValue(null);
  await start();
  await open("a", preview);
  const release = hold("documents.save");
  type("a", "x ");
  let handing!: Promise<void>;
  act(() => {
    handing = openNotePopout("a.md");
  });
  act(() => void openTarget(noteTarget("b.md"), preview));
  wire.docs.failing.set("documents.release", "internal");
  await release();
  await act(() => handing);
  await settled();
  await waitFor(() => expect(useTransitions.getState().busy.size).toBe(0));
  expect(doc("a")?.text).toBe("x a body");
  expect(shown()).toEqual([key("a"), key("b")]);
});

test("a preview tab replaced during a hand-over is looked at again when the hand-over ends", async () => {
  vi.spyOn(window, "open").mockReturnValue(null);
  await start();
  await open("a", preview);
  wire.docs.failing.set("documents.release", "internal");
  const release = holdBefore("documents.release");
  let handing!: Promise<void>;
  act(() => {
    handing = openNotePopout("a.md");
  });
  act(() => void openTarget(noteTarget("b.md"), preview));
  expect(useTransitions.getState().busy.size).toBe(1);
  expect(shown()).toEqual([key("b")]);
  await release();
  await act(() => handing);
  // It cannot close, so it comes back as a tab behind.
  await waitFor(() => expect(shown()).toEqual([key("b"), key("a")]));
  expect(doc("a")).toBeDefined();
});

/** Asks for a note that is not there and closes its pane again. */
async function missAndClose(name: string) {
  act(() => void openTarget(noteTarget(`${name}.md`)));
  await userEvent.click(await screen.findByRole("button", { name: "닫기" }));
  await settled();
}
const rename = (from: string, to: string) =>
  act(async () => {
    wire.docs.move(noteKey(`${from}.md`), noteKey(`${to}.md`));
    wire.emit("documents.moved", { from: noteKey(`${from}.md`), to: noteKey(`${to}.md`) });
    await useDocuments.getState().settled();
  });

test("an open note renamed to a name that was once missing keeps its editor", async () => {
  await start();
  await missAndClose("z");
  await open("a");
  type("a", "edited ");
  await rename("a", "z");
  await waitFor(() => expect(editorIn("z")).toHaveTextContent("edited a body"));
  expect(screen.queryByText("노트를 찾을 수 없습니다")).toBeNull();
});

test("a pane without a session renamed to a once missing name opens the note", async () => {
  await start();
  await missAndClose("z");
  act(() => void openTarget(noteTarget("a.md"), { show: "behind" }));
  await rename("a", "z");
  const tab = layout().tabs.find((tab) => tab.focused === key("z"))!;
  act(() => useWorkbench.setState({ layout: { ...layout(), active: tab.id } }));
  await waitFor(() => expect(editorIn("z")).toHaveTextContent("a body"));
});

test("a note renamed during a failing hand-over, its pane replaced, comes back under its new name", async () => {
  vi.spyOn(window, "open").mockReturnValue(null);
  await start();
  await open("a", preview);
  wire.docs.failing.set("documents.release", "internal");
  const release = holdBefore("documents.release");
  let handing!: Promise<void>;
  act(() => {
    handing = openNotePopout("a.md");
  });
  act(() => void openTarget(noteTarget("b.md"), preview));
  act(() => {
    wire.docs.move(noteKey("a.md"), noteKey("z.md"));
    wire.emit("documents.moved", { from: noteKey("a.md"), to: noteKey("z.md") });
  });
  await release();
  await act(() => handing);
  await waitFor(() => expect(shown()).toEqual([key("b"), key("z")]));
  expect(doc("z")).toBeDefined();
});

test("a close with [버림] that fails does not save the note", async () => {
  await start();
  await open("a");
  await conflict("a");
  let closing!: Promise<boolean>;
  act(() => {
    closing = closeTargets([key("a")]);
  });
  const discard = await screen.findByRole("button", { name: "버림" });
  // Merged while the dialog asks: the answer is about a text that is gone, so the close is refused.
  act(() => useDocuments.getState().dispatch(doc("a")!.id, { type: "resolve", choice: "merged", text: "merged" }));
  const saves = wire.docs.count("documents.save");
  await userEvent.click(discard);
  await act(async () => expect(await closing).toBe(false));
  expect(wire.docs.count("documents.save")).toBe(saves);
  expect(doc("a")?.text).toBe("merged");
  expect(shown()).toEqual([key("a")]);
});

test("a preview note renamed while it is being replaced is not left without a pane", async () => {
  await start();
  await open("a", preview);
  const release = hold("documents.release");
  act(() => void openTarget(noteTarget("b.md"), preview));
  await waitFor(() => expect(wire.docs.count("documents.release")).toBe(1));
  act(() => {
    wire.docs.move(noteKey("a.md"), noteKey("z.md"));
    wire.emit("documents.moved", { from: noteKey("a.md"), to: noteKey("z.md") });
  });
  await release();
  await waitFor(() => expect(useTransitions.getState().busy.size).toBe(0));
  await settled();
  expect(doc("z")).toBeDefined();
  expect(shown()).toEqual([key("b"), key("z")]);
});

/** A seeded generator, so that a failing run can be repeated. */
function random(seed: number) {
  let state = seed;
  return (n: number) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return (state >>> 8) % n;
  };
}

test("over 40 random steps, with actions that overlap, no edit is left without a pane", async () => {
  // Fixed, so that a required check cannot fail by chance. Set DEVBOX_SEED to try others.
  const seed = Number(process.env.DEVBOX_SEED) || 1;
  const next = random(seed);
  const names = ["a", "b", "c", "d"];
  wire.docs.write(noteKey("d.md"), "d body");
  await start();
  let renames = 0;
  let online = true;
  const act1 = (step: number) => {
    const i = next(4);
    const name = names[i]!;
    const what = online || next(3) ? next(9) : 7;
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
  };
  for (let step = 0; step < 40; step++) {
    // Half of the steps start a second and a third action before the first one settles.
    const actions = next(2) ? 1 + next(2) + 1 : 1;
    await act(async () => {
      for (let n = 0; n < actions; n++) {
        act1(step);
        // One turn, so that the earlier action is under way.
        await Promise.resolve();
      }
    });
    await act(async () => {
      await useDocuments.getState().settled();
    });
    await waitFor(() => expect(useTransitions.getState().busy.size).toBe(0));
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
