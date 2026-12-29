import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Transport, TransportState } from "./client";
import { validateFrame } from "./frame";
import { createOrderedSender } from "./orderedSender";

interface TransportNotice {
  attachmentId: string;
  bridgeId: string;
  channelId: number;
  state: "open" | "closed";
  revision: string;
}
interface Attachment {
  id: string;
  off?: () => void;
  stopRecheck?: () => void;
  attaching: boolean;
  route?: Pick<TransportNotice, "bridgeId" | "channelId">;
  revision: bigint;
  sender?: ReturnType<typeof createOrderedSender>;
  epoch: number;
  retired?: Promise<void>;
  retire?: () => void;
}
const DELAYS = [200, 500, 1000, 2000, 5000] as const;
export function tauriTransport(): Transport {
  const frames = new Set<(frame: Uint8Array) => void>();
  const states = new Set<(state: TransportState) => void>();
  let active = false;
  let attachment: Attachment | undefined;
  let retirePrevious: (() => void) | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let attempt = 0;
  const emit = (state: TransportState) => {
    for (const cb of states) cb(state);
  };
  const current = (a: Attachment) => active && attachment === a;
  const detach = (a: Attachment, failures = 0) => {
    const waiting = () => a.retire && retirePrevious === a.retire;
    void invoke("rpc_detach", { attachmentId: a.id }).then(
      () => {
        a.retire?.();
        if (waiting()) retirePrevious = undefined;
      },
      () => {
        // A stopped provider may never reopen. Detach is idempotent for
        // this exact ID, unlike writes whose outcome is unknown.
        if (waiting())
          setTimeout(
            () => {
              if (waiting()) detach(a, failures + 1);
            },
            DELAYS[Math.min(failures, DELAYS.length - 1)],
          );
      },
    );
  };
  const clearWrites = (a: Attachment) => {
    a.sender?.dispose();
    a.sender = undefined;
    a.epoch++;
  };
  const release = () => {
    const old = attachment;
    attachment = undefined;
    if (!old) return;
    if (old.retire) retirePrevious = old.retire;
    old.stopRecheck?.();
    old.route = undefined;
    clearWrites(old);
    old.off?.();
    if (old.attaching) detach(old);
  };
  const retry = () => {
    if (!active || timer !== undefined) return;
    timer = setTimeout(
      () => {
        timer = undefined;
        open();
      },
      DELAYS[Math.min(attempt++, DELAYS.length - 1)],
    );
  };
  const failed = (a: Attachment) => {
    if (!current(a)) return;
    release();
    retry();
    emit("closed");
  };
  // A closed window has no traffic to expose a lost open event. Query only
  // its existing lease. Each closed period owns one timer or pending read.
  const recheck = (a: Attachment) => {
    if (a.stopRecheck) return;
    const stop = () => {
      clearTimeout(next);
      a.stopRecheck = undefined;
    };
    const check = async () => {
      if (a.stopRecheck !== stop) return;
      const revision = a.revision;
      try {
        const snapshot = await invoke<TransportNotice>("rpc_status", { attachmentId: a.id });
        if (a.stopRecheck === stop) notice(a, snapshot);
      } catch {
        // A newer event or a new lease takes precedence over a late failure.
        if (a.stopRecheck === stop && a.revision === revision) return failed(a);
      }
      if (a.stopRecheck === stop) next = setTimeout(check, 5000);
    };
    let next = setTimeout(check, 2000);
    a.stopRecheck = stop;
  };
  const notice = (a: Attachment, value: TransportNotice) => {
    if (!current(a) || value.attachmentId !== a.id) return;
    if (!/^\d+$/.test(value.revision) || !["open", "closed"].includes(value.state)) {
      failed(a);
      return;
    }
    const revision = BigInt(value.revision);
    if (revision <= a.revision) return;
    if (
      value.state === "open" &&
      (typeof value.bridgeId !== "string" ||
        !/^[1-9]\d*$/.test(value.bridgeId) ||
        !Number.isInteger(value.channelId) ||
        value.channelId < 1 ||
        value.channelId > 0xffffffff)
    ) {
      return failed(a);
    }
    a.revision = revision;
    retirePrevious?.();
    retirePrevious = undefined;
    const bridgeId = value.state === "open" ? value.bridgeId : undefined;
    if (bridgeId) a.stopRecheck?.();
    else recheck(a);
    if (a.route?.bridgeId === bridgeId) {
      if (a.route && a.route.channelId !== value.channelId) failed(a);
      return;
    }
    // An open for the next bridge can overtake the previous closed notice.
    // Retire a tracked writer as usual and reset RPC before the next Hello.
    if (a.retired && a.sender?.inFlight) return failed(a);
    if (a.route) {
      a.route = undefined;
      clearWrites(a);
      emit("closed");
      if (!current(a) || a.revision !== revision) return;
    }
    if (bridgeId) {
      a.route = { bridgeId, channelId: value.channelId };
      const epoch = a.epoch;
      a.sender = createOrderedSender(() => {
        if (epoch === a.epoch) failed(a);
      });
      emit("open");
    }
  };
  const open = () => {
    if (!active || attachment) return;
    const a: Attachment = {
      id: crypto.randomUUID(),
      attaching: false,
      revision: -1n,
      epoch: 0,
    };
    attachment = a;
    emit("connecting");
    const channel = new Channel<ArrayBuffer>();
    channel.onmessage = (buffer) => {
      if (!current(a) || !a.route) return;
      let frame: Uint8Array;
      try {
        if (!(buffer instanceof ArrayBuffer)) throw new Error("Binary frame required");
        frame = new Uint8Array(buffer);
        // The Tauri channel outlives a bridge. Its backlog can contain
        // a Welcome or stream data from the previous wire channel.
        if (validateFrame(frame).channel !== a.route.channelId) return;
      } catch {
        failed(a);
        return;
      }
      attempt = 0;
      for (const cb of frames) cb(frame);
    };
    void (async () => {
      try {
        const off = await listen<TransportNotice>("devbox://transport", (event) => notice(a, event.payload));
        if (!current(a)) {
          off();
          return;
        }
        a.off = off;
        a.attaching = true;
        const snapshot = await invoke<TransportNotice>("rpc_attach", { onFrame: channel, attachmentId: a.id });
        if (!current(a)) {
          detach(a);
          return;
        }
        notice(a, snapshot);
      } catch {
        if (!current(a)) {
          if (a.attaching) detach(a);
          return;
        }
        failed(a);
      }
    })();
  };
  return {
    connect() {
      if (!active) {
        active = true;
        open();
      }
    },
    reconnect() {
      if (!active) return;
      release();
      retry();
      emit("closed");
    },
    close() {
      active = false;
      attempt = 0;
      if (timer !== undefined) clearTimeout(timer);
      timer = undefined;
      release();
      emit("closed");
    },
    send(frame, input) {
      const a = attachment;
      if (!active || !a?.route) throw new Error("Tauri transport is not open");
      validateFrame(frame);
      const owned = frame.slice();
      const headers = { "x-devbox-attachment": a.id, "x-devbox-bridge": a.route.bridgeId };
      if (!a.sender?.enqueue(owned, (queued) => invoke("rpc_send", queued, { headers }), input)) {
        throw new Error("Tauri transport queue is full");
      }
    },
    trackClose() {
      const a = attachment;
      const sender = a?.sender;
      if (!a || !sender) return;
      // The IPC already in flight cannot be cancelled. On timeout, keep the
      // writer until native code has stopped accepting this attachment ID.
      a.retired ??= new Promise<void>((done) => {
        a.retire = done;
      });
      return async () => {
        // FIN can close the stream while earlier input is still queued.
        // RpcClient also resets its streams before dropping the transport.
        await sender.waitForWrites();
        if (!current(a)) await a.retired;
      };
    },
    onFrame(cb) {
      frames.add(cb);
      return () => {
        frames.delete(cb);
      };
    },
    onState(cb) {
      states.add(cb);
      return () => {
        states.delete(cb);
      };
    },
  };
}
