import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { Preview } from "./Preview";
import { holdNote, NotesWire } from "./test-wire";

const fetchAttempt = vi.fn();
const imageUrls: string[] = [];
let xhrAttempt: ReturnType<typeof vi.spyOn>;
beforeEach(async ({ task }) => {
  imageUrls.length = 0;
  class TrackedImage {
    naturalWidth = 10;
    naturalHeight = 10;
    set src(url: string) {
      imageUrls.push(url);
    }
    async decode() {}
  }
  vi.stubGlobal("Image", TrackedImage);
  fetchAttempt.mockReset();
  vi.stubGlobal("fetch", fetchAttempt.mockRejectedValue(new Error("unexpected resource request")));
  xhrAttempt = vi.spyOn(XMLHttpRequest.prototype, "open").mockImplementation(() => {
    throw new Error("unexpected XHR");
  });
  // Include module evaluation in the network checks. Only allowed diagrams
  // load Mermaid and DOM assertions start after the real renderer is ready.
  if (task.name.startsWith("ordinary vector")) await import("mermaid");
});

afterEach(() => {
  expect(imageUrls).toEqual([]);
  expect(fetchAttempt).not.toHaveBeenCalled();
  expect(xhrAttempt).not.toHaveBeenCalled();
  vi.restoreAllMocks();
  cleanup();
  vi.unstubAllGlobals();
});

test.each([
  'flowchart TD\nA@{ img: "https://example.invalid/tracker.png", label: "image", h: 60 }',
  'sequenceDiagram\nparticipant A\nproperties A: {"icon":"https://example.invalid/tracker.png"}\nA->>A: hi',
  'sequenceDiagram\nparticipant A\nproperties A: {"icon":"tracker.png"}\nA->>A: hi',
])("real Mermaid cannot load or insert resource images: %s", async (source) => {
  const wire = new NotesWire();
  wire.handlers["notes.render"] = () => ({
    html: '<div class="mermaid-block" data-idx="0"></div>',
    mermaid: [source],
  });
  holdNote("a.md", "diagram");
  render(
    <RpcProvider client={wire.client}>
      <Preview path="a.md" onOpenNote={() => {}} />
    </RpcProvider>,
  );
  await screen.findByText("외부 리소스 차단을 위해 이 다이어그램 종류나 문법은 표시하지 않습니다.");
  expect(imageUrls).toEqual([]);
});

test.each(["flowchart TD; A-->B", "sequenceDiagram\nparticipant A\nA->>A: hi"])(
  "ordinary vector Mermaid still renders: %s",
  async (source) => {
    const original = Object.getOwnPropertyDescriptor(SVGElement.prototype, "getBBox");
    const textLength = Object.getOwnPropertyDescriptor(SVGElement.prototype, "getComputedTextLength");
    Object.defineProperty(SVGElement.prototype, "getComputedTextLength", { configurable: true, value: () => 10 });
    Object.defineProperty(SVGElement.prototype, "getBBox", {
      configurable: true,
      value: () => ({ x: 0, y: 0, width: 10, height: 10 }),
    });
    try {
      const wire = new NotesWire();
      wire.handlers["notes.render"] = () => ({
        html: '<div class="mermaid-block" data-idx="0"></div>',
        mermaid: [source],
      });
      holdNote("a.md", "diagram");
      const view = render(
        <RpcProvider client={wire.client}>
          <Preview path="a.md" onOpenNote={() => {}} />
        </RpcProvider>,
      );
      await waitFor(() => expect(view.container.querySelector("svg")).not.toBeNull());
      const svg = view.container.querySelector("svg");
      const labels = [...(svg?.querySelectorAll("text,tspan") ?? [])].map((el) => el.textContent).join(" ");
      expect(labels).toContain("A");
      expect(labels).toContain(source.startsWith("flowchart") ? "B" : "hi");
      expect(svg?.querySelector("path,line,rect")).not.toBeNull();
      expect(svg?.querySelector("image,use,foreignObject,[href],[src]")).toBeNull();
      expect(svg?.outerHTML).not.toMatch(/url\(\s*["']?(?:https?:|\/\/)|@import/i);
    } finally {
      if (textLength) Object.defineProperty(SVGElement.prototype, "getComputedTextLength", textLength);
      else Reflect.deleteProperty(SVGElement.prototype, "getComputedTextLength");
      if (original) Object.defineProperty(SVGElement.prototype, "getBBox", original);
      else Reflect.deleteProperty(SVGElement.prototype, "getBBox");
    }
  },
);
