import { emitTo, listen } from "@tauri-apps/api/event";
import { noteHandoffTimeout as timeout } from "../documents/effects";
import { useDocuments } from "../documents/store";
import { windowId } from "../documents/windowId";
import { type NoteDestination, nativePopoutLabel, popoutLabel } from "../terminal/popout";
import { noteKey } from "./notePaths";

const requestEvent = "devbox://note-handoff";
const replyEvent = (id: string) => `${requestEvent}/${id}`;
const leaseLifetime = 60_000;
type Request = { id: string; label: string; expires: number };
type Reply = { id: string; label: string; status: "checking" | "accepted" | "declined" };

function isRequest(value: unknown): value is Request {
  const input = value as Partial<Request> | null;
  return (
    typeof input?.id === "string" &&
    /^[0-9a-f-]{36}$/.test(input.id) &&
    typeof input.label === "string" &&
    typeof input.expires === "number" &&
    input.expires > Date.now() &&
    input.expires <= Date.now() + timeout
  );
}

/** A focus or successful native invocation alone says nothing about the note still on screen. */
export function requestNoteHandoff(
  { label, browser }: NoteDestination,
  current: () => boolean,
  returned?: (expires: number) => Promise<void>,
) {
  const message: Request = { id: crypto.randomUUID(), label, expires: Date.now() + timeout };
  return new Promise<boolean>((resolve) => {
    let off: (() => void) | undefined;
    let checking = false;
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
    const answer = (value: unknown) => {
      const reply = value as Partial<Reply> | null;
      if (done || reply?.id !== message.id || reply.label !== label) return;
      if (reply.status === "checking") {
        checking = true;
        return;
      }
      if (reply.status !== "declined" && !(checking && reply.status === "accepted")) return;
      stop();
      if (!expired) resolve(reply.status === "accepted" && current());
      else if (reply.status === "declined") void returned?.(message.expires + leaseLifetime).catch(() => {});
    };
    let timer = setTimeout(() => {
      // Release the sender immediately. A receiver already checking the lease
      // may later return it. Keep only that request's single reply for one TTL.
      expired = true;
      resolve(false);
      if (checking && returned) {
        timer = setTimeout(() => {
          // The receiver can disappear after releasing, before sending its final reply.
          stop();
          void returned(Date.now() + timeout).catch(() => {});
        }, leaseLifetime);
      } else stop();
    }, timeout);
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
    const reply = (status: Reply["status"]) => send({ id: message.id, label, status });
    const expected = native ? await nativePopoutLabel("note", path) : popoutLabel("note", path);
    const route = location.pathname;
    const current = () =>
      !disposed && message.label === label && expected === label && location.pathname === route && windowId() === label;
    if (!current() || decodeURIComponent(route) !== `/popout/note/${path}`) return reply("declined");
    await reply("checking");
    const accepted = await useDocuments.getState().acceptNoteHandoff(noteKey(path), current, message.expires);
    return reply(accepted ? "accepted" : "declined");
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
