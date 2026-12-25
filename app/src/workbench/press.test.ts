import { fireEvent } from "@testing-library/react";
import { followPress } from "./press";

const point = { pointerId: 1, clientX: 1, clientY: 1, button: 0 };
test.each(["click", "drop", "cancel", "blur", "lost", "Escape", "ContextMenu", "F10", "right", "stop"])(
  "a %s ends a press only once",
  (way) => {
    const hold = document.createElement("div");
    const source = hold.appendChild(document.createElement("button"));
    hold.setPointerCapture = vi.fn();
    const press = { hold, start: vi.fn(), move: vi.fn(), end: vi.fn(), drop: vi.fn() };
    const stop = followPress({ ...point, currentTarget: source } as unknown as React.PointerEvent<HTMLElement>, press);
    expect(hold.setPointerCapture).toHaveBeenCalledWith(1);
    source.remove();
    fireEvent.pointerMove(window, { ...point, clientX: 6 });
    expect(press.start).not.toHaveBeenCalled();
    if (way !== "click") {
      fireEvent.pointerMove(window, { ...point, clientX: 7 });
      expect(press.start).toHaveBeenCalledOnce();
      expect(press.move).toHaveBeenCalledWith(7, 1);
    }
    switch (way) {
      case "cancel":
        fireEvent.pointerCancel(window, point);
        break;
      case "lost":
        fireEvent.lostPointerCapture(hold, point);
        break;
      case "blur":
        fireEvent.blur(window);
        break;
      case "right":
        fireEvent.contextMenu(window);
        break;
      case "stop":
        stop();
        break;
      case "Escape":
      case "ContextMenu":
      case "F10":
        fireEvent.keyDown(window, { key: way, shiftKey: true });
        fireEvent.keyUp(window, { key: way });
        break;
    }
    fireEvent.pointerUp(window, { ...point, clientX: 12 });
    stop();
    expect(press.end).toHaveBeenCalledOnce();
    if (way === "drop") expect(press.drop).toHaveBeenCalledExactlyOnceWith(12, 1);
    else expect(press.drop).not.toHaveBeenCalled();
  },
);
