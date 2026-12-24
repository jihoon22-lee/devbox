import { EditorView } from "@codemirror/view";
import { act, cleanup, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, vi } from "vitest";
import { memoryJournal } from "../features/documents/offlineJournal";
import { useDocuments } from "../features/documents/store";
import { noteKey, noteTarget } from "../features/notes/notePaths";
import { showNotes } from "../features/notes/test-pane";
import { NotesWire } from "../features/notes/test-wire";
import { useToasts } from "../ui";
import { targetsIn } from "./layout";
import { openTarget } from "./open";
import { resetWorkbench, useWorkbench } from "./store";
import { type Target, targetKey } from "./target";

export const key = (name: string) => targetKey(noteTarget(`${name}.md`));
export const doc = (name: string) => useDocuments.getState().find(noteKey(`${name}.md`));
export const layout = () => useWorkbench.getState().layout;
export const panes = () => layout().tabs.flatMap((tab) => targetsIn(tab.root));
export const shown = () => panes().map((target) => targetKey(target));
export const titles = () => useToasts.getState().items.map((item) => item.title);
export const pane = (name: string) => document.querySelector<HTMLElement>(`[data-pane-target='${key(name)}']`)!;
export const editorIn = (name: string) => within(pane(name)).getByRole("textbox", { name: "노트 편집기" });
export const viewIn = (name: string) => EditorView.findFromDOM(editorIn(name))!;
export const settled = () => act(() => useDocuments.getState().settled());
export const shell: Target = { kind: "terminal", id: "s" };

export let wire: NotesWire;

/** A clean body and three notes for each test of the file that calls it. */
export function setUpNotes() {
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
}

export async function start(journal = memoryJournal()) {
  showNotes(wire, journal);
  await waitFor(() => expect(wire.client.state).toBe("ready"));
}
export async function open(name: string, options: Parameters<typeof openTarget>[1] = {}) {
  act(() => void openTarget(noteTarget(`${name}.md`), options));
  await waitFor(() => expect(editorIn(name)).toHaveAttribute("aria-readonly", "false"));
}
export const type = (name: string, text: string) =>
  act(() => viewIn(name).dispatch({ changes: { from: 0, insert: text }, selection: { anchor: text.length } }));
export const preview = { place: "preview", show: "visible" } as const;

/** Holds the calls of one method, so that a refusal set for it arrives late too. */
export function holdBefore(method: string) {
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => {
    resume = resolve;
  });
  const call = wire.docs.call.bind(wire.docs);
  vi.spyOn(wire.docs, "call").mockImplementation(async (name, params) => {
    if (name === method) await wait;
    return call(name, params);
  });
  return () => act(async () => resume());
}

/** Holds the replies of one method until the result is called. */
export function hold(method: string) {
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
export async function conflict(name: string) {
  type(name, "mine ");
  await act(async () => {
    const rev = wire.docs.write(noteKey(`${name}.md`), "theirs");
    wire.emit("documents.changed", { key: noteKey(`${name}.md`), rev });
    await useDocuments.getState().settled();
  });
  await waitFor(() => expect(doc(name)?.state).toBe("Conflict"));
}
