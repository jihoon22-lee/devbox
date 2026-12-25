/** Where things are in the window, in its pixels, which the UI scale changes. */
import type { Locator } from "@playwright/test";
import { expect } from "./support";

export type Box = { x: number; y: number; width: number; height: number };

export const at = (path: string, gateway: string) =>
  `${path}${path.includes("?") ? "&" : "?"}gateway=${encodeURIComponent(gateway)}`;

export async function box(locator: Locator): Promise<Box> {
  const found = await locator.boundingBox();
  if (!found) throw new Error("no box");
  return found;
}
/** All of `content` shows in `frame`. */
export async function inside(content: Locator, frame: Locator, label: string) {
  const [a, b] = [await box(content), await box(frame)];
  expect(a.x, `${label}: left`).toBeGreaterThanOrEqual(b.x - 0.5);
  expect(a.x + a.width, `${label}: right`).toBeLessThanOrEqual(b.x + b.width + 0.5);
  expect(a.y, `${label}: top`).toBeGreaterThanOrEqual(b.y - 0.5);
  expect(a.y + a.height, `${label}: bottom`).toBeLessThanOrEqual(b.y + b.height + 0.5);
}
/** The middle of `node` shows, and nothing lies over it. */
export async function expectHit(node: Locator, label: string) {
  const hit = await node.evaluate((element) => {
    const { x, y, width, height } = element.getBoundingClientRect();
    return element.contains(document.elementFromPoint(x + width / 2, y + height / 2));
  });
  expect(hit, `${label} can be seen`).toBe(true);
}
/** `node` can be scrolled to, and then its upper, middle and lower part take the mouse. */
export async function expectReach(node: Locator, label: string) {
  const parts = () =>
    node.evaluate((element) => {
      element.scrollIntoView({ block: "nearest", inline: "nearest" });
      const { x, y, width, height } = element.getBoundingClientRect();
      return [1, height / 2, height - 1].map((down) =>
        element.contains(document.elementFromPoint(x + width / 2, y + down)),
      );
    });
  await expect.poll(parts, { message: `${label} can be pressed` }).toEqual([true, true, true]);
}
