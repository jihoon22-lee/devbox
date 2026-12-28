import { Text as Doc } from "@codemirror/state";
import { expect, onTestFinished, test, vi } from "vitest";
import { dressCallouts } from "./dressCallouts";
import { pickedBlocks } from "./readMarks";
import { sections } from "./readSections";
import { readWindow } from "./readWindow";

function reading() {
  const viewport = document.body.appendChild(document.createElement("section"));
  const host = viewport.appendChild(document.createElement("div"));
  const observer = new MutationObserver(() => {});
  observer.observe(host, { attributes: true, childList: true, subtree: true });
  const selection = document.getSelection()!;
  const title = (i: number) => `## [절 ${i}](a.md)`;
  let source = "";
  let html = "";
  for (let i = 0; i < 288; i++) {
    html += `<span data-at="${source.length}"></span>\n<h2><a href="a.md">절 ${i}</a></h2>\n`;
    source += title(i) + "\n\n";
  }
  const result = { html, mermaid: [] };
  const parts = sections(result)!;
  const live = new Set<HTMLElement>();
  const view = readWindow(host, result, parts, dressCallouts, (box) => {
    expect(box.isConnected && box.parentElement === host).toBe(true);
    expect(host.childElementCount).toBe(parts.length);
    expect(host.querySelector("[data-resting] h2")).not.toBeNull();
    live.add(box);
    return () => {
      live.delete(box);
    };
  });
  onTestFinished(() => {
    observer.disconnect();
    selection.removeAllRanges();
    if (view.marks.length) view.stop();
    viewport.remove();
  });
  return { host, observer, view, live, selection, title, doc: Doc.of(source.split("\n")) };
}

test.each(["start", "prepare"])("the initial %s installs ready off-screen sections", (entry) => {
  const { host, observer, view, live, selection, title, doc } = reading();
  const marks = view.marks;
  const end = entry === "prepare";
  if (end) view.prepare(doc.length);
  view.start();
  const changes = observer.takeRecords();
  const resting = [...host.querySelectorAll<HTMLElement>("[data-resting]")];
  expect(resting.length).toBeGreaterThan(1);
  expect(host.querySelectorAll("h2")).toHaveLength(288);
  expect(live.has((end ? host.lastElementChild : host.firstElementChild) as HTMLElement)).toBe(true);
  expect(marks.every(({ element }) => host.contains(element))).toBe(true);
  const away = (end ? host.firstElementChild : host.lastElementChild) as HTMLElement;
  expect(away).toHaveAttribute("data-resting");
  expect(away.tabIndex).toBe(0);
  expect(away.querySelector("a")).toBeNull();
  const heading = away.querySelector(end ? "h2" : "h2:last-of-type")!.firstChild!;
  selection.setBaseAndExtent(heading, 1, heading, 0);
  expect(pickedBlocks(host, marks, doc)).toBe(title(end ? 0 : 287));

  // Observers should see one addition to the host, without separate text,
  // height or focus changes to each resting section in the live document.
  const added = changes.filter((change) => change.target === host && change.addedNodes.length);
  expect(added).toHaveLength(1);
  expect(added[0]!.addedNodes).toHaveLength(host.childElementCount);
  const edits = changes.filter(({ target }) => resting.some((box) => box.contains(target)));
  expect(edits.length, "live edits to off-screen sections").toBe(0);
  view.stop();
  expect(live.size).toBe(0);
  expect(marks).toHaveLength(0);
  expect(host.childNodes).toHaveLength(0);
});

test("stopping before the initial window releases every box and ignores late callbacks", () => {
  const { host, view, live, doc } = reading();
  const box = view.marks[0]!.element;
  view.stop();
  view.prepare(doc.length);
  view.start();
  expect(live.size).toBe(0);
  expect(box.parentNode).toBeNull();
  expect(view.marks).toHaveLength(0);
  expect(host.childNodes).toHaveLength(0);
  expect(host).not.toHaveAttribute("data-windowed");
});

test("a scroll before prepare never measures disconnected sections", () => {
  const frames: FrameRequestCallback[] = [];
  vi.spyOn(window, "requestAnimationFrame").mockImplementation((update) => frames.push(update));
  const { host, view, doc } = reading();
  const viewport = host.parentElement!;
  vi.spyOn(viewport, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 700, 480));
  const detached: number[] = [];
  view.marks.forEach(({ element }, i) => {
    vi.spyOn(element, "getBoundingClientRect").mockImplementation(() => {
      if (!element.isConnected) detached.push(i);
      return new DOMRect(0, i * 800, 700, 800);
    });
  });
  viewport.dispatchEvent(new Event("scroll"));
  for (const update of frames.splice(0)) update(0);
  expect(detached).toEqual([]);
  view.prepare(doc.length);
  expect(frames).toHaveLength(1);
  view.start();
  expect(host.lastElementChild).not.toHaveAttribute("data-resting");
  expect(host.firstElementChild).toHaveAttribute("data-resting");
});
