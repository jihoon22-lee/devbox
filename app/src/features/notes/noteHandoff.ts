import { emitTo, listen } from "@tauri-apps/api/event";
import { activeEditors, EDITABLE } from "../documents/editorStates";
import { noteHandoffTimeout as timeout } from "../documents/effects";
import { useDocuments } from "../documents/store";
import { windowId } from "../documents/windowId";
import { type NoteDestination, nativePopoutLabel, popoutLabel } from "../terminal/popout";
import { noteKey } from "./notePaths";

const requestEvent = "devbox://note-handoff";
const replyEvent = (id: string) => `${requestEvent}/${id}`;
// Leases::dead expires strictly after 60 seconds, including after a late renew.
const lifetime = 60_000;
const afterLease = lifetime + 1_000;
type Request = { id: string; label: string; expires: number; displayOnly?: true };
type Reply = {
  id: string;
  label: string;
  status: "shown" | "editable" | "checking" | "renewing" | "renewed" | "accepted" | "declined" | "unconfirmed";
};

function isRequest(value: unknown): value is Request {
  const input = value as Partial<Request> | null;
  return (
    typeof input?.id === "string" &&
    /^[0-9a-f-]{36}$/.test(input.id) &&
    typeof input.label === "string" &&
    (input.displayOnly === undefined || input.displayOnly === true) &&
    typeof input.expires === "number" &&
    input.expires > Date.now() &&
    input.expires <= Date.now() + timeout
  );
}

/** A focus or successful native invocation alone says nothing about the note still on screen. */
export function requestNoteHandoff(
  { label, browser }: NoteDestination,
  current: () => boolean,
  recovery?: "display" | "editor" | ((expires: number) => Promise<void>),
  first?: Promise<boolean>,
) {
  const message: Request = { id: crypto.randomUUID(), label, expires: Date.now() + timeout };
  if (typeof recovery === "string") message.displayOnly = true;
  const returned = typeof recovery === "function" ? recovery : undefined;
  return new Promise<boolean>((resolve) => {
    let off: (() => void) | undefined;
    let checking = false;
    let firstRefusal: number | undefined;
    let renewing = false;
    let renewed: number | undefined;
    let uncertain = false;
    let expired = false;
    let done = false;
    const stop = () => {
      done = true;
      clearTimeout(timer);
      off?.();
    };
    const fail = () => {
      if (done) return;
      stop();
      resolve(false);
    };
    const recheck = () => void returned?.(Date.now() + timeout).catch(() => {});
    const awaitFinal = () => {
      if (firstRefusal === undefined) return;
      // The lease existed by the first refused reclaim, even when neither RPC
      // had replied at timeout. Its sole verification can add at most one TTL.
      const latest = firstRefusal + lifetime + afterLease;
      let deadline = firstRefusal + afterLease;
      if (renewed !== undefined) deadline = Math.min(latest, renewed + afterLease);
      else if (renewing) deadline = latest;
      clearTimeout(timer);
      timer = setTimeout(
        () => {
          stop();
          recheck();
        },
        Math.max(0, deadline - Date.now()),
      );
    };
    const reclaim = async () => {
      expired = true;
      resolve(false);
      const blocked = checking && returned && (await first);
      if (done) return;
      if (!blocked) return stop();
      firstRefusal = Date.now();
      awaitFinal();
    };
    const answer = (value: unknown) => {
      const reply = value as Partial<Reply> | null;
      if (done || uncertain || reply?.id !== message.id || reply.label !== label) return;
      if (message.displayOnly) {
        if (reply.status !== "shown" && reply.status !== "editable" && reply.status !== "declined") return;
        stop();
        const confirmed = reply.status === "editable" || (reply.status === "shown" && recovery === "display");
        return resolve(confirmed && Date.now() < message.expires && current());
      }
      if (reply.status === "checking") {
        checking = true;
        return;
      }
      if (checking && reply.status === "renewing" && !renewing && renewed === undefined) {
        renewing = true;
        return awaitFinal();
      }
      if (checking && reply.status === "renewed" && renewed === undefined) {
        renewed = Date.now();
        return awaitFinal();
      }
      if (checking && reply.status === "unconfirmed") {
        uncertain = true;
        off?.();
        off = undefined;
        if (!expired) {
          clearTimeout(timer);
          void reclaim();
        }
        return;
      }
      if (reply.status !== "declined" && !(checking && reply.status === "accepted")) return;
      stop();
      if (!expired) resolve(reply.status === "accepted" && current());
      else if (reply.status === "declined") void first?.then((blocked) => blocked && recheck());
    };
    let timer = setTimeout(reclaim, timeout);
    if (browser) {
      try {
        const gateway = (where: Location) => new URLSearchParams(where.search).get("gateway");
        if (
          browser.closed ||
          browser.opener !== window ||
          browser.name !== label ||
          browser.location.origin !== location.origin ||
          gateway(browser.location) !== gateway(location)
        )
          return fail();
        const event = new CustomEvent(requestEvent, { detail: { message, answer }, cancelable: true });
        if (browser.dispatchEvent(event)) fail();
      } catch {
        fail();
      }
      return;
    }
    void listen<unknown>(replyEvent(message.id), ({ payload }) => answer(payload), { target: "main" })
      .then((unlisten) => {
        if (done) return unlisten();
        off = unlisten;
        if (!current()) return fail();
        return emitTo(label, requestEvent, message);
      })
      .catch(fail);
  });
}

