/** Where things stand in the frames the browser paints, in CSS px. */
import { expect, type Page } from "@playwright/test";

/** Of a text that stands alone, how far below the top of the conversation it is; of `null` the end of the last row. */
const watch = (page: Page, text: string | null) =>
  page.evaluateHandle((text) => {
    const frames: number[] = [];
    let going = true;
    const zoom = Number(document.documentElement.style.zoom) || 1;
    const find = (list: Element) => {
      if (text === null) return [...list.querySelectorAll("[data-row]:not([hidden])")].at(-1);
      const same = (node: Node) => (node.nodeValue === text ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP);
      return document.createTreeWalker(list, NodeFilter.SHOW_TEXT, same).nextNode()?.parentElement;
    };
    const frame = () => {
      if (!going) return;
      requestAnimationFrame(frame);
      const list = document.querySelector('[role="log"][aria-label="대화"]');
      const element = list && find(list);
      if (!element || getComputedStyle(element).visibility === "hidden") {
        frames.push(Number.NaN);
        return;
      }
      // It is told the boxes of this frame as they are painted. Here a script sees heights that nobody sees.
      const observer = new IntersectionObserver(
        ([entry]) => {
          observer.disconnect();
          const { boundingClientRect: box, rootBounds: view } = entry!;
          frames.push((text === null ? box.bottom - view!.bottom : box.top - view!.top) / zoom);
        },
        { root: list },
      );
      observer.observe(element);
    };
    frame();
    return {
      frames,
      stop() {
        going = false;
        return frames;
      },
    };
  }, text);

/**
 * Writes the place of a text down in each frame. Gives by how much it moved altogether, also there and back, and in
 * how many frames it was not there.
 */
export async function watchText(page: Page, text: string) {
  const seen = await watch(page, text);
  return async () => {
    const frames = await seen.evaluate((each) => each.stop());
    const there = frames.filter((each) => !Number.isNaN(each));
    expect(there.length, "frames").toBeGreaterThan(2);
    return { by: Math.max(...there) - Math.min(...there), gone: frames.length - there.length };
  };
}

/** Writes down in each frame how far the end of the last row is from the end of the list. Gives the largest one. */
export async function watchEnd(page: Page) {
  const seen = await watch(page, null);
  return async () => {
    const frames = await seen.evaluate((each) => each.stop());
    expect(frames.length, "frames").toBeGreaterThan(2);
    return Math.max(...frames.map(Math.abs));
  };
}

/** Where a text stands once it stands still. */
export async function placeOf(page: Page, text: string): Promise<number> {
  const seen = await watch(page, text);
  const still = await page.waitForFunction(({ frames }) => {
    const last = frames.slice(-10);
    return last.length === 10 && last.every((each) => each === last[0]) && { place: last[0] as number };
  }, seen);
  await seen.evaluate((each) => each.stop());
  return ((await still.jsonValue()) as { place: number }).place;
}
