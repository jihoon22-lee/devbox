import type { PointerEvent as ReactPointerEvent } from "react";

const SLACK = 5;

/** The release that ends a drag still sends a click, which must not open the tab. */
function swallowClick(pointerId: number) {
  const off = () => {
    window.removeEventListener("click", swallow, true);
    window.removeEventListener("pointerdown", off, true);
    window.removeEventListener("pointerup", released, true);
    window.removeEventListener("pointercancel", released, true);
  };
  const swallow = (event: MouseEvent) => {
    // A click without a pointer press came from the keyboard.
    if (event.detail === 0) return;
    event.preventDefault();
    event.stopPropagation();
    off();
  };
  const released = (event: PointerEvent) => {
    if (event.pointerId === pointerId) setTimeout(off);
  };
  window.addEventListener("click", swallow, true);
  window.addEventListener("pointerdown", off, true);
  window.addEventListener("pointerup", released, true);
  window.addEventListener("pointercancel", released, true);
}

/** Windows sends the menu key's `contextmenu` at its release: that would open the webview's own menu. */
function swallowRelease(key: string) {
  const off = () => {
    window.removeEventListener("keyup", released, true);
    window.removeEventListener("blur", off);
  };
  const released = (event: KeyboardEvent) => {
    if (event.key !== key) return;
    event.preventDefault();
    off();
  };
  window.addEventListener("keyup", released, true);
  window.addEventListener("blur", off);
}

/** A secondary release can bring a native menu after its press already cancelled the drag. */
function swallowContextMenu() {
  const off = () => {
    window.removeEventListener("contextmenu", swallow, true);
    window.removeEventListener("pointerdown", off, true);
    window.removeEventListener("keydown", off, true);
    window.removeEventListener("blur", off);
  };
  const swallow = (event: MouseEvent) => {
    event.preventDefault();
    event.stopPropagation();
    off();
  };
  window.addEventListener("contextmenu", swallow, true);
  window.addEventListener("pointerdown", off, true);
  window.addEventListener("keydown", off, true);
  window.addEventListener("blur", off);
}

export function followPress(
  event: ReactPointerEvent<HTMLElement>,
  press: {
    hold?: Element;
    start?(): void;
    move(x: number, y: number): void;
    drop(x: number, y: number): void;
    end(): void;
  },
): () => void {
  const source = press.hold ?? event.currentTarget;
  let ended = false;
  const { pointerId, clientX, clientY } = event;
  let dragging = false;
  source.setPointerCapture?.(pointerId);

  const move = (next: PointerEvent) => {
    if (next.pointerId !== pointerId) return;
    if (next.buttons & 2) return cancelChord();
    if (!dragging) {
      if (Math.hypot(next.clientX - clientX, next.clientY - clientY) <= SLACK) return;
      dragging = true;
      swallowClick(pointerId);
      press.start?.();
    }
    press.move(next.clientX, next.clientY);
  };
  const up = (next: PointerEvent) => {
    if (next.pointerId !== pointerId) return;
    try {
      if (next.button === 2 || next.buttons & 2) cancelChord();
      else if (dragging && next.button === 0) press.drop(next.clientX, next.clientY);
    } finally {
      stop();
    }
  };
  const lost = (next: Event) => {
    if ((next as PointerEvent).pointerId === pointerId) stop();
  };
  const end = (next: Event) => {
    next.preventDefault();
    next.stopPropagation();
    stop();
  };
  // Escape ends a drag. So do the keys that open a menu, which would open over it.
  const key = (next: KeyboardEvent) => {
    const menu = next.key === "ContextMenu" || (next.shiftKey && next.key === "F10");
    if (dragging && (menu || next.key === "Escape")) {
      end(next);
      if (menu) swallowRelease(next.key);
    }
    // A menu opened before the drag has begun: no drag starts under it.
    else if (menu || next.key === "Escape") stop();
  };
  // The same for a right press. Before the drag has begun its menu opens.
  const cancelChord = () => {
    if (dragging) swallowContextMenu();
    stop();
  };
  const secondary = (next: MouseEvent) => {
    if (next.button === 2) cancelChord();
  };
  const other = (next: Event) => (dragging ? end(next) : stop());
  const stop = () => {
    if (ended) return;
    ended = true;
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", lost);
    window.removeEventListener("blur", stop);
    window.removeEventListener("keydown", key, true);
    window.removeEventListener("mousedown", secondary, true);
    window.removeEventListener("contextmenu", other, true);
    source.removeEventListener("lostpointercapture", lost);
    if (source.hasPointerCapture?.(pointerId)) source.releasePointerCapture?.(pointerId);
    press.end();
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", lost);
  window.addEventListener("blur", stop);
  window.addEventListener("keydown", key, true);
  window.addEventListener("mousedown", secondary, true);
  window.addEventListener("contextmenu", other, true);
  source.addEventListener("lostpointercapture", lost);
  return stop;
}