/** A note window can follow links or renames without changing its original label. */
export function listenNoteHandoff(path: string) {
  const label = windowId();
  const native = "__TAURI_INTERNALS__" in window;
  let disposed = false;
  let stop: (() => void) | undefined;
  async function respond(message: Request, send: (reply: Reply) => void | Promise<void>) {
    const reply = async (status: Reply["status"]) => send({ id: message.id, label, status });
    // A claim can finish before the lazy note body mounts. Reading mode keeps its editor mounted too.
    const key = noteKey(path);
    const id = useDocuments.getState().find(key)?.id;
    const editor = id && activeEditors.get(id);
    if (!id || !editor) return reply("declined");
    const route = location.pathname;
    const expected = native ? await nativePopoutLabel("note", path) : popoutLabel("note", path);
    const current = () =>
      !disposed &&
      message.label === label &&
      expected === label &&
      location.pathname === route &&
      windowId() === label &&
      useDocuments.getState().find(key)?.id === id &&
      activeEditors.get(id) === editor;
    if (!current() || decodeURIComponent(route) !== `/popout/note/${path}`) return reply("declined");
    if (message.displayOnly) {
      const docs = useDocuments.getState();
      const doc = docs.find(key);
      const shown =
        doc?.policy.kind === "note" && doc.state !== "Loading" && !docs.windowClosing && !docs.closingDocs[doc.id];
      if (!shown) return reply("declined");
      return reply(
        doc.leaseId && EDITABLE.has(doc.state) && !doc.closing && !doc.closeRequested ? "editable" : "shown",
      );
    }
    await reply("checking");
    let uncertain = false;
    const accepted = await useDocuments.getState().acceptNoteHandoff(key, current, message.expires, (status) => {
      if (status === "renewing") return reply(status);
      if (status === "unconfirmed") uncertain = true;
      else void reply(status).catch(() => {});
    });
    // Unlocking the document can unmount the editor before this reply.
    return reply(accepted && current() ? "accepted" : uncertain ? "unconfirmed" : "declined");
  }
  if (native) {
    void listen<unknown>(
      requestEvent,
      ({ payload }) => {
        if (disposed || !isRequest(payload)) return;
        void respond(payload, (reply) => emitTo("main", replyEvent(payload.id), reply)).catch(() => {});
      },
      { target: label },
    )
      .then((off) => {
        if (disposed) off();
        else stop = off;
      })
      .catch(() => {});
  } else {
    const receive = (event: Event) => {
      const detail = (event as CustomEvent).detail;
      if (!isRequest(detail?.message) || typeof detail.answer !== "function") return;
      event.preventDefault();
      void respond(detail.message, detail.answer).catch(() => {});
    };
    window.addEventListener(requestEvent, receive);
    stop = () => window.removeEventListener(requestEvent, receive);
  }
  return () => {
    disposed = true;
    stop?.();
  };
}
