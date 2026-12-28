import { useEffect, useMemo, useState } from "react";
import { documentText, sameText } from "../../documents/documentText";
import { useDocuments } from "../../documents/store";
import { noteKey } from "../notePaths";
import type { ReadBlock } from "../readMarks";

export interface DatabaseSlot {
  readonly host: HTMLElement;
  claim(box: HTMLElement, from: "editor" | "read", told: (waiting: boolean) => void): () => void;
  readonly placed: boolean;
}

interface Claim {
  box: HTMLElement;
  from: "editor" | "read";
  told(waiting: boolean): void;
}

export function createSlot(start?: () => void): DatabaseSlot {
  const host = document.createElement("div");
  host.dataset.databaseHost = "";
  const claims = new Set<Claim>();
  let placed = false;
  let owner: Claim | undefined;
  function place() {
    const next = [...claims].find((item) => item.from === "editor") ?? claims.values().next().value;
    if (owner === next) return;
    host.remove();
    if (owner && claims.has(owner)) owner.told(true);
    owner = next;
    if (!owner) return;
    owner.told(false);
    owner.box.append(host);
    // CodeMirror claims the host while drawing a detached widget. Scroll offsets
    // assigned before the widget gets a layout box are lost in Chromium.
    const notify = () => {
      if (owner === next && host.isConnected) host.dispatchEvent(new Event("db-placed"));
    };
    if (host.isConnected) notify();
    else queueMicrotask(notify);
    if (!placed) {
      placed = true;
      start?.();
    }
  }
  return {
    host,
    get placed() {
      return placed;
    },
    claim(box, from, told) {
      const claim = { box, from, told };
      claims.add(claim);
      place();
      if (owner !== claim) told(true);
      return () => {
        claims.delete(claim);
        place();
      };
    },
  };
}

/** A pointer transfer can leave the body active between focusout and focusin. */
export function afterHostFocus(host: HTMLElement | undefined, ready: () => void): () => void {
  if (!host?.contains(document.activeElement)) {
    ready();
    return () => {};
  }
  const node = host;
  let frame: number | undefined;
  function stop() {
    node.removeEventListener("focusout", leave);
    if (frame !== undefined) cancelAnimationFrame(frame);
  }
  function finish() {
    stop();
    ready();
  }
  function leave(event: FocusEvent) {
    if (frame !== undefined) cancelAnimationFrame(frame);
    if (event.relatedTarget instanceof Node) {
      if (!node.contains(event.relatedTarget)) finish();
      return;
    }
    frame = requestAnimationFrame(() => {
      if (!node.contains(document.activeElement)) finish();
    });
  }
  node.addEventListener("focusout", leave);
  return stop;
}

// The cheap fence check runs after the same quiet interval as the outline.
// The renderer decides which fences really are top-level blocks.
const fence = /^ {0,3}(?:`{3,}|~{3,})[ \t]*devbox-db(?:\s|$)/m;
export function useDatabaseSlot(path: string, docId: string | undefined) {
  const [started, setStarted] = useState<DatabaseSlot>();
  const [present, setPresent] = useState<DatabaseSlot>();
  // A rename rekeys the query while the same editor retains its widget.
  const { slot } = useMemo(() => {
    const current = createSlot(() => setStarted(current));
    return { slot: current, docId };
  }, [docId]);
  useEffect(() => {
    const key = noteKey(path);
    const text = () => documentText(docId ? useDocuments.getState().docs[docId] : useDocuments.getState().find(key));
    let last = text();
    let cancel: (() => void) | undefined;
    const check = () => {
      if (last && fence.test(typeof last === "string" ? last : last.text)) setPresent(slot);
      else cancel = afterHostFocus(slot.host, () => setPresent(undefined));
    };
    check();
    let timer: ReturnType<typeof setTimeout>;
    const off = useDocuments.subscribe(() => {
      const now = text();
      if (sameText(last, now)) return;
      const first = last === undefined;
      cancel?.();
      last = now;
      clearTimeout(timer);
      if (first) check();
      else timer = setTimeout(check, 300);
    });
    return () => {
      cancel?.();
      off();
      clearTimeout(timer);
    };
  }, [path, slot, docId]);
  return { editor: slot, slot: present === slot ? slot : undefined, show: present === slot && started === slot };
}

export function placeDatabase(root: HTMLElement, blocks: ReadBlock[], slot: DatabaseSlot, besideEditor: boolean) {
  const pre = root.querySelector(":scope > pre > code.language-devbox-db")?.parentElement;
  if (!pre) return;
  const box = document.createElement("div");
  const block = blocks.find((block) => block.element === pre);
  if (block) block.element = box;
  pre.replaceWith(box);
  const told = (waiting: boolean) => {
    box.textContent = waiting ? "데이터베이스는 편집 화면에 보입니다." : "";
  };
  if (besideEditor) {
    told(true);
    return;
  }
  return slot.claim(box, "read", told);
}
