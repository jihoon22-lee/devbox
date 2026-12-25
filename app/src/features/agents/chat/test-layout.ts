import { act } from "@testing-library/react";

/**
 * jsdom lays nothing out and has no hit test. Here every element gets a place of its own at `y`,
 * and the hit test finds it there unless something is `covered`.
 */
export function fakeLayout() {
  const screen = { y: 100, covered: false, looks: 0 };
  const elements: Element[] = [];
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    let index = elements.indexOf(this);
    if (index < 0) index = elements.push(this) - 1;
    screen.looks++;
    return new DOMRect(index * 10, screen.y, 8, 8);
  });
  Object.defineProperty(document, "elementFromPoint", {
    configurable: true,
    value: (x: number) => (screen.covered ? document.body : (elements[Math.floor(x / 10)] ?? null)),
  });
  return screen;
}

/**
 * For buttons that take a press only after they have stood for a while (`useStillness`): a layout, and a clock
 * that only these two move: `later` after the frame that shows what has just been drawn, `tick` at once.
 */
export function fakeClock() {
  let now = 1000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  const place = fakeLayout();
  const later = async (ms = 600) => {
    await act(() => new Promise<void>((done) => requestAnimationFrame(() => setTimeout(done, 1))));
    now += ms;
  };
  const tick = (ms: number) => {
    now += ms;
  };
  return { place, later, tick };
}
