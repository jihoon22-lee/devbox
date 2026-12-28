import { X } from "lucide-react";
import { create } from "zustand";
import { useNotifications } from "../features/notifications/store";
import { Button } from "./Button";
import { NoticeIcon } from "./NoticeIcon";
import s from "./Toast.module.css";

export interface ToastInput {
  tone: "info" | "warn" | "danger" | "ok";
  title: string;
  body?: string;
  undo?: () => void;
  action?: { label: string; run: () => void };
  /** A recovery action with no other entry point stays until handled or dismissed. */
  persistent?: boolean;
}
interface Toast extends ToastInput {
  id: number;
  expiresAt: number;
}
interface Toasts {
  items: Toast[];
  push(input: ToastInput): number;
  dismiss(id: number): void;
  undo(id: number): boolean;
  undoLatest(): boolean;
}
let next = 1;
const timers = new Map<number, ReturnType<typeof setTimeout>>();
export const useToasts = create<Toasts>((set, get) => ({
  items: [],
  push: (input) => {
    const id = next++;
    if (input.tone === "danger")
      useNotifications
        .getState()
        .push({ key: `error:${Date.now()}:${id}`, kind: "error", title: input.title, body: input.body ?? "" });
    const duration = input.undo ? 10000 : 5000;
    const items = get().items;
    if (items.length >= 5) get().dismiss((items.find((item) => !item.persistent) ?? items[0]!).id);
    if (!input.persistent)
      timers.set(
        id,
        setTimeout(() => get().dismiss(id), duration),
      );
    const expiresAt = input.persistent ? Number.POSITIVE_INFINITY : Date.now() + duration;
    set({ items: [...get().items, { ...input, id, expiresAt }] });
    return id;
  },
  dismiss: (id) => {
    clearTimeout(timers.get(id));
    timers.delete(id);
    set({ items: get().items.filter((item) => item.id !== id) });
  },
  undo: (id) => {
    const item = get().items.find((t) => t.id === id);
    if (!item?.undo) return false;
    get().dismiss(id);
    if (Date.now() >= item.expiresAt) return false;
    item.undo();
    return true;
  },
  undoLatest: () => {
    const latest = get().items.findLast((item) => item.undo && Date.now() < item.expiresAt);
    return latest ? get().undo(latest.id) : false;
  },
}));
export function ToastHost() {
  const items = useToasts((s) => s.items);
  const dismiss = useToasts((s) => s.dismiss);
  const undo = useToasts((s) => s.undo);
  return (
    <div className={s.host} role="region" aria-label="알림">
      {items.map((item) => {
        return (
          <div key={item.id} className={s.toast} data-tone={item.tone} role="status">
            <NoticeIcon tone={item.tone} className={s.icon} />
            <div className={s.text}>
              <strong>{item.title}</strong>
              {item.body && <span>{item.body}</span>}
            </div>
            {item.action && (
              <Button size="sm" variant="ghost" onClick={item.action.run}>
                {item.action.label}
              </Button>
            )}
            {item.undo && (
              <Button size="sm" variant="ghost" onClick={() => undo(item.id)}>
                되돌리기
              </Button>
            )}
            <Button size="sm" variant="ghost" aria-label={`${item.title} 알림 닫기`} onClick={() => dismiss(item.id)}>
              <X size={14} aria-hidden="true" />
            </Button>
          </div>
        );
      })}
    </div>
  );
}
