/** What the page does by itself for the specs that need a press or a loss at one moment. */
import type { Locator, Page } from "@playwright/test";
import { decodeFrame, FRAME } from "../src/rpc/frame";

/** As a hand does it, from inside of the page. */
interface Pressing {
  /** Enter there where the focus is. */
  enter(): void;
  /** A click at a place of the window. */
  click(x: number, y: number): void;
}
type Pressed = Window & { pressing: Pressing };

/** Lets the page press. A press from outside comes too late for "in the same frame" on a slow PC. */
const teach = (page: Page) =>
  page.evaluate(() => {
    const press = (element: Element, type: string) =>
      element.dispatchEvent(
        new (type.startsWith("pointer") ? PointerEvent : MouseEvent)(type, { bubbles: true, cancelable: true }),
      );
    const pressing: Pressing = {
      enter() {
        const at = document.activeElement as HTMLElement;
        const key = new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true, cancelable: true });
        // What the browser makes of the key on a button.
        if (at.dispatchEvent(key) && at.matches("button")) at.click();
      },
      click(x, y) {
        const at = document.elementFromPoint(x, y) as HTMLElement | null;
        if (!at) return;
        for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup"]) press(at, type);
        at.click();
      },
    };
    Object.assign(window, { pressing });
  });

/**
 * When the next request is drawn, press Enter and click the old button's place in that frame.
 * Click the new button the first moment its centre can be hit. Give the texts of what was clicked.
 */
export async function pressTooSoon(allow: Locator): Promise<() => Promise<string[]>> {
  await teach(allow.page());
  await allow.click({ trial: true });
  await allow.focus();
  const late = await allow.evaluateHandle((previous) => {
    const { pressing } = window as unknown as Pressed;
    const label = previous.textContent;
    const cards = () => [...document.querySelectorAll<HTMLElement>("[data-request]")];
    const button = (card: Element | undefined) =>
      [...(card?.querySelectorAll("button") ?? [])].find((each) => each.textContent === label);
    const known = cards().map((card) => card.dataset.request);
    const old = previous.getBoundingClientRect();
    return {
      done: new Promise<string[]>((resolve) => {
        const observer = new MutationObserver(() => {
          const next = button(cards().find((card) => !known.includes(card.dataset.request)));
          if (!next) return;
          observer.disconnect();
          const pressed: string[] = [];
          const note = ({ target }: Event) => pressed.push((target as Element).textContent ?? "");
          document.addEventListener("click", note, true);
          pressing.enter();
          pressing.click(old.x + old.width / 2, old.y + old.height / 2);
          // Until the virtual list measures this row, its buttons can be behind the status line.
          const pressNext = () => {
            const now = next.getBoundingClientRect();
            const x = now.x + now.width / 2;
            const y = now.y + now.height / 2;
            if (!next.contains(document.elementFromPoint(x, y))) {
              requestAnimationFrame(pressNext);
              return;
            }
            pressing.click(x, y);
            document.removeEventListener("click", note, true);
            resolve(pressed);
          };
          pressNext();
        });
        observer.observe(document.body, { childList: true, subtree: true });
      }),
    };
  });
  return () => late.evaluate(({ done }) => done);
}

/** The page's own Enter, the same as in `pressTooSoon`. */
export const pressEnter = (page: Page) => page.evaluate(() => (window as unknown as Pressed).pressing.enter());

/** To be called before the page is loaded. After `lose(method)` its next answer is lost, and the connection with it. */
export async function losing(page: Page) {
  let wanted: string | undefined;
  let lost = 0;
  const read = (message: string | Buffer) => {
    if (typeof message === "string") return {};
    const { kind, body } = decodeFrame(message);
    return kind === FRAME.json ? JSON.parse(new TextDecoder().decode(body)) : {};
  };
  await page.routeWebSocket(/\/ws\?token=/, (socket) => {
    const server = socket.connectToServer();
    let asked: number | undefined;
    let cut = false;
    socket.onMessage((message) => {
      if (wanted) {
        const { method, id } = read(message);
        if (method === wanted) asked = id;
      }
      server.send(message);
    });
    server.onMessage((message) => {
      if (cut) return;
      if (asked !== undefined) {
        const { type, id } = read(message);
        if (type === "response" && id === asked) {
          cut = true;
          wanted = undefined;
          lost++;
          void socket.close();
          return;
        }
      }
      socket.send(message);
    });
  });
  return {
    lose(method: string) {
      wanted = method;
    },
    lost: () => lost,
  };
}
