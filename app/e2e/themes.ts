/** Colours as they are seen on the screen, for the tests that hold them to WCAG 2.x in each theme. */
import type { Locator, Page } from "@playwright/test";
import type { Rgba } from "./pixels";
import { expect } from "./support";

// Both themes through the stored app preference. Each explicit preference runs against the opposite
// OS scheme, so an ignored preference fails the data-theme check. The light theme runs once more as
// "system" with a light OS scheme (S8-5b review focus 4).
export const THEMES = [
  { name: "dark", preference: "dark", scheme: "light", theme: "dark" },
  { name: "light", preference: "light", scheme: "dark", theme: "light" },
  { name: "system in a light OS", preference: "system", scheme: "light", theme: "light" },
] as const;
export type Theme = (typeof THEMES)[number];

/** Computed colours: `rgb()`/`rgba()`, and `color(srgb …)` for color-mix values. */
export function parse(value: string): Rgba {
  const rgb = /^rgba?\(([\d.]+), ([\d.]+), ([\d.]+)(?:, ([\d.]+))?\)$/.exec(value);
  if (rgb) return [Number(rgb[1]), Number(rgb[2]), Number(rgb[3]), Number(rgb[4] ?? 1)];
  const srgb = /^color\(srgb ([-\d.e]+) ([-\d.e]+) ([-\d.e]+)(?: \/ ([\d.]+))?\)$/.exec(value);
  if (srgb) return [Number(srgb[1]) * 255, Number(srgb[2]) * 255, Number(srgb[3]) * 255, Number(srgb[4] ?? 1)];
  throw new Error(`unsupported computed colour ${value}`);
}
export function over(top: Rgba, under: Rgba): Rgba {
  const a = top[3];
  return [top[0] * a + under[0] * (1 - a), top[1] * a + under[1] * (1 - a), top[2] * a + under[2] * (1 - a), 1];
}
/** The colour seen behind an element: its own and its ancestors' backgrounds down to the first opaque one. */
export function backdrop(layers: string[]): Rgba {
  const colors = layers.map(parse);
  const base = colors.findIndex((color) => color[3] >= 1);
  if (base < 0) throw new Error(`no opaque background under ${layers.join(" < ")}`);
  return colors.slice(0, base).reduceRight((under, layer) => over(layer, under), colors[base]!);
}
/** WCAG 2.x relative luminance and contrast ratio. */
function luminance([r, g, b]: Rgba) {
  const [R, G, B] = [r, g, b].map((value) => {
    const c = value / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * R! + 0.7152 * G! + 0.0722 * B!;
}
export function contrast(a: Rgba, b: Rgba) {
  const [high, low] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (high! + 0.05) / (low! + 0.05);
}

export function look(locator: Locator) {
  return locator.evaluate((element) => {
    const style = getComputedStyle(element);
    const layers: string[] = [];
    for (let node: Element | null = element; node; node = node.parentElement)
      layers.push(getComputedStyle(node).backgroundColor);
    return {
      color: style.color,
      background: style.backgroundColor,
      border: style.borderTopColor,
      borderWidth: style.borderTopWidth,
      underline: style.borderBottomColor,
      underlineStyle: style.borderBottomStyle,
      underlineWidth: style.borderBottomWidth,
      outline: style.outlineColor,
      outlineStyle: style.outlineStyle,
      outlineWidth: style.outlineWidth,
      boxShadow: style.boxShadow,
      layers,
    };
  });
}
export type Look = Awaited<ReturnType<typeof look>>;
/** A token or system colour as the browser computes it, for exact comparison with computed styles. */
export function resolve(page: Page, color: string) {
  return page.evaluate((value) => {
    const probe = document.createElement("span");
    probe.style.color = value.startsWith("--") ? `var(${value})` : value;
    document.body.append(probe);
    const computed = getComputedStyle(probe).color;
    probe.remove();
    return computed;
  }, color);
}
export function textContrast(seen: Look) {
  const fill = backdrop(seen.layers);
  return contrast(over(parse(seen.color), fill), fill);
}
export function expectReadable(seen: Look, label: string) {
  expect(textContrast(seen), `${label}: ${seen.color} on ${seen.layers.join(" < ")}`).toBeGreaterThanOrEqual(4.5);
}
/** A mark (border, underline, inset outline) drawn on its element's fill, against the colours on both sides. */
export function expectVisibleMark(mark: string, inside: Rgba, outside: Rgba, label: string) {
  // A translucent mark is seen over the fill it is painted on.
  const seen = over(parse(mark), inside);
  expect(contrast(seen, inside), `${label} against its own fill`).toBeGreaterThanOrEqual(3);
  expect(contrast(seen, outside), `${label} against the surrounding background`).toBeGreaterThanOrEqual(3);
}

export async function showTheme(page: Page, url: string, theme: Theme) {
  await page.emulateMedia({ colorScheme: theme.scheme });
  if (page.url() === "about:blank") await page.goto(url);
  await page.evaluate((preference) => localStorage.setItem("devbox.theme", preference), theme.preference);
  await page.goto(url);
  await expect(page.locator("html")).toHaveAttribute("data-theme", theme.theme);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  // Resting readings: the pointer may still sit where the previous pass left it.
  await page.mouse.move(0, 0);
}
export const at = (path: string, gateway: string) => `${path}?gateway=${encodeURIComponent(gateway)}`;
